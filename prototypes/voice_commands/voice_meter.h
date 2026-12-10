#pragma once
#include <atomic>
#include <stdint.h>

// Level and health counters shared between the capture task and the detect task.
// Values are stored as integers: atomic<float> is not lock free on Xtensa.
namespace meter {

extern std::atomic<uint32_t> i2sFaults;
extern std::atomic<uint32_t> i2sRestarts;
extern std::atomic<uint32_t> afeDrops;
extern std::atomic<uint32_t> outputGaps;
extern std::atomic<int32_t> micRmsDb10;
extern std::atomic<int32_t> micPeakDb10;

// Measure the raw PCM that is about to be fed to the AFE.
void measure(const int16_t *pcm, int samples);

// Acoustic check: capture the unmutated microphone envelope while a test tone
// plays, then report how evenly the speaker actually delivers it.
void toneStart();
void toneFeed(const int16_t *pcm, int samples);
void toneReport();

// Emit one "VOICE meter" line. Field order is fixed; see the design document.
void line(uint32_t fps, float afeDb, int vad, float ringPct, float gain);

void reset();

} // namespace meter
