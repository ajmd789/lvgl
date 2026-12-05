#include "recognizer.h"
#include <Arduino.h>
#include <algorithm>
#include <driver/i2s_std.h>
#include <esp_afe_sr_models.h>
#include <esp_heap_caps.h>
#include <esp_mn_models.h>
#include <esp_timer.h>
#include <model_path.h>

namespace {
const esp_afe_sr_iface_t *afe;
esp_afe_sr_data_t *front;
esp_mn_iface_t *mn;
model_iface_data_t *decoder;
i2s_chan_handle_t rx;
QueueHandle_t events;
constexpr int sampleRate = 16000;
constexpr int64_t windowUs = 5000000;
constexpr uint32_t readTimeoutMs = 250;

void publish(VoiceEvent e) {
    xQueueSend(events, &e, portMAX_DELAY);
}

bool initMic() {
    i2s_chan_config_t chan = I2S_CHANNEL_DEFAULT_CONFIG(I2S_NUM_0, I2S_ROLE_MASTER);
    i2s_std_config_t config = {
        .clk_cfg = I2S_STD_CLK_DEFAULT_CONFIG(sampleRate),
        .slot_cfg = I2S_STD_PHILIPS_SLOT_DEFAULT_CONFIG(I2S_DATA_BIT_WIDTH_32BIT, I2S_SLOT_MODE_STEREO),
        .gpio_cfg = {.mclk = I2S_GPIO_UNUSED, .bclk = GPIO_NUM_5, .ws = GPIO_NUM_6,
                     .dout = I2S_GPIO_UNUSED, .din = GPIO_NUM_7, .invert_flags = {}}
    };
    return i2s_new_channel(&chan, nullptr, &rx) == ESP_OK &&
           i2s_channel_init_std_mode(rx, &config) == ESP_OK && i2s_channel_enable(rx) == ESP_OK;
}

void feed(void *) {
    const int samples = afe->get_feed_chunksize(front);
    int16_t *pcm = static_cast<int16_t *>(heap_caps_malloc(samples * sizeof(int16_t), MALLOC_CAP_INTERNAL));
    if (pcm) {
        int32_t stereo[128 * 2];
        unsigned readFailures = 0;
        bool afeInputDropped = false;
        for (;;) {
            int used = 0;
            while (used < samples) {
                size_t bytes = 0;
                const size_t n = std::min(128, samples - used) * 2 * sizeof(int32_t);
                const esp_err_t status = i2s_channel_read(rx, stereo, n, &bytes, readTimeoutMs);
                if (status == ESP_ERR_TIMEOUT || status == ESP_ERR_INVALID_STATE ||
                    (status == ESP_OK && bytes == 0)) {
                    ++readFailures;
                    if (readFailures == 1) Serial.printf("VOICE I2S read stalled rc=%s\n", esp_err_to_name(status));
                    // Discard the partial frame before resuming at a stereo sample boundary.
                    // Cycle the channel if repeated reads produce no complete frame.
                    if (readFailures % 3 == 0) {
                        const esp_err_t stopped = i2s_channel_disable(rx);
                        const esp_err_t started = stopped == ESP_OK || stopped == ESP_ERR_INVALID_STATE
                            ? i2s_channel_enable(rx) : stopped;
                        Serial.printf("VOICE I2S restart rc=%s\n", esp_err_to_name(started));
                    }
                    vTaskDelay(1);
                    break;
                }
                if (status != ESP_OK || bytes > n || bytes % 8 != 0) {
                    Serial.printf("VOICE I2S read fault rc=%s bytes=%u\n", esp_err_to_name(status), (unsigned)bytes);
                    goto finished;
                }
                for (size_t j = 0; j < bytes / 8; ++j) {
                    // Left slot contains signed, high-aligned INMP441 samples.
                    pcm[used++] = static_cast<int16_t>(stereo[j * 2] >> 16);
                }
            }
            if (used != samples) continue;
            if (readFailures) {
                Serial.printf("VOICE I2S recovered after %u interrupted reads\n", readFailures);
                readFailures = 0;
            }
            const int fed = afe->feed(front, pcm);
            if (fed <= 0) {
                // The AFE can refuse input while its queue is full. Keep supplying fresh audio.
                if (!afeInputDropped) Serial.printf("VOICE AFE input dropped rc=%d\n", fed);
                afeInputDropped = true;
                vTaskDelay(1);
            } else if (afeInputDropped) {
                Serial.println("VOICE AFE input resumed");
                afeInputDropped = false;
            }
        }
    } else {
        Serial.println("VOICE I2S buffer allocation failed");
    }
finished:
    free(pcm);
    publish(VoiceEvent::Fault);
    vTaskDelete(nullptr);
}

enum Command { Temperature = 1, Wake = 2, DoubleWake = 3, Clock = 4, Fireworks = 5 };

// All phrases use the Chinese model. Idle and armed share one decoder,
// so a second wake can extend the window without restarting the microphone.
void detect(void *) {
    int64_t wakeAt = 0;
    const int chunk = mn->get_samp_chunksize(decoder);
    bool missingFrame = false;
    for (;;) {
        const afe_fetch_result_t *frame = afe->fetch_with_delay(front, pdMS_TO_TICKS(readTimeoutMs));
        const int64_t start = esp_timer_get_time();
        if (wakeAt && start - wakeAt >= windowUs) {
            wakeAt = 0;
            publish(VoiceEvent::Timeout);
            Serial.printf("VOICE timeout t_us=%lld\n", start);
        }
        if (!frame || frame->ret_value < ESP_OK || !frame->data ||
            frame->data_size != chunk * sizeof(int16_t)) {
            if (!missingFrame) {
                Serial.printf("VOICE AFE output gap rc=%d bytes=%d expected=%d\n",
                              frame ? frame->ret_value : -1, frame ? frame->data_size : -1, chunk * 2);
                mn->clean(decoder);
                missingFrame = true;
            }
            vTaskDelay(1);
            continue;
        }
        if (missingFrame) {
            Serial.println("VOICE AFE output resumed");
            missingFrame = false;
        }
        auto state = mn->detect(decoder, frame->data);
        if (state == ESP_MN_STATE_TIMEOUT) {
            mn->clean(decoder);
            continue;
        }
        if (state != ESP_MN_STATE_DETECTED) continue;
        const auto *result = mn->get_results(decoder);
        if (result && result->num > 0) {
            const int id = result->command_id[0];
            const int64_t now = esp_timer_get_time();
            if (id == Wake || id == DoubleWake) {
                const bool repeat = wakeAt != 0;
                wakeAt = now;
                Serial.printf("VOICE wake t_us=%lld id=%d repeat=%d p=%.3f\n",
                              now, id, repeat, result->prob[0]);
                publish(VoiceEvent::Wake);
            } else if (id == Temperature || id == Clock || id == Fireworks) {
                const char *name = id == Temperature ? "temperature" : id == Clock ? "clock" : "fireworks";
                if (wakeAt && now - wakeAt < windowUs) {
                    Serial.printf("VOICE %s p=%.3f wake_ms=%lld infer_us=%lld t_us=%lld\n", name,
                                  result->prob[0], (now - wakeAt) / 1000, now - start, now);
                    wakeAt = 0;
                    publish(id == Temperature ? VoiceEvent::Temperature :
                            id == Clock ? VoiceEvent::Clock : VoiceEvent::Fireworks);
                } else {
                    Serial.printf("VOICE ignored unarmed %s\n", name);
                }
            }
        }
        mn->clean(decoder);
    }
}

bool installCommands() {
    static char temperature[] = "kan wen du";
    static char wake[] = "hun da ren";
    static char twice[] = "hun da ren hun da ren";
    static char clock[] = "kan shi jian";
    static char fireworks[] = "fang yan hua";
    static char *const words[] = {temperature, wake, twice, clock, fireworks};
    constexpr size_t count = sizeof(words) / sizeof(words[0]);
    static esp_mn_phrase_t phrases[count]{};
    static esp_mn_node_t nodes[count]{}, root{};
    root.next = nodes;
    for (unsigned i = 0; i < count; ++i) {
        if (!mn->check_speech_command(decoder, words[i])) return false;
        phrases[i].string = words[i];
        phrases[i].command_id = i + 1;
        nodes[i].phrase = &phrases[i];
        nodes[i].next = i + 1 < count ? &nodes[i+1] : nullptr;
    }
    const auto *errors = mn->set_speech_commands(decoder, &root);
    return errors && errors->num == 0;
}
bool fail(const char *stage) {
    Serial.printf("VOICE init failed: %s\n", stage);
    return false;
}
} // namespace

