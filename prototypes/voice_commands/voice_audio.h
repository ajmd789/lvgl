#pragma once
#include <driver/i2s_std.h>

// One I2S port, both directions. The INMP441 microphone and the MAX98357
// speaker amplifier share BCLK and WS, so the transmit channel has to be
// created in the same i2s_new_channel() call as the receive channel.
bool voiceAudioInit();
i2s_chan_handle_t voiceAudioRx();
i2s_chan_handle_t voiceAudioTx();

// While the speaker plays, the microphone feed is muted: the amplifier output
// is loud enough to wake or command the recognizer on its own.
void voiceAudioSetSpeaking(bool on);
bool voiceAudioSpeaking();
