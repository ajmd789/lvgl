#include "voice_vocabulary.h"
#include <Arduino.h>
#include <string.h>

namespace {
struct Word {
    char *text;
    int id;
    VoiceIntent intent;
};
const Word *activeWords = nullptr;
int activeWordCount = 0;
bool newVocabulary = false;

// mn7_cn carries a subword (BPE) vocabulary, not a phoneme table. Feeding the
// phrase through phonemes[] skips the G2P and lets the library take the
// phrase_init_from_subword_tokens path: "hun da ren" -> "\u2581hun \u2581da \u2581ren".
void toSubword(const char *text, char *out, size_t size) {
    const char kMark[] = "\xe2\x96\x81";  // U+2581, the word-start marker
    size_t n = 0;
    memcpy(out, kMark, 3);  // every syllable carries the marker, including the first
    n = 3;
    for (const char *p = text; *p && n + 5 < size; ++p) {
        if (*p == ' ') {
            out[n++] = ' ';
            memcpy(out + n, kMark, 3);
            n += 3;
        } else {
            out[n++] = *p;
        }
    }
    out[n] = 0;
}

// Publish the routing table only when all phrases were accepted.
bool installVocabulary(esp_mn_iface_t *mn, model_iface_data_t *decoder, Word *list, int count) {
    static esp_mn_phrase_t phrases[5]{};
    static esp_mn_node_t nodes[5]{};
    static esp_mn_node_t root{};
    static char subword[5][128];
    root.next = nodes;
    for (int i = 0; i < count; ++i) {
        toSubword(list[i].text, subword[i], sizeof(subword[i]));
        Serial.printf("VOICE word subword=%s\n", subword[i]);
        phrases[i].string = list[i].text;
        phrases[i].phonemes = subword[i];
        phrases[i].command_id = list[i].id;
        nodes[i].phrase = &phrases[i];
        nodes[i].next = i + 1 < count ? &nodes[i + 1] : nullptr;
    }
    const auto *errors = mn->set_speech_commands(decoder, &root);
    Serial.printf("VOICE words count=%d rejected=%d\n", count, errors ? (int)errors->num : -1);
    if (!errors || errors->num != 0) return false;
    activeWords = list;
    activeWordCount = count;
    return true;
}
} // namespace

VoiceIntent voiceCommandIntent(int id) {
    for (int i = 0; i < activeWordCount; ++i) {
        if (activeWords[i].id == id) return activeWords[i].intent;
    }
    return VoiceIntent::Unknown;
}

bool voiceUsesNewVocabulary() {
    return newVocabulary;
}

bool voiceInstallCommands(esp_mn_iface_t *mn, model_iface_data_t *decoder) {
    if (kDebugTrio) {
        // Confusion test: one id per variant, no action commands (4.5.3).
        static char wake[] = "hun da ren";
        static char brother[] = "hun da ge";
        static char junior[] = "hun xiao ge";
        static Word trio[] = {{wake, 1, VoiceIntent::Wake}, {brother, 2, VoiceIntent::Wake},
                              {junior, 3, VoiceIntent::Wake}};
        if (installVocabulary(mn, decoder, trio, 3)) return true;
        Serial.println("VOICE trio vocabulary rejected");
        return false;
    }
    static char wake[] = "hun da ren";
    static char fireworks[] = "fang yan hua";
#if VOICE_STAGE >= 4
    static char temperature[] = "wen du duo shao";
    static char clock[] = "xian zai ji dian";
    static Word preferred[] = {{temperature, 1, VoiceIntent::Temperature}, {wake, 2, VoiceIntent::Wake},
                               {clock, 3, VoiceIntent::Clock}, {fireworks, 4, VoiceIntent::Fireworks}};
    if (installVocabulary(mn, decoder, preferred, 4)) {
        newVocabulary = true;
        return true;
    }
    Serial.println("VOICE vocabulary rejected, using legacy list");
#endif
    static char legacyTemperature[] = "kan wen du";
    static char twice[] = "hun da ren hun da ren";
    static char legacyClock[] = "kan shi jian";
    static Word fallback[] = {{legacyTemperature, 1, VoiceIntent::Temperature}, {wake, 2, VoiceIntent::Wake},
                              {twice, 3, VoiceIntent::Wake}, {legacyClock, 4, VoiceIntent::Clock},
                              {fireworks, 5, VoiceIntent::Fireworks}};
    return installVocabulary(mn, decoder, fallback, 5);
}
