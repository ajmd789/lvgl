#include "recognizer.h"
#include "voice_meter.h"
#include "voice_decision.h"
#include "voice_vocabulary.h"
#include "voice_params.h"
#include <Arduino.h>
#include <algorithm>
#include <atomic>
#include <driver/i2s_std.h>
#include <esp_afe_config.h>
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
std::atomic<uint32_t> windowDeadlineMs{0};

// Written by the serial console, read by the tasks.
float runtimeGain = kLinearGain;
// The software gain is only in the signal path when P2 is enabled without AGC.
constexpr bool kGainApplied = (VOICE_STAGE >= 3) && !kAgcEnable;
float lastAfeDb = -99.0f;
int lastVad = 0;
float lastRingPct = 0.0f;

void publish(VoiceEvent e) {
    xQueueSend(events, &e, portMAX_DELAY);
}

bool initMic() {
    i2s_chan_config_t chan = I2S_CHANNEL_DEFAULT_CONFIG(I2S_NUM_0, I2S_ROLE_MASTER);
    chan.dma_desc_num = kDmaDescNum;
    chan.dma_frame_num = kDmaFrameNum;
    i2s_std_config_t config = {
        .clk_cfg = I2S_STD_CLK_DEFAULT_CONFIG(kSampleRate),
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
        int32_t stereo[kReadChunk * 2];
        unsigned readFailures = 0;
        bool afeInputDropped = false;
        int clipFrames = 0;
        for (;;) {
            int used = 0;
            while (used < samples) {
                size_t bytes = 0;
                const size_t n = std::min(kReadChunk, samples - used) * 2 * sizeof(int32_t);
                const esp_err_t status = i2s_channel_read(rx, stereo, n, &bytes, kReadTimeoutMs);
                if (status == ESP_ERR_TIMEOUT || status == ESP_ERR_INVALID_STATE ||
                    (status == ESP_OK && bytes == 0)) {
                    ++readFailures;
                    meter::i2sFaults.fetch_add(1);
                    if (readFailures == 1) Serial.printf("VOICE I2S read stalled rc=%s\n", esp_err_to_name(status));
                    // Discard the partial frame before resuming at a stereo sample boundary.
                    // Cycle the channel if repeated reads produce no complete frame.
                    if (readFailures % 3 == 0) {
                        const esp_err_t stopped = i2s_channel_disable(rx);
                        const esp_err_t started = stopped == ESP_OK || stopped == ESP_ERR_INVALID_STATE
                            ? i2s_channel_enable(rx) : stopped;
                        meter::i2sRestarts.fetch_add(1);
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
            meter::measure(pcm, samples);
#if VOICE_STAGE >= 3
            if (!kAgcEnable) {
                if (runtimeGain != 1.0f) afe_adjust_gain(pcm, samples, runtimeGain);
                const bool clipped = meter::micPeakDb10.load() > static_cast<int32_t>(kClipPeakDb * 10);
                if (clipped && ++clipFrames >= kClipFrames) {
                    runtimeGain = std::max(1.0f, runtimeGain * 0.7f);
                    Serial.printf("VOICE gain down value=%.1f\n", runtimeGain);
                    clipFrames = 0;
                } else if (!clipped) {
                    clipFrames = 0;
                }
            }
#endif
            const int fed = afe->feed(front, pcm);
            if (fed <= 0) {
                // The AFE can refuse input while its queue is full. Keep supplying fresh audio.
                meter::afeDrops.fetch_add(1);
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

void readMeter(const afe_fetch_result_t *frame) {
    lastAfeDb = frame->data_volume;
    lastVad = static_cast<int>(frame->vad_state);
    lastRingPct = frame->ringbuff_free_pct;
}

void detect(void *) {
    const int chunk = mn->get_samp_chunksize(decoder);
    bool missingFrame = false;
    bool gapCleaned = false;
    int64_t gapStart = 0;
    int64_t lastFrameAt = 0;
    int64_t meterAt = 0;
    uint32_t frameCount = 0;
    uint32_t lastFrameCount = 0;
    Window window;
    int lastCommand = -1;
    int64_t lastCommandAt = 0;

    for (;;) {
        const afe_fetch_result_t *frame = afe->fetch_with_delay(front, pdMS_TO_TICKS(kReadTimeoutMs));
        const int64_t start = esp_timer_get_time();
        const bool valid = frame && frame->ret_value >= ESP_OK && frame->data &&
                           frame->data_size == chunk * sizeof(int16_t);
        const bool expired = tickWindow(window, start, valid && frame->vad_state == VAD_SPEECH);
        windowDeadlineMs.store(window.armed() ? (window.armedAt + window.limitUs()) / 1000 : 0);
        if (expired) publish(VoiceEvent::Timeout);
        if (!valid) {
            if (!missingFrame) {
                meter::outputGaps.fetch_add(1);
                gapStart = lastFrameAt ? lastFrameAt : start;
                Serial.printf("VOICE AFE output gap rc=%d bytes=%d expected=%d\n",
                              frame ? frame->ret_value : -1, frame ? frame->data_size : -1, chunk * 2);
#if VOICE_STAGE >= 5
                Serial.println("VOICE gap ms=0 action=wait");
#else
                mn->clean(decoder);
#endif
                missingFrame = true;
            }
#if VOICE_STAGE >= 5
            // Keep the decoder across short interruptions; only a long gap invalidates it.
            if (gapStart && !gapCleaned && esp_timer_get_time() - gapStart >= kGapCleanUs) {
                mn->clean(decoder);
                gapCleaned = true;
            }
#endif
            vTaskDelay(1);
            continue;
        }
        if (missingFrame) {
            const int64_t span = gapStart ? (esp_timer_get_time() - gapStart) / 1000 : 0;
#if VOICE_STAGE >= 5
            const bool longGap = span >= kGapCleanUs / 1000;
            const bool midGap = span >= kGapKeepUs / 1000;
            if (midGap && !gapCleaned) mn->clean(decoder);
            Serial.printf("VOICE gap ms=%lld action=%s\n", span, longGap ? "fault" : midGap ? "clean" : "keep");
#endif
            gapStart = 0;
            gapCleaned = false;
            Serial.println("VOICE AFE output resumed");
            missingFrame = false;
#if VOICE_STAGE >= 5
            afe->reset_buffer(front);
            lastFrameAt = start;
            continue; // reset invalidates the returned frame
#endif
        }
        lastFrameAt = start;
        readMeter(frame);
        ++frameCount;
        if (kMeterPeriodMs && start - meterAt >= static_cast<int64_t>(kMeterPeriodMs) * 1000) {
            const uint32_t span = static_cast<uint32_t>(start - meterAt);
            const uint32_t fps = static_cast<uint32_t>(frameCount - lastFrameCount) * 1000000u / span;
            meterAt = start;
            lastFrameCount = frameCount;
            meter::line(fps, lastAfeDb, lastVad, lastRingPct, kGainApplied ? runtimeGain : 1.0f);
        }
        auto state = mn->detect(decoder, frame->data);
        if (state == ESP_MN_STATE_TIMEOUT) {
            mn->clean(decoder);
            continue;
        }
        if (state != ESP_MN_STATE_DETECTED) continue;
        const auto *result = mn->get_results(decoder);
        const float p1 = result && result->num > 0 ? result->prob[0] : 0.0f;
        const float p2 = result && result->num > 1 ? result->prob[1] : 0.0f;
        if (kLogAllWords && result && result->raw_string[0]) {
            Serial.printf("VOICE heard raw=\"%s\" str=\"%s\" n=%d p=%.3f\n",
                          result->raw_string, result->string, result->num, p1);
        }
        if (!result || result->num <= 0) {
            mn->clean(decoder);
            continue;
        }
        const int id = result->command_id[0];
        const int64_t now = esp_timer_get_time();
        const auto intent = voiceCommandIntent(id);
        const Verdict verdict = kDebugTrio ? Verdict::Accept : judge(p1, p2);
        if (intent == VoiceIntent::Wake) {
            if (verdict != Verdict::Accept) {
                Serial.printf("VOICE reject name=wake p=%.3f p2=%.3f m=%.3f reason=%s\n",
                              p1, p2, p1 - p2, verdictReason(verdict));
            } else {
                const bool repeat = window.armed();
                window.arm(now);
                windowDeadlineMs.store((now + window.limitUs()) / 1000);
                Serial.printf("VOICE wake id=%d repeat=%d p=%.3f p2=%.3f m=%.3f n=%d str=%s\n",
                              id, repeat, p1, p2, p1 - p2, result->num, result->string);
                publish(VoiceEvent::Wake);
            }
        } else if (intent != VoiceIntent::Unknown) {
            const char *name = intent == VoiceIntent::Temperature ? "temperature" :
                               intent == VoiceIntent::Clock ? "clock" : "fireworks";
            const bool debounced = kDebounceMs && id == lastCommand &&
                                  now - lastCommandAt < static_cast<int64_t>(kDebounceMs) * 1000;
            if (!window.armed()) {
                Serial.printf("VOICE reject name=%s p=%.3f p2=%.3f m=%.3f reason=unarmed\n",
                              name, p1, p2, p1 - p2);
            } else if (verdict != Verdict::Accept) {
                Serial.printf("VOICE reject name=%s p=%.3f p2=%.3f m=%.3f reason=%s\n",
                              name, p1, p2, p1 - p2, verdictReason(verdict));
            } else if (debounced) {
                Serial.printf("VOICE reject name=%s p=%.3f p2=%.3f m=%.3f reason=debounce\n",
                              name, p1, p2, p1 - p2);
            } else {
                Serial.printf("VOICE cmd name=%s p=%.3f p2=%.3f m=%.3f wake_ms=%lld infer_us=%lld\n",
                              name, p1, p2, p1 - p2, (now - window.armedAt) / 1000, now - start);
                window.disarm();
                windowDeadlineMs.store(0);
                lastCommand = id;
                lastCommandAt = now;
                publish(intent == VoiceIntent::Temperature ? VoiceEvent::Temperature :
                        intent == VoiceIntent::Clock ? VoiceEvent::Clock : VoiceEvent::Fireworks);
            }
        }
        mn->clean(decoder);
    }
}

bool fail(const char *stage) {
    Serial.printf("VOICE init failed: %s\n", stage);
    return false;
}
} // namespace

uint32_t voiceWindowRemainingMs() {
    const uint32_t deadline = windowDeadlineMs.load();
    const auto left = static_cast<int32_t>(deadline - static_cast<uint32_t>(esp_timer_get_time() / 1000));
    return deadline && left > 0 ? static_cast<uint32_t>(left) : 0;
}

void voiceDumpMeter() {
    meter::line(0, lastAfeDb, lastVad, lastRingPct, kGainApplied ? runtimeGain : 1.0f);
}

void voicePrintPipeline() {
    // esp-sr 2.4.6 的 print_pipeline 在本构建中不输出内容，这里直接汇总实际配置位。
    Serial.printf("VOICE pipe aec=0 se=0 wn=0 ns=%d agc=%d vad=1 stage=%d\n",
                  kNsEnable ? 1 : 0, kAgcEnable ? 1 : 0, VOICE_STAGE);
}

void voiceToggleNs() {
#if VOICE_STAGE >= 4
    static bool nsOn = kNsEnable;
    nsOn = !nsOn;
    if (nsOn) {
        const int rc = afe->enable_ns(front);
        nsOn = rc != 0;
    } else {
        afe->disable_ns(front);
    }
    Serial.printf("VOICE ns state=%s\n", nsOn ? "on" : "off");
#else
    Serial.println("VOICE ns state=off-stage");
#endif
}

void voiceCycleGain() {
    if (kAgcEnable) {
        Serial.println("VOICE gain locked by AGC");
        return;
    }
    constexpr float steps[] = {1.0f, 2.0f, 4.0f, 6.0f, 8.0f};
    constexpr unsigned count = sizeof(steps) / sizeof(steps[0]);
    unsigned next = 0;
    while (next < count && steps[next] <= runtimeGain) ++next;
    runtimeGain = steps[next % count];
    Serial.printf("VOICE gain value=%.1f\n", runtimeGain);
}

void voiceResetCounters() {
    meter::reset();
}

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
    cfg->ns_init = kNsEnable;
    cfg->ns_model_name = nullptr;
    cfg->afe_ns_mode = AFE_NS_MODE_WEBRTC;
    cfg->vad_init = true;
    cfg->vad_mode = kVadMode;
    cfg->vad_min_speech_ms = kVadMinSpeechMs;
    cfg->vad_min_noise_ms = kVadMinNoiseMs;
    cfg->agc_init = kAgcEnable;
    cfg->agc_mode = AFE_AGC_MODE_WEBRTC;
    cfg->agc_target_level_dbfs = kAgcTargetDbfs;
    cfg->agc_compression_gain_db = kAgcCompressDb;
    cfg->afe_mode = AFE_MODE_LOW_COST;
    cfg->afe_type = AFE_TYPE_SR;
    cfg->afe_perferred_core = kAfeCore;
    cfg->afe_perferred_priority = kAfePriority;
    afe = esp_afe_handle_from_config(cfg);
    front = afe ? afe->create_from_config(cfg) : nullptr;
    afe_config_free(cfg);
    mn = esp_mn_handle_from_name(name);
    decoder = mn ? mn->create(name, kArmWindowUs / 1000) : nullptr;
    if (!front || !decoder || afe->get_feed_channel_num(front) != 1 ||
        afe->get_feed_chunksize(front) <= 0 || mn->get_samp_chunksize(decoder) <= 0 ||
        afe->get_fetch_chunksize(front) != mn->get_samp_chunksize(decoder)) return fail("AFE/MultiNet frame");
    if (!voiceInstallCommands(mn, decoder)) return fail("Chinese vocabulary");
    if (!initMic()) return fail("I2S");
    if (kLogPipeline) voicePrintPipeline();
    Serial.printf("VOICE model name=%s rate=%d chunk=%d feed=%d win_ms=%lld stage=%d\n", name, kSampleRate,
                  mn->get_samp_chunksize(decoder), afe->get_feed_chunksize(front),
                  kArmWindowUs / 1000, VOICE_STAGE);
    return xTaskCreatePinnedToCore(feed, "mic-feed", 6144, nullptr, kFeedPriority, nullptr, kFeedCore) == pdPASS &&
           xTaskCreatePinnedToCore(detect, "voice-detect", 8192, nullptr, kDetectPriority, nullptr, kDetectCore) == pdPASS;
}
