#include "voice_clock.h"
#include <Arduino.h>
#include <sys/time.h>

#ifdef VOICE_CLOCK_WIFI
#include <atomic>
#include <esp_netif_sntp.h>
#include <WiFi.h>
#include "voice_clock_config.h"
#endif

namespace {
constexpr time_t kEarliestUtc = 1704067200LL;
constexpr time_t kLatestUtc = 4102444799LL;
constexpr uint32_t kUsbRequestIntervalMs = 5000;

#ifdef VOICE_CLOCK_WIFI
bool wifiConnected = false;
bool sntpStarted = false;
std::atomic_bool sntpSynced{false};

void onTimeSync(timeval *stamp) {
    if (voiceClockReady(stamp->tv_sec)) sntpSynced.store(true);
}

void pollNetworkTime() {
    const bool connected = WiFi.status() == WL_CONNECTED;
    if (connected && !wifiConnected) {
        esp_err_t result;
        if (sntpStarted) {
            result = esp_netif_sntp_start();
        } else {
            esp_sntp_config_t config = ESP_NETIF_SNTP_DEFAULT_CONFIG_MULTIPLE(
                2, ESP_SNTP_SERVER_LIST("203.107.6.88", "119.28.183.184"));
            config.wait_for_sync = false;
            config.sync_cb = onTimeSync;
            result = esp_netif_sntp_init(&config);
            sntpStarted = result == ESP_OK;
        }
        if (result == ESP_OK) Serial.println("VOICE clock requesting SNTP");
        else Serial.printf("VOICE clock SNTP error: %s\n", esp_err_to_name(result));
    }
    wifiConnected = connected;
    if (sntpSynced.exchange(false)) Serial.println("VOICE clock synced via SNTP");
}
#endif
}

bool voiceClockReady(time_t utc) {
    return utc >= kEarliestUtc && utc <= kLatestUtc;
}

bool setVoiceClock(time_t utc) {
    if (!voiceClockReady(utc)) return false;
    timeval stamp = {utc, 0};
    return settimeofday(&stamp, nullptr) == 0;
}

void startVoiceClock() {
#ifdef VOICE_CLOCK_WIFI
    WiFi.persistent(false);
    WiFi.mode(WIFI_STA);
    WiFi.setAutoReconnect(true);
    WiFi.begin(kVoiceClockSsid, kVoiceClockPass);
    Serial.println("VOICE clock connecting to Wi-Fi");
#endif
}

void pollVoiceClock(uint32_t now) {
#ifdef VOICE_CLOCK_WIFI
    pollNetworkTime();
#endif
    static uint32_t requestedAt = -kUsbRequestIntervalMs;
    if (!voiceClockReady(time(nullptr)) && now - requestedAt >= kUsbRequestIntervalMs) {
        requestedAt = now;
        Serial.println("VOICE clock request");
    }
}
