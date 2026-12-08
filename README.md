# Hark

**Self-hosted dictation for English, Czech, and both in the same sentence.**
Speak on a KDE desktop, laptop, or Android phone. A private GPU gateway
transcribes the recording, cleans up the text, and sends it back to paste at
the cursor. The gateway keeps a searchable text history and discards the audio.

```mermaid
flowchart LR
    L["KDE Plasma<br/>hold or tap Ctrl+Space"] --> G["Your GPU gateway<br/>over Tailscale"]
    P["Android<br/>keyboard mic button"] --> G
    G --> A["Parakeet Ultra<br/>speech recognition"]
    A --> Q["Qwen3 8B<br/>cleanup with your glossary"]
    Q --> T["Text at the cursor"]
    Q --> H[(Searchable text history)]
    H -. "Add corrections to the glossary" .-> Q
```

## Dictate and teach Hark names

- **KDE Plasma Wayland.** Hold Ctrl+Space to talk or tap it to toggle.
  Ctrl+Shift+Space returns raw text. In the tray, **Paste last dictation**
  replays the last result, **Teach selected name** saves a highlighted
  spelling, and **Edit glossary** opens the glossary in your browser.
- **Android.** Choose Hark as the system voice input to use it from your
  keyboard's mic button. A floating mic bubble is also available.
- **Glossary.** Add a spelling on its own or include what Hark tends to hear,
  for example `Kubernetes: cooper netties`. The **Corrections** page shows
  recurring substitutions so you can add useful entries to the glossary.
- **Cleanup.** The local model fixes punctuation, numbers, and filler while
  preserving the spoken languages and hesitations that carry meaning, such as
  *I think*. It uses your glossary. If the rewrite guard rejects a response,
  Hark returns the raw transcript.
- **Names and jargon.** Parakeet listens with your glossary terms boosted.
  Glossary mishearings such as `Mork: Morg` are fixed exactly before cleanup.
  Czech names come out Czech, not Polish (Lukasz -> Lukáš), and colleagues'
  names follow your team directory. When a mishearing is itself an English
  word (`Wolt: vault`, `bettor: better`), the model is asked about that one
  word in its sentence and the term replaces it only when the model is
  confident. On 210 labeled past cases it fixed 25 of 26 Wolt and 11 of 25
  bettor while changing none of 127 real uses of "better". [How it works](server/README.md)

## Current setup and measured latency

My RX 6600 server uses **Parakeet Ultra Q8_0** with transcribe.cpp 0.5.2 on
Vulkan and **Qwen3:8B** through Ollama. Speculative decoding speeds up cleanup
by letting Qwen verify batches of proposed tokens. The GPU stays awake for one
hour after its last activity so short pauses in dictation sessions avoid a
wake-up. Both settings are optional. [Server setup and tuning](server/README.md#optional-latency-settings)

| Synthetic recording | Previous server median | With speculative cleanup |
|---|---:|---:|
| 27 s English with Czech names | 3.39 s | 1.88 s |
| 53 s English with Czech names | 6.79 s | 2.97 s |

These tests used the same models, glossary, and gateway, with five runs per
setting. They time local upload through the server response. All five outputs
on each of these clips matched. A Czech-heavy test gained less speed and
returned slightly different text. After applying the one-hour GPU setting,
the 27-second clip took **1.89 s** at the median across five eight-second
pauses, with identical output.

<details>
<summary>Earlier RTX 5080 speech-model benchmark</summary>

This earlier accuracy test used recorded sentences weighted 60% English, 25%
English with Czech names, and 15% Czech with English terms. Lower word error
rate is better.

<img alt="Word error rate by model: Whisper Turbo 6.2%, Whisper large-v3 6.4%, Parakeet v3 9.8%, Parakeet English 21.2%" src="docs/images/wer.svg" width="720">

| Model | Word error rate | Correct Czech names in English sentences | Warm recognition |
|---|---:|---:|---:|
| Parakeet English 0.6B | 21.2% | 2/13 | 0.04 s |
| Parakeet v3 0.6B | 9.8% | 3/13 | 0.04 s |
| Whisper large-v3 | 6.4% | 11/13 | 0.19 s |
| Whisper large-v3-turbo | 6.2% | 11/13 | 0.09 s |

This benchmark predates the Parakeet Ultra setup and measures speech
recognition alone. [Benchmark harness](server/bench/README.md)

</details>

## History and corrections

The gateway stores the raw and cleaned text in SQLite with full-text search.
The history, corrections, and glossary pages use the configured Tailscale
owner login.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/history-light.png">
  <img alt="Searchable dictation history on desktop, laptop and phone" src="docs/images/history-dark.png" width="720">
</picture>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/corrections-light.png">
  <img alt="Repeated corrections with an Add to glossary action" src="docs/images/corrections-dark.png" width="720">
</picture>

## Run it

| Component | Setup |
|---|---|
| GPU gateway | Install Ollama and pull `qwen3:8b`. Follow the [server guide](server/README.md#install) for Parakeet Ultra and Tailscale Serve. |
| KDE client | Build the Rust client and configure the gateway URL and token. [Linux guide](linux/README.md) |
| Android client | Build the Kotlin app and set the gateway URL and token. [Android guide](docs/android.md) |
| Other clients | Use `POST /v1/audio/transcriptions`. The `model` field selects `clean`, `raw`, or a custom mode. [API reference](docs/api.md) |

Run the available unit tests with `scripts/test-local.sh`. The suites use
test inputs and can run without loading speech or cleanup models.
