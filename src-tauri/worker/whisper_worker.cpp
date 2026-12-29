// The dictation engine of macOS: Whisper through whisper.cpp, on the graphics
// chip with Metal. It speaks the protocol of whisper_worker.py, one JSON object
// per line, so Agion talks to both the same way:
//
//   stdin  : {"cmd":"transcribe","session":1,"seq":2,"final":false,
//             "language":"auto","beam_size":5,"samples":"<base64 f32le>"}
//   stdout : {"type":"ready","device":"metal","compute_type":"q5_0"}
//            {"type":"result","session":1,"seq":2,"final":false,"ok":true,
//             "text":"...","elapsed_ms":123,"language":"fr"}
//            {"type":"fatal","message":"..."}
//
// It ends with its stdin: a crash of Agion leaves nothing behind.

#include <algorithm>
#include <array>
#include <cctype>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <string>
#include <thread>
#include <vector>

#include "ggml-backend.h"
#include "json.hpp"
#include "whisper.h"

using json = nlohmann::json;

static constexpr int RATE = 16000;
/// Whisper hears 30 seconds at once. Beyond, it needs its timestamps to know
/// where the next part starts, or words are lost at the cut.
static constexpr size_t ONE_WINDOW = 29 * RATE;
/// Quieter than this from end to end, nobody spoke. Whisper would still write
/// something, such as « Merci. »
static constexpr float SILENCE = 0.003f;

static void emit(const json & line) {
    // A letter cut between two tokens must not break the line.
    std::cout << line.dump(-1, ' ', false, json::error_handler_t::replace) << std::endl;
}

static std::vector<float> decode_audio(const std::string & text) {
    static const std::array<int8_t, 256> values = [] {
        std::array<int8_t, 256> table;
        table.fill(-1);
        const char * letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        for (int i = 0; i < 64; i++) table[(uint8_t) letters[i]] = (int8_t) i;
        return table;
    }();
    std::vector<uint8_t> bytes;
    bytes.reserve(text.size() * 3 / 4);
    uint32_t bits = 0;
    int count = 0;
    for (const unsigned char letter : text) {
        if (letter == '=') break;
        const int8_t value = values[letter];
        if (value < 0) throw std::runtime_error("audio illisible");
        bits = (bits << 6) | (uint32_t) value;
        count += 6;
        if (count >= 8) {
            count -= 8;
            bytes.push_back((uint8_t) (bits >> count));
        }
    }
    std::vector<float> samples(bytes.size() / sizeof(float));
    std::memcpy(samples.data(), bytes.data(), samples.size() * sizeof(float));
    return samples;
}

/// The loudest tenth of a second, so that a short word in a long silence counts.
static float loudness(const std::vector<float> & audio) {
    const size_t step = RATE / 10;
    float most = 0;
    for (size_t start = 0; start < audio.size(); start += step) {
        const size_t end = std::min(start + step, audio.size());
        float sum = 0;
        for (size_t i = start; i < end; i++) sum += audio[i] * audio[i];
        most = std::max(most, std::sqrt(sum / (float) (end - start)));
    }
    return most;
}

static std::string trimmed(const std::string & text) {
    const auto first = text.find_first_not_of(" \t\r\n");
    if (first == std::string::npos) return "";
    return text.substr(first, text.find_last_not_of(" \t\r\n") - first + 1);
}

/// Whisper writes « ... » for a noise: without a letter or a digit, nothing was said.
static bool has_words(std::string text) {
    for (size_t at; (at = text.find("…")) != std::string::npos;) text.erase(at, std::strlen("…"));
    return std::any_of(text.begin(), text.end(), [](unsigned char letter) { return letter >= 0x80 || std::isalnum(letter); });
}

static json transcribe(whisper_context * ctx, const json & request) {
    const auto started = std::chrono::steady_clock::now();
    const bool last = request.value("final", false);
    const int beam = request.value("beam_size", 5);
    const std::string language = request.value("language", "auto");
    const std::vector<float> audio = decode_audio(request.value("samples", ""));

    std::string text;
    std::string heard;
    if (!audio.empty() && loudness(audio) >= SILENCE) {
        auto params = whisper_full_default_params(beam > 1 ? WHISPER_SAMPLING_BEAM_SEARCH : WHISPER_SAMPLING_GREEDY);
        params.beam_search.beam_size = beam;
        params.greedy.best_of = 1;
        params.n_threads = std::clamp((int) std::thread::hardware_concurrency() / 2, 1, 4);
        params.language = language.c_str();
        params.no_context = true;
        params.no_timestamps = audio.size() <= ONE_WINDOW;
        params.suppress_nst = true;
        // The live text is written again a second later: no second try for it.
        if (!last) params.temperature_inc = 0.0f;
        params.print_progress = false;
        params.print_realtime = false;
        params.print_timestamps = false;
        if (whisper_full(ctx, params, audio.data(), (int) audio.size()) != 0) {
            throw std::runtime_error("la transcription a échoué");
        }
        for (int i = 0; i < whisper_full_n_segments(ctx); i++) {
            text += whisper_full_get_segment_text(ctx, i);
        }
        if (const char * code = whisper_lang_str(whisper_full_lang_id(ctx))) heard = code;
    }
    if (!has_words(text)) text.clear();
    const auto spent = std::chrono::steady_clock::now() - started;
    return {
        {"ok", true},
        {"text", trimmed(text)},
        {"language", heard},
        {"elapsed_ms", std::chrono::duration_cast<std::chrono::milliseconds>(spent).count()},
    };
}

int main(int argc, char ** argv) {
    std::ios::sync_with_stdio(false);
    std::string model;
    for (int i = 1; i + 1 < argc; i++) {
        if (std::string(argv[i]) == "--model") model = argv[i + 1];
    }

    const auto params = whisper_context_default_params();
    whisper_context * ctx = whisper_init_from_file_with_params(model.c_str(), params);
    if (ctx == nullptr) {
        emit({{"type", "fatal"}, {"message", "le model Whisper n'a pas pu être chargé"}});
        return 1;
    }
    const bool gpu = params.use_gpu && ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_GPU) != nullptr;
    // The first run prepares the chip: done now, not on the user's first words.
    {
        std::vector<float> nothing(RATE, 0.0f);
        auto warm = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
        warm.language = "fr";
        warm.print_progress = false;
        warm.temperature_inc = 0.0f;
        whisper_full(ctx, warm, nothing.data(), (int) nothing.size());
    }
    emit({{"type", "ready"}, {"device", gpu ? "metal" : "cpu"}, {"compute_type", "q5_0"}});

    std::string line;
    while (std::getline(std::cin, line)) {
        if (line.empty()) continue;
        json request;
        json answer;
        try {
            request = json::parse(line);
            if (request.value("cmd", "") == "quit") break;
            answer = transcribe(ctx, request);
        } catch (const std::exception & error) {
            answer = {{"ok", false}, {"text", ""}, {"error", error.what()}, {"language", ""}, {"elapsed_ms", 0}};
        }
        answer["type"] = "result";
        for (const char * key : {"session", "seq", "final"}) {
            answer[key] = request.is_object() && request.contains(key) ? request[key] : json();
        }
        emit(answer);
    }
    whisper_free(ctx);
    return 0;
}
