#pragma once
#include <freertos/FreeRTOS.h>
#include <freertos/queue.h>

enum class VoiceEvent { Wake, Temperature, Clock, Fireworks, Timeout, Fault };
// Start once at power-on. Results are delivered to the display task.
bool startRecognizer(QueueHandle_t events);
