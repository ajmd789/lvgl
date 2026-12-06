#pragma once
#include "voice_params.h"
#include <esp_mn_iface.h>
#include <esp_mn_models.h>

enum class VoiceIntent { Unknown, Wake, Temperature, Clock, Fireworks };

// Registers the wake word and the action commands. When kDebugTrio is set it
// registers the three near-homophone wake words instead, for the confusion test.
bool voiceInstallCommands(esp_mn_iface_t *mn, model_iface_data_t *decoder);
VoiceIntent voiceCommandIntent(int id);
bool voiceUsesNewVocabulary();