bool startRecognizer(QueueHandle_t out) {
    events = out;
    if (!psramFound()) return fail("PSRAM");
    srmodel_list_t *models = esp_srmodel_init("model");
    if (!models) return fail("model partition");
    char *name = esp_srmodel_filter(models, "mn7_cn", nullptr);
    if (!name) return fail("mn7_cn");
    afe_config_t *cfg = afe_config_init("M", models, AFE_TYPE_SR, AFE_MODE_LOW_COST);
    if (!cfg) return fail("AFE config");
    cfg->aec_init = false;
    cfg->se_init = false;
    cfg->wakenet_init = false;
    cfg->wakenet_model_name = nullptr;
    cfg->memory_alloc_mode = AFE_MEMORY_ALLOC_MORE_PSRAM;
    afe = esp_afe_handle_from_config(cfg);
    front = afe ? afe->create_from_config(cfg) : nullptr;
    afe_config_free(cfg);
    mn = esp_mn_handle_from_name(name);
    decoder = mn ? mn->create(name, windowUs / 1000) : nullptr;
    if (!front || !decoder || afe->get_feed_channel_num(front) != 1 ||
        afe->get_feed_chunksize(front) <= 0 || mn->get_samp_chunksize(decoder) <= 0 ||
        afe->get_fetch_chunksize(front) != mn->get_samp_chunksize(decoder)) return fail("AFE/MultiNet frame");
    if (!installCommands()) return fail("Chinese vocabulary");
    if (!initMic()) return fail("I2S");
    Serial.printf("VOICE model=%s sample_rate=%d\n", name, sampleRate);
    return xTaskCreatePinnedToCore(feed, "mic-feed", 6144, nullptr, 6, nullptr, 0) == pdPASS &&
           xTaskCreatePinnedToCore(detect, "voice-detect", 8192, nullptr, 5, nullptr, 1) == pdPASS;
}
