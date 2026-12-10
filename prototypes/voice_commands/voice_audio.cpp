#include "voice_audio.h"
#include "voice_params.h"
#include <Arduino.h>
#include <atomic>

namespace {
constexpr gpio_num_t kBclkPin = GPIO_NUM_5;
constexpr gpio_num_t kWsPin = GPIO_NUM_6;
constexpr gpio_num_t kDinPin = GPIO_NUM_7;   // INMP441 SD
constexpr gpio_num_t kDoutPin = GPIO_NUM_8;  // MAX98357 DIN

i2s_chan_handle_t rx;
i2s_chan_handle_t tx;
std::atomic<bool> speaking{false};
} // namespace

bool voiceAudioInit() {
    i2s_chan_config_t chan = I2S_CHANNEL_DEFAULT_CONFIG(I2S_NUM_0, I2S_ROLE_MASTER);
    chan.dma_desc_num = kDmaDescNum;
    chan.dma_frame_num = kDmaFrameNum;
    // Full duplex: both handles must come out of one call, otherwise the port
    // cannot drive BCLK and WS for both directions.
    if (i2s_new_channel(&chan, &tx, &rx) != ESP_OK) return false;
    i2s_std_config_t config = {
        .clk_cfg = I2S_STD_CLK_DEFAULT_CONFIG(kSampleRate),
        .slot_cfg = I2S_STD_PHILIPS_SLOT_DEFAULT_CONFIG(I2S_DATA_BIT_WIDTH_32BIT, I2S_SLOT_MODE_STEREO),
        .gpio_cfg = {.mclk = I2S_GPIO_UNUSED, .bclk = kBclkPin, .ws = kWsPin,
                     .dout = kDoutPin, .din = kDinPin, .invert_flags = {}}
    };
    // Clock and slot configuration must be identical on both handles: the
    // shared BCLK is derived from them, so a different rate would break the bus.
    if (i2s_channel_init_std_mode(rx, &config) != ESP_OK) return false;
    if (i2s_channel_init_std_mode(tx, &config) != ESP_OK) return false;
    if (i2s_channel_enable(rx) != ESP_OK || i2s_channel_enable(tx) != ESP_OK) return false;
    Serial.printf("VOICE audio bclk=%d ws=%d din=%d dout=%d rate=%d\n", kBclkPin, kWsPin, kDinPin, kDoutPin,
                  kSampleRate);
    return true;
}

i2s_chan_handle_t voiceAudioRx() {
    return rx;
}

i2s_chan_handle_t voiceAudioTx() {
    return tx;
}

void voiceAudioSetSpeaking(bool on) {
    speaking.store(on);
}

bool voiceAudioSpeaking() {
    return speaking.load();
}
