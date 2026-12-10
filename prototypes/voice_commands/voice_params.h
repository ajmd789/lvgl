#pragma once
#include <stdint.h>
#include <esp_vad.h>

// Additive implementation stage. Lower this single value to revert a stage.
// 1 = P0 observation, 2 = +P1 decision, 3 = +P2 level, 4 = +P3 front-end / P4 words,
// 5 = +P5 timing. Stage 0 restores the pre-change behaviour.
#ifndef VOICE_STAGE
#define VOICE_STAGE 1
#endif

// ---- capture and framing ----
constexpr int      kSampleRate     = 16000;
constexpr int      kReadChunk      = 128;
constexpr uint32_t kReadTimeoutMs  = (VOICE_STAGE >= 5) ? 100 : 250;
constexpr uint32_t kDmaDescNum     = (VOICE_STAGE >= 5) ? 8 : 6;
constexpr uint32_t kDmaFrameNum    = (VOICE_STAGE >= 5) ? 192 : 240;

// ---- task placement ----
constexpr int      kFeedCore       = 0;
constexpr int      kFeedPriority   = 6;
constexpr int      kDetectCore     = (VOICE_STAGE >= 5) ? 0 : 1;
constexpr int      kDetectPriority = (VOICE_STAGE >= 5) ? 4 : 5;
constexpr int      kAfeCore        = 0;
constexpr int      kAfePriority    = 5;

// ---- P0 observation ----
constexpr uint32_t kMeterPeriodMs  = 500;
constexpr bool     kLogPipeline    = true;
constexpr bool     kLogAllWords    = true;
constexpr uint32_t kUsbTxBytes     = 4096;

// ---- P1 decision ----
constexpr float    kAcceptHigh     = 0.60f;
constexpr float    kAcceptLow      = 0.35f;
constexpr float    kAcceptMargin   = 0.12f;
constexpr uint32_t kDebounceMs     = (VOICE_STAGE >= 2) ? 500 : 0;
constexpr int64_t  kArmWindowUs    = (VOICE_STAGE >= 2) ? 8000000 : 5000000;
constexpr int64_t  kSoftExtendUs   = 2000000;
constexpr int64_t  kSoftZoneUs     = 2000000;
constexpr int64_t  kSpeechHoldUs   = 500000;
constexpr int      kSoftExtendMax  = (VOICE_STAGE >= 2) ? 2 : 0;

// ---- playback ----
// Digital headroom trim for the MAX98357. The clips peak at -2.7 dBFS and the
// amp sits at 9 dB gain, where a full-scale sample asks for 5.1 V of swing. On a
// 5 V rail that sags under the amp's 0.6-1.2 A peaks the loud syllables clip, so
// the TX path is shifted down by 6 dB per step. 1 leaves about 2 dB of headroom
// on a nominal 5 V rail; the serial command 'V' steps through 0/1/2 at runtime.
constexpr int      kSpeakShiftBits = 1;

// ---- P2 level ----
constexpr bool     kAgcEnable      = (VOICE_STAGE >= 3);
constexpr int      kAgcTargetDbfs  = 3;
constexpr int      kAgcCompressDb  = 15;
constexpr float    kLinearGain     = 4.0f;
constexpr float    kClipPeakDb     = -3.0f;
constexpr int      kClipFrames     = 10;

// ---- diagnosis: three-phrase confusion test (4.5.3). Keep false in production. ----
constexpr bool     kDebugTrio      = false;

// ---- P3 front-end ----
constexpr bool     kNsEnable       = (VOICE_STAGE >= 4);
constexpr vad_mode_t kVadMode      = VAD_MODE_1;
constexpr int      kVadMinSpeechMs = 128;
constexpr int      kVadMinNoiseMs  = 1000;

// ---- P5 gap recovery ----
constexpr int64_t  kGapKeepUs      = 100000;
constexpr int64_t  kGapCleanUs     = 1000000;
