#include <Adafruit_GC9A01A.h>
#include <Arduino.h>
#include <DHT.h>
#include <SPI.h>
#include <esp_heap_caps.h>
#include "labels.h"
#include "recognizer.h"
#include "voice_clock.h"
#include "voice_meter.h"
#include "voice_params.h"
#include "voice_speaker.h"
#include "voice_vocabulary.h"
#include "wheelchair_icon.h"

Adafruit_GC9A01A panel(&SPI, 10, 9, 18);
DHT sensor(4, DHT11);
QueueHandle_t events;
enum class View { Loading, Waiting, Listening, Temperature, Clock, Fireworks, InitError, AudioError };
View view = View::Loading;
constexpr uint16_t mint = 0x97b8;
float celsius = NAN;
uint32_t readAt = 0, okAt = 0, resultAt = 0;
int lastSecond = -1, lastFrame = -1;

#if VOICE_STAGE >= 2
// Countdown ring: one dot per six degrees on the same radius as the frame circle.
constexpr int kRingDots = 60;
constexpr uint32_t kRingWindowMs = kArmWindowUs / 1000;
int ringDots = -1;

void ringDot(int index, uint16_t color) {
    const float angle = (-90.0f + index * (360.0f / kRingDots)) * PI / 180.0f;
    panel.fillCircle(120 + lroundf(cosf(angle) * 113), 120 + lroundf(sinf(angle) * 113), 2, color);
}

// Only the changed part of the ring is written, so the countdown costs a few dots.
void renderRing(int dots, bool visible) {
    if (!visible) {
        if (ringDots < 0) return;
        panel.startWrite();
        for (int i = 0; i < ringDots; ++i) ringDot(i, GC9A01A_BLACK);
        panel.endWrite();
        ringDots = -1;
        return;
    }
    if (dots == ringDots) return;
    panel.startWrite();
    if (ringDots < 0) {
        for (int i = 0; i < dots; ++i) ringDot(i, mint);
    } else if (dots < ringDots) {
        for (int i = dots; i < ringDots; ++i) ringDot(i, GC9A01A_BLACK);
    } else {
        for (int i = ringDots; i < dots; ++i) ringDot(i, mint);
    }
    panel.endWrite();
    ringDots = dots;
}
#endif

void label(const uint8_t *pixels, int width, int y, uint16_t color) {
    panel.drawBitmap((240 - width) / 2, y, pixels, width, 32, color);
}

void number(const char *text, int y) {
    panel.setTextColor(GC9A01A_WHITE, GC9A01A_BLACK);
    panel.setTextSize(3);
    panel.setCursor((240 - strlen(text) * 18) / 2, y);
    panel.print(text);
}

void drawWheelchairIcon() {
    constexpr int scale = 5;
    constexpr int start = (240 - WheelchairIconSize * scale) / 2;
    panel.startWrite();
    for (int row = 0; row < WheelchairIconSize; ++row) {
        uint32_t pixels = WheelchairIcon[row];
        for (int col = 0; pixels && col < WheelchairIconSize; ++col, pixels <<= 1) {
            if (pixels & 0x80000000u)
                panel.writeFillRect(start + col * scale, start + row * scale, scale, scale, GC9A01A_WHITE);
        }
    }
    panel.endWrite();
}

void clockFace() {
    time_t utc = time(nullptr);
    if (!voiceClockReady(utc)) {
        if (lastSecond != -2) label(UnsetLabel, UnsetWidth, 132, GC9A01A_WHITE);
        lastSecond = -2;
        return;
    }
    utc += 8 * 3600;
    struct tm local{};
    gmtime_r(&utc, &local);
    if (local.tm_sec == lastSecond) return;
    if (lastSecond == -2) panel.fillRect(30, 125, 180, 48, GC9A01A_BLACK);
    char now[12];
    strftime(now, sizeof(now), "%H:%M:%S", &local);
    lastSecond = local.tm_sec;
    number(now, 138);
}

