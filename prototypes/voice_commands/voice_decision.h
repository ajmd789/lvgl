#pragma once
#include "voice_params.h"
#include <Arduino.h>
#include <stdint.h>

// Command acceptance and the wake window. Header only: both are pure logic with
// no hardware access, so they can be unit tested on the host.

enum class Verdict { Accept, LowProb, LowMargin };

inline Verdict judge(float p1, float p2) {
#if VOICE_STAGE >= 2
    if (p1 >= kAcceptHigh) return Verdict::Accept;
    if (p1 < kAcceptLow) return Verdict::LowProb;
    if (p1 - p2 < kAcceptMargin) return Verdict::LowMargin;
    return Verdict::Accept;
#else
    (void)p1;
    (void)p2;
    return Verdict::Accept;
#endif
}

inline const char *verdictReason(Verdict v) {
    return v == Verdict::LowProb ? "prob" : "margin";
}

// Wake window: one hard deadline, optionally extended while the user is speaking.
struct Window {
    int64_t armedAt = 0;
    int64_t lastSpeechAt = 0;
    int extends = 0;

    bool armed() const { return armedAt != 0; }
    int64_t limitUs() const { return kArmWindowUs + static_cast<int64_t>(extends) * kSoftExtendUs; }
    void arm(int64_t now) { armedAt = now; extends = 0; lastSpeechAt = 0; }
    void disarm() { armedAt = 0; extends = 0; }
};

// Returns true when the window just expired.
inline bool tickWindow(Window &w, int64_t now, bool speech) {
    if (!w.armed()) return false;
    if (speech) w.lastSpeechAt = now;
    const int64_t limit = w.limitUs();
    if (now - w.armedAt < limit) {
        // Grant an extension only inside the trailing soft zone.
        if (w.extends < kSoftExtendMax && now - w.armedAt >= limit - kSoftZoneUs &&
            w.lastSpeechAt && now - w.lastSpeechAt < kSpeechHoldUs) {
            ++w.extends;
            Serial.printf("VOICE extend ext=%d limit_ms=%lld\n", w.extends, w.limitUs() / 1000);
        }
        return false;
    }
    Serial.printf("VOICE timeout armed_ms=%lld ext=%d\n", (now - w.armedAt) / 1000, w.extends);
    w.disarm();
    return true;
}
