#pragma once

#include <stdint.h>
#include <time.h>

void startVoiceClock();
void pollVoiceClock(uint32_t now);
bool voiceClockReady(time_t utc);
bool setVoiceClock(time_t utc);