// One short, nonblocking burst. Listening continues while it is on screen.
void fireworkFrame(int frame, bool erase) {
    const int cx = 120, cy = 105;
    if (frame < 9) {
        panel.fillCircle(cx, 190 - frame * 10, 3, erase ? GC9A01A_BLACK : GC9A01A_YELLOW);
        return;
    }
    const int step = frame - 8;
    const uint16_t colors[] = {0xfea0, 0xf9b0, mint, 0x767f};
    for (int i = 0; i < 24; ++i) {
        const float a = i * (2 * PI / 24);
        const float radius = step * (i % 2 ? 2.7f : 3.5f);
        panel.fillCircle(cx + lroundf(cosf(a) * radius),
                         cy + lroundf(sinf(a) * radius + step * step * .045f),
                         2, erase ? GC9A01A_BLACK : colors[i % 4]);
    }
}

void draw(View next) {
    view = next;
    resultAt = millis();
    lastFrame = lastSecond = -1;
    panel.fillScreen(GC9A01A_BLACK);
#if VOICE_STAGE >= 2
    ringDots = -1;  // fillScreen already cleared the previous ring
#endif
    panel.drawCircle(120, 120, 113, mint);
    switch (view) {
        case View::Loading: label(LoadingLabel, LoadingWidth, 100, mint); break;
        case View::Waiting: drawWheelchairIcon(); break;
        case View::Listening:
            label(ListenLabel, ListenWidth, 42, mint);
            if (voiceUsesNewVocabulary()) {
                label(TemperaturePromptLabel, TemperaturePromptWidth, 85, GC9A01A_WHITE);
                label(ClockPromptLabel, ClockPromptWidth, 120, GC9A01A_WHITE);
            } else {
                label(CommandLabel, CommandWidth, 85, GC9A01A_WHITE);
                label(ClockLabel, ClockWidth, 120, GC9A01A_WHITE);
            }
            label(FireworksLabel, FireworksWidth, 155, GC9A01A_WHITE);
            break;
        case View::Temperature: {
            label(TemperatureLabel, TemperatureWidth, 72, mint);
            const bool fresh = !isnan(celsius) && millis() - okAt <= 6500;
            if (fresh) {
                char value[16];
                snprintf(value, sizeof(value), "%.1f C", celsius);
                number(value, 140);
            } else label(NoReadingLabel, NoReadingWidth, 135, GC9A01A_WHITE);
            Serial.printf("VOICE display temp=%.1f fresh=%d\n", celsius, fresh);
            break;
        }
        case View::Clock:
            label(TimeTitleLabel, TimeTitleWidth, 72, mint);
            clockFace();
            Serial.printf("VOICE display clock utc=%lld\n", (long long)time(nullptr));
            break;
        case View::Fireworks:
            fireworkFrame(0, false);
            lastFrame = 0;
            Serial.println("VOICE display fireworks");
            break;
        case View::InitError: label(ErrorLabel, ErrorWidth, 100, GC9A01A_RED); break;
        case View::AudioError: label(AudioErrorLabel, AudioErrorWidth, 100, GC9A01A_RED); break;
    }
}

bool voiceAvailable() {
    return view != View::InitError && view != View::AudioError;
}

void resources(const char *stage) {
    const uint32_t ram = MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT;
    const uint32_t ext = MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT;
    Serial.printf("VOICE resource stage=%s internal_free=%u internal_min=%u psram_free=%u psram_min=%u\n",
                  stage, heap_caps_get_free_size(ram), heap_caps_get_minimum_free_size(ram),
                  heap_caps_get_free_size(ext), heap_caps_get_minimum_free_size(ext));
}

// Optional USB time source. 'T'+10 Unix digits+'\n' sets the clock.
// 'S' plays a fixed test phrase through the speaker, bypassing recognition.
// 'V' steps the playback trim 6 dB and replays that phrase, for A/B by ear.
// '?' only reports status; none of these messages can open the voice command window.
void pollSerial() {
    static char digits[11]{};
    static int count = -1;
    while (Serial.available()) {
        const int ch = Serial.read();
        if (ch == '?') {
            Serial.println(voiceAvailable() ? "VOICE ready" : "VOICE unavailable");
            resources("query");
            count = -1;
        } else if (ch == 'T') count = 0;
        else if (ch == 'S') {
            // Speaker self-test: bypasses recognition and the DHT11 reading.
            Serial.printf("VOICE speak test queued=%d\n", voiceSpeakTemperature(23.0f, true));
            count = -1;
        }
        else if (ch == 'V') {
            // Trim, then replay the same phrase so one keystroke is one A/B step.
            voiceSpeakCycleTrim();
            Serial.printf("VOICE speak test queued=%d\n", voiceSpeakTemperature(23.0f, true));
            count = -1;
        }
        else if (ch == 'B') {
            // Acoustic self-test: 1 kHz tone, microphone envelope analysed while it plays.
            meter::toneStart();
            voiceSpeakTone(1000, 1500);
            meter::toneReport();
            count = -1;
        }
        else if (ch == 'M') { voiceDumpMeter(); count = -1; }
        else if (ch == 'P') { voicePrintPipeline(); count = -1; }
        else if (ch == 'N') { voiceToggleNs(); count = -1; }
        else if (ch == 'G') { voiceCycleGain(); count = -1; }
        else if (ch == 'R') { voiceResetCounters(); count = -1; }
        else if (count >= 0 && count < 10 && ch >= '0' && ch <= '9') digits[count++] = ch;
        else {
            if (ch == '\r' && count == 10) continue;
            if (ch == '\n' && count == 10 && setVoiceClock(atoll(digits)))
                Serial.println("VOICE clock synced");
            count = -1;
        }
    }
}

