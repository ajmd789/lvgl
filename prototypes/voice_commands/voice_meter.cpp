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

// 1 ms bins over 1.2 s of tone: long enough to see a burst pattern of a few
// tens of hertz, short enough to stay in internal RAM.
constexpr int kToneBins = 1200;
int16_t toneEnv[kToneBins];
int toneBins = 0;
bool toneOn = false;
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

void toneStart() {
    toneBins = 0;
    toneOn = true;
}

void toneFeed(const int16_t *pcm, int samples) {
    if (!toneOn) return;
    for (int i = 0; i + 16 <= samples && toneBins < kToneBins; i += 16) {
        int32_t energy = 0;
        for (int j = 0; j < 16; ++j) energy += static_cast<int32_t>(pcm[i + j]) * pcm[i + j];
        toneEnv[toneBins++] = static_cast<int16_t>(sqrtf(static_cast<float>(energy) / 16.0f));
    }
}

// Report how much of the tone survived: a clean path is one long run, an
// interrupted one shows many short gaps.
void toneReport() {
    toneOn = false;
    if (toneBins < 200) {
        Serial.printf("VOICE tone bins=%d short\n", toneBins);
        return;
    }
    int peak = 0;
    for (int i = 0; i < toneBins; ++i) peak = toneEnv[i] > peak ? toneEnv[i] : peak;
    if (peak < 150) {
        Serial.printf("VOICE tone peak=%d too quiet\n", peak);
        return;
    }
    const int threshold = peak * 3 / 10;
    int first = 0, last = toneBins - 1;
    while (first < toneBins && toneEnv[first] < threshold) first++;
    while (last > first && toneEnv[last] < threshold) last--;
    int gaps = 0, gapBins = 0, active = 0, run = 0, longest = 0;
    for (int i = first; i <= last; ++i) {
        if (toneEnv[i] >= threshold) {
            if (run) { gaps++; gapBins += run; longest = run > longest ? run : longest; run = 0; }
            active++;
        } else run++;
    }
    const int span = last - first + 1;
    Serial.printf("VOICE tone peak=%d span=%dms active=%d%% gaps=%d mean_gap=%.1fms longest=%dms\n",
                  peak, span, span ? 100 * active / span : 0, gaps,
                  gaps ? static_cast<float>(gapBins) / gaps : 0.0f, longest);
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
