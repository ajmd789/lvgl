#include "voice_speaker.h"
#include "voice_audio.h"
#include "voice_clips.h"
#include "voice_params.h"
#include <Arduino.h>
#include <algorithm>
#include <atomic>
#include <esp_err.h>
#include <freertos/FreeRTOS.h>
#include <freertos/queue.h>
#include <math.h>
#include <string.h>

namespace {
constexpr int kMaxClips = 12;
constexpr int kChunkFrames = 256;
constexpr uint32_t kWriteTimeoutMs = 200;
constexpr uint32_t kGapFrames = 1440;   // 90 ms between clips, so the words breathe
constexpr uint32_t kTailFrames = 3200;  // 200 ms of silence before the mic is unmuted
constexpr int kSpeakCore = 1;
constexpr int kSpeakPriority = 3;
constexpr int kSpeakStack = 6144;

struct Request {
    const VoiceClip *clips[kMaxClips];
    uint8_t count;
};

QueueHandle_t requests;

// 6 dB steps below full scale; changed at runtime by the serial command 'V'.
std::atomic<int> trimShift{kSpeakShiftBits};

// One chunk of stereo frames, MSB aligned: the MAX98357 reads the top bits of
// each 32 bit slot, so a 16 bit sample sits in the high half minus the trim.
// Both slots carry the same value because the amplifier may be strapped to
// either channel.
bool writeFrames(const int16_t *samples, uint32_t frames) {
    const i2s_chan_handle_t tx = voiceAudioTx();
    if (!tx) {
        Serial.println("VOICE speak no tx handle");
        return false;
    }
    const int align = 16 - trimShift.load();
    int32_t buffer[kChunkFrames * 2];
    uint32_t done = 0;
    while (done < frames) {
        const uint32_t n = std::min<uint32_t>(kChunkFrames, frames - done);
        for (uint32_t i = 0; i < n; ++i) {
            const int32_t value = samples ? static_cast<int32_t>(samples[done + i]) << align : 0;
            buffer[i * 2] = value;
            buffer[i * 2 + 1] = value;
        }
        size_t written = 0;
        const esp_err_t status = i2s_channel_write(tx, buffer, n * 2 * sizeof(int32_t), &written, kWriteTimeoutMs);
        if (status != ESP_OK || written == 0) {
            Serial.printf("VOICE speak write failed rc=%s written=%u frame=%u\n",
                          esp_err_to_name(status), static_cast<unsigned>(written), static_cast<unsigned>(done));
            return false;
        }
        done += written / (2 * sizeof(int32_t));
    }
    return true;
}

void speakTask(void *) {
    Request request{};
    for (;;) {
        if (xQueueReceive(requests, &request, portMAX_DELAY) != pdTRUE) continue;
        voiceAudioSetSpeaking(true);
        bool ok = true;
        uint32_t frames = 0;
        for (uint8_t i = 0; i < request.count && ok; ++i) {
            frames += request.clips[i]->frames;
            ok = writeFrames(request.clips[i]->samples, request.clips[i]->frames) &&
                 writeFrames(nullptr, kGapFrames);
        }
        writeFrames(nullptr, kTailFrames);
        voiceAudioSetSpeaking(false);
        Serial.printf("VOICE speak clips=%u frames=%u ms=%u ok=%d\n", request.count,
                      static_cast<unsigned>(frames), static_cast<unsigned>(frames * 1000 / kSampleRate), ok);
    }
}

// 0..99 in spoken Chinese: 23 -> 二十三, 10 -> 十, 5 -> 五.
uint8_t pushNumber(Request &request, uint8_t count, int value) {
    value = std::min(std::max(value, 0), 99);
    if (value < 10) {
        request.clips[count++] = &kVoiceClips[kClipD0 + value];
        return count;
    }
    const int tens = value / 10;
    const int ones = value % 10;
    if (tens > 1) request.clips[count++] = &kVoiceClips[kClipD0 + tens];
    request.clips[count++] = &kVoiceClips[kClipTen];
    if (ones) request.clips[count++] = &kVoiceClips[kClipD0 + ones];
    return count;
}

bool send(const Request &request) {
    if (!requests || request.count == 0) return false;
    if (xQueueSend(requests, &request, 0) != pdTRUE) {
        Serial.println("VOICE speak dropped: queue full");
        return false;
    }
    return true;
}
} // namespace

bool voiceSpeakerStart() {
    if (requests) return true;
    requests = xQueueCreate(2, sizeof(Request));
    if (!requests) return false;
    if (xTaskCreatePinnedToCore(speakTask, "speaker", kSpeakStack, nullptr, kSpeakPriority, nullptr,
                                kSpeakCore) != pdPASS) {
        vQueueDelete(requests);
        requests = nullptr;
        return false;
    }
    Serial.printf("VOICE speaker task started trim=-%ddB\n", trimShift.load() * 6);
    return true;
}

// Level A/B for the loudness/破音 question: each step is 6 dB of digital trim.
int voiceSpeakShift() {
    return trimShift.load();
}

int voiceSpeakCycleTrim() {
    const int next = (trimShift.load() + 1) % 3;
    trimShift.store(next);
    Serial.printf("VOICE speak trim=-%ddB\n", next * 6);
    return next;
}

// Diagnostic tone through the same TX path, so the acoustics can be measured
// with a steady signal instead of speech.
void voiceSpeakTone(int hz, int ms) {
    const int frames = ms * kSampleRate / 1000;
    int16_t chunk[160];
    const double step = 2.0 * PI * hz / kSampleRate;
    for (int done = 0; done < frames; done += 160) {
        const int n = std::min(160, frames - done);
        for (int i = 0; i < n; ++i) {
            chunk[i] = static_cast<int16_t>(lrintf(12000.0f * sinf(static_cast<float>(step * (done + i)))));
        }
        writeFrames(chunk, n);
    }
    writeFrames(nullptr, kTailFrames);
}

bool voiceSpeakTemperature(float celsius, bool fresh) {
    Request request{};
    if (!fresh) {
        request.clips[request.count++] = &kVoiceClips[kClipNoReading];
        return send(request);
    }
    request.clips[request.count++] = &kVoiceClips[kClipPrefixTemp];
    request.count = pushNumber(request, request.count, static_cast<int>(lroundf(celsius)));
    request.clips[request.count++] = &kVoiceClips[kClipDegree];
    return send(request);
}

bool voiceSpeakClock(int hour, int minute, bool synced) {
    Request request{};
    if (!synced) {
        request.clips[request.count++] = &kVoiceClips[kClipClockUnsynced];
        return send(request);
    }
    request.clips[request.count++] = &kVoiceClips[kClipPrefixClock];
    request.count = pushNumber(request, request.count, hour);
    request.clips[request.count++] = &kVoiceClips[kClipHour];
    if (minute > 0) {
        request.count = pushNumber(request, request.count, minute);
        request.clips[request.count++] = &kVoiceClips[kClipMinute];
    }
    return send(request);
}