void setup() {
#if VOICE_STAGE >= 1 && ARDUINO_USB_MODE && ARDUINO_USB_CDC_ON_BOOT
    // A stalled host must not block mic-feed or voice-detect on diagnostic output.
    Serial.setTxBufferSize(kUsbTxBytes);
    Serial.setTxTimeoutMs(0);
#endif
    Serial.begin(115200);
    sensor.begin();
    SPI.begin(12, -1, 11, 9);
    panel.begin();
    events = xQueueCreate(8, sizeof(VoiceEvent));
    draw(View::Loading);
    resources("before");
    const bool ready = events && startRecognizer(events);
    draw(ready ? View::Waiting : View::InitError);
    Serial.println(ready ? "VOICE ready" : "VOICE init failed");
    // The speaker shares the microphone's I2S port, so it can only start once
    // the recognizer has created both channels.
    const bool speaker = ready && voiceSpeakerStart();
    Serial.printf("VOICE speaker ready=%d\n", speaker);
    resources("after");
    startVoiceClock();
}

void loop() {
    static uint32_t reported = 0;
    const uint32_t now = millis();
    pollSerial();
    pollVoiceClock(now);
    if (now - readAt >= 2200) {
        readAt = now;
        const float value = sensor.readTemperature();
        if (!isnan(value)) { celsius = value; okAt = now; }
    }
    VoiceEvent event;
    while (events && xQueueReceive(events, &event, 0) == pdTRUE && voiceAvailable()) {
        switch (event) {
            case VoiceEvent::Wake:
                if (view != View::Listening) draw(View::Listening);
                break;
            case VoiceEvent::Timeout: draw(View::Waiting); break;
            case VoiceEvent::Temperature: {
                draw(View::Temperature);
                voiceSpeakTemperature(celsius, !isnan(celsius) && millis() - okAt <= 6500);
                break;
            }
            case VoiceEvent::Clock: {
                draw(View::Clock);
                time_t utc = time(nullptr);
                if (voiceClockReady(utc)) {
                    utc += 8 * 3600;
                    struct tm local{};
                    gmtime_r(&utc, &local);
                    voiceSpeakClock(local.tm_hour, local.tm_min, true);
                } else {
                    voiceSpeakClock(0, 0, false);
                }
                break;
            }
            case VoiceEvent::Fireworks: draw(View::Fireworks); break;
            case VoiceEvent::Fault: draw(View::AudioError); Serial.println("VOICE audio fault"); break;
        }
    }
    const uint32_t age = millis() - resultAt;
    if (view == View::Clock) clockFace();
    if (view == View::Fireworks) {
        const int frame = std::min((int)(age / 65), 28);
        if (frame != lastFrame) {
            fireworkFrame(lastFrame, true);
            fireworkFrame(frame, false);
            lastFrame = frame;
            if (frame == 28) Serial.println("VOICE fireworks burst complete");
        }
    }
    if ((view == View::Temperature || view == View::Clock || view == View::Fireworks) && age >= 3500)
        draw(View::Waiting);
#if VOICE_STAGE >= 2
    if (view == View::Listening) {
        const uint32_t left = std::min(voiceWindowRemainingMs(), kRingWindowMs);
        const bool blinking = left < 2000 && (now / 200) % 2;
        renderRing(kRingDots * left / (int)kRingWindowMs, !blinking);
    }
#endif
    if (now - reported >= 10000) { reported = now; resources("running"); }
    delay(8);
}
