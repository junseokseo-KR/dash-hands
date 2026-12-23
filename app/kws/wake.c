#include "c-api.h"
#include <stdlib.h>
#include <string.h>

// A separate recognizer starts after wake-up. It never consumes standby PCM.
typedef struct {
    const SherpaOnnxOnlineRecognizer *model;
    const SherpaOnnxOnlineStream *stream;
} Speech;

// Keep only the read-only model between requests. Destroy all utterance state
// even on cancellation, before the worker goes idle.
int speech_stream(Speech *s, int active) {
    if (s->stream) SherpaOnnxDestroyOnlineStream(s->stream);
    s->stream = active ? SherpaOnnxCreateOnlineStream(s->model) : NULL;
    return !active || s->stream != NULL;
}

void speech_close(Speech *s) {
    if (!s) return;
    if (s->stream) SherpaOnnxDestroyOnlineStream(s->stream);
    if (s->model) SherpaOnnxDestroyOnlineRecognizer(s->model);
    free(s);
}

Speech *speech_open(const char *encoder, const char *decoder, const char *joiner,
                    const char *tokens, float initial_silence) {
    SherpaOnnxOnlineRecognizerConfig c = {0};
    c.feat_config.sample_rate = 16000;
    c.feat_config.feature_dim = 80;
    c.model_config.transducer.encoder = encoder;
    c.model_config.transducer.decoder = decoder;
    c.model_config.transducer.joiner = joiner;
    c.model_config.tokens = tokens;
    c.model_config.provider = "cpu";
    c.model_config.num_threads = 1;
    // Boost Android Auto vocabulary in the beam. Tokens use the model's
    // SentencePiece word boundary, including both spellings of 대시보드.
    c.decoding_method = "modified_beam_search";
    c.max_active_paths = 4;
    c.hotwords_buf = "▁ 앱\n▁ 앱 ▁목 록\n▁대 시 보 드\n▁대 시 ▁보 드\n"
                     "▁네 이 버\n▁지 도\n▁네 이 버 ▁지 도\n▁네 이 버 ▁지 도 ▁열 어\n"
                     "▁유 튜 브\n▁ 뮤 직\n▁취 소\n";
    c.hotwords_buf_size = strlen(c.hotwords_buf);
    c.hotwords_score = 2.5f;
    c.enable_endpoint = 1;
    c.rule1_min_trailing_silence = initial_silence;
    c.rule2_min_trailing_silence = 1.1f;
    c.rule3_min_utterance_length = 30.f;
    Speech *s = calloc(1, sizeof(*s));
    if (!s) return NULL;
    s->model = SherpaOnnxCreateOnlineRecognizer(&c);
    if (s->model) s->stream = SherpaOnnxCreateOnlineStream(s->model);
    if (!s->stream) { speech_close(s); return NULL; }
    return s;
}

// Read-only preview for Pocket. Never treat this hypothesis as a command.
int speech_preview(Speech *s, char *dst, int capacity) {
    const SherpaOnnxOnlineRecognizerResult *r = SherpaOnnxGetOnlineStreamResult(s->model, s->stream);
    if (!r) return 0;
    int n = r->text ? (int)strlen(r->text) : 0;
    if (n > 0 && n <= capacity) memcpy(dst, r->text, n);
    SherpaOnnxDestroyOnlineRecognizerResult(r);
    return n <= capacity ? n : 0;
}

// Return a complete utterance only. Partial hypotheses must never trigger actions.
int speech_feed(Speech *s, const int16_t *pcm, char *dst, int capacity) {
    float audio[960];
    for (int i=0; i<960; ++i) audio[i] = pcm[i] / 32768.f;
    SherpaOnnxOnlineStreamAcceptWaveform(s->stream, 48000, audio, 960);
    while (SherpaOnnxIsOnlineStreamReady(s->model, s->stream)) {
        SherpaOnnxDecodeOnlineStream(s->model, s->stream);
        if (!SherpaOnnxOnlineStreamIsEndpoint(s->model,s->stream)) continue;
        const SherpaOnnxOnlineRecognizerResult *r = SherpaOnnxGetOnlineStreamResult(s->model,s->stream);
        if (!r) return -1;
        int n = r->text ? (int)strlen(r->text) : 0;
        if (n > 0 && n <= capacity) memcpy(dst,r->text,n);
        SherpaOnnxDestroyOnlineRecognizerResult(r);
        if (!n) {
            SherpaOnnxOnlineStreamReset(s->model, s->stream);
            return -2;
        } // Endpoint with no recognized speech.
        return n <= capacity ? n : -1;
    }
    return 0;
}

// The stream and model are owned by one capture worker. No network or file output.
typedef struct {
    const SherpaOnnxKeywordSpotter *model;
    const SherpaOnnxOnlineStream *stream;
} Wake;

void wake_close(Wake *w) {
    if (!w) return;
    if (w->stream) SherpaOnnxDestroyOnlineStream(w->stream);
    if (w->model) SherpaOnnxDestroyKeywordSpotter(w->model);
    free(w);
}

Wake *wake_open(const char *encoder, const char *decoder, const char *joiner,
                const char *tokens, float threshold) {
    SherpaOnnxKeywordSpotterConfig c = {0};
    c.feat_config.sample_rate = 16000;
    c.feat_config.feature_dim = 80;
    c.model_config.transducer.encoder = encoder;
    c.model_config.transducer.decoder = decoder;
    c.model_config.transducer.joiner = joiner;
    c.model_config.tokens = tokens;
    c.model_config.provider = "cpu";
    c.model_config.num_threads = 1;
    c.max_active_paths = 4;
    c.num_trailing_blanks = 1;
    c.keywords_score = 1.0f;
    c.keywords_threshold = threshold;
    c.keywords_buf = "▁ 핸 즈 @hands\n";
    c.keywords_buf_size = strlen(c.keywords_buf);
    Wake *w = calloc(1, sizeof(*w));
    if (!w) return NULL;
    w->model = SherpaOnnxCreateKeywordSpotter(&c);
    if (w->model) w->stream = SherpaOnnxCreateKeywordStream(w->model);
    if (!w->stream) { wake_close(w); return NULL; }
    return w;
}

int wake_feed(Wake *w, const int16_t *pcm) {
    float audio[960];
    for (int i=0; i<960; ++i) audio[i] = pcm[i] / 32768.f;
    SherpaOnnxOnlineStreamAcceptWaveform(w->stream, 48000, audio, 960);
    while (SherpaOnnxIsKeywordStreamReady(w->model, w->stream)) {
        SherpaOnnxDecodeKeywordStream(w->model, w->stream);
        const SherpaOnnxKeywordResult *r = SherpaOnnxGetKeywordResult(w->model, w->stream);
        if (!r) return -1;
        int match = r->keyword && r->keyword[0];
        SherpaOnnxDestroyKeywordResult(r);
        if (match) {
            SherpaOnnxResetKeywordStream(w->model, w->stream);
            return 1;
        }
    }
    return 0;
}
