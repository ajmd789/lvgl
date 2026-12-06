#include "voice_meter.h"
#include <Arduino.h>
#include <math.h>

namespace meter {

std::atomic<uint32_t> i2sFaults{0};
std::atomic<uint32_t> i2sRestarts{0};
std::atomic<uint32_t> afeDrops{0};
std::atomic<uint32_t> outputGaps{0};
std::atomic<int32_t> micRmsDb10{-9999};
std::atomic<int32_t> micPeakDb10{-9999};

namespace {
constexpr int32_t kNoLevel = -9999;
constexpr float kNoLevelDb = -99.9f;

// dBFS x 10 for a 16 bit sample; 32768 full scale.
inline int32_t toDb10(float amplitude) {
    return amplitude > 1.0f ? static_cast<int32_t>(200.0f * log10f(amplitude / 32768.0f)) : kNoLevel;
}

inline float fromDb10(int32_t value) {
    return value <= kNoLevel ? kNoLevelDb : value / 10.0f;
}
} // namespace

void measure(const int16_t *pcm, int samples) {
    int64_t energy = 0;
    int peak = 0;
    for (int i = 0; i < samples; ++i) {
        const int v = pcm[i];
        energy += static_cast<int64_t>(v) * v;
        const int a = v < 0 ? -v : v;
        if (a > peak) peak = a;
    }
    const float rms = sqrtf(static_cast<float>(static_cast<double>(energy) / samples));
    micRmsDb10.store(toDb10(rms));
    micPeakDb10.store(peak ? toDb10(static_cast<float>(peak)) : kNoLevel);
}

void line(uint32_t fps, float afeDb, int vad, float ringPct, float gain) {
    Serial.printf("VOICE meter in=%.1f peak=%.1f afe=%.1f vad=%d fps=%u drop=%u gap=%u rb=%.2f gain=%.1f\n",
                  fromDb10(micRmsDb10.load()), fromDb10(micPeakDb10.load()), afeDb, vad, fps,
                  afeDrops.load(), outputGaps.load(), ringPct, gain);
}

void reset() {
    i2sFaults.store(0);
    i2sRestarts.store(0);
    afeDrops.store(0);
    outputGaps.store(0);
    Serial.println("VOICE counters reset");
}

} // namespace meter
