# `tinyasr-srt`: Deep Analysis & Comparison

A technical and practical breakdown of `tinyasr-srt` — its real disk/memory footprint, measured CPU performance, architecture, setup time, tradeoffs, and how it compares to other local and cloud subtitle generators.

---

## Executive Summary

`tinyasr-srt` is a **1.77 MB** native Rust CLI that pipes audio directly from `ffmpeg -vn` (zero video decoding) into [`dkaraush/tinyasr`](https://github.com/dkaraush/tinyasr) (quantized INT4 Zipformer + Silero VAD + TinyLID) and emits properly formatted, non-overlapping `.srt` subtitles.

On this machine (CPU only, 4 threads, `beam=4`), it transcribed a **15-minute video (95.8 MB `.mp4`) in 27.36 seconds (`33.0×` realtime, `RTF 0.030`)** with automatic language detection (`en`, `p=0.98`) and zero flags.

| Strength | Weak Spot |
| --- | --- |
| Tiny runtime footprint (**43.3 MB** incl. models) | Lower accuracy on rare proper nouns & heavy jargon |
| Very fast CPU-only inference (**~33× RT** on a 15-min video) | No GPU acceleration (doesn't usually need it) |
| Zero Python, PyTorch, CUDA, or runtime DLLs | Only 1-line-command `ffmpeg` dependency external |
| 1-click Windows File Explorer right-click menu + drag-and-drop | Smaller model capacity than Whisper Large / cloud APIs |
| 100% offline, private, and free | Slightly more phonetic typos on chaotic movie audio |

---

## 1. Exact Footprint Breakdown (Measured Locally)

A common point of confusion is separating **what the installed app needs** from **what sits in the dev workspace**.

### A. Installed Runtime (What a User Actually Keeps)

| Component | Path | Size | Notes |
| --- | --- | ---: | --- |
| `tinyasr-srt.exe` | `%LOCALAPPDATA%\tinyasr-srt\bin\` | **1.77 MB** | Single native Rust binary, zero extra DLLs |
| `en-es-it-pt.tzf` | `%LOCALAPPDATA%\tinyasr-srt\models\` | **35.21 MB** | Uncompressed INT4 model (4 languages: `en`, `es`, `it`, `pt`) |
| `tinylid.bin` | `%LOCALAPPDATA%\tinyasr-srt\models\` | **4.24 MB** | Optional auto language detection (78 languages) |
| `silero_vad.onnx` | `%LOCALAPPDATA%\tinyasr-srt\models\` | **2.10 MB** | Voice activity detection |
| **Total `tinyasr-srt`** | | **43.32 MB** | *(**39.08 MB** if skipping `tinylid.bin` via `--lang`)* |
| `ffmpeg` *(external)* | via `winget install Gyan.FFmpeg` | ~150–400 MB | Shared system tool (smaller essentials builds exist) |

Each additional language pack downloaded later adds **~30–38 MB** once.

### B. Dev Workspace (`c:\Users\kusha\subgen` — ~2.74 GB)

| Folder / File | Size | Why It Exists | Needed to Run? |
| --- | ---: | --- | --- |
| `tinyasr\.git\` | **1,299.16 MB** | Git's copy of all 38 shipped language packs | **No** |
| `tinyasr\models\` | **1,297.97 MB** | All 38 compressed `.tzf.gz` packs (75 languages) | **No** |
| `target\` | **208.24 MB** | Rust debug + release build cache | **No** |
| `tinyasr\web\` + `src\` | **4.24 MB** | Upstream tinyasr source & web demo | Rebuild only |
| **Your actual repo** (`src\`, `scripts\`, `Cargo.*`, `README.md`, `.git\`) | **0.08 MB** | The entire `tinyasr-srt` codebase | Source only |

> **Why this matters:** Switching `Cargo.toml` from a local path dependency (`tinyasr = { path = "tinyasr" }`) to a git dependency lets you delete `tinyasr\` and `target\`, reclaiming **~2.8 GB** immediately while keeping the installed app identical.

---

## 2. Why It Is So Fast & Small (Architecture)

1. **Zero video decoding:**
   ```text
   ffmpeg -nostdin -hide_banner -loglevel error -i <input> -vn -ac 1 -ar 16000 -f s16le pipe:1
   ```
   The video stream is never decoded, rendered, or played, and no giant intermediate `.wav` file is written to disk. Audio is streamed in 1-second PCM chunks (`16,000` samples) straight over stdout pipe.
2. **Pure Rust INT4 Zipformer engine:**
   `tinyasr` has zero Cargo dependencies (`[dependencies]` is empty). Weights stay **4-bit quantized in memory**, using hand-written SIMD kernels for x86_64 (`AVX-512 VNNI`, `AVX-VNNI`, `AVX2`, `AVX`) and ARM (`i8mm`, `dotprod`, `NEON`).
3. **Bounded sliding-window RAM:**
   Already-decoded audio and VAD flags are drained behind a 4-second lookback window. Even a 2-hour movie uses only **~2–3 MiB** of audio buffer RAM (~120 MiB total RAM with the model loaded).
4. **Built-in Silero VAD & end-of-turn detection:**
   Silence, music, and non-speech segments are skipped or chunked cleanly at sentence boundaries before full-context decoding runs.
5. **Model reuse in batch mode:**
   When processing a folder or multi-file drag-and-drop, the loaded model stays in memory across files instead of reloading per video.
6. **Direct Rust integration (no Python/FFI tax):**
   No interpreter startup, no `numpy`/`torch`/`ctranslate2` runtime, no DLL hell, and no C-API marshaling overhead.

---

## 3. Measured Benchmarks (This Machine)

All measurements below were run on this Windows machine with `threads=4`, `beam=4`, CPU only:

| Test Case | Audio Duration | Wall Time | Speed | RTF | Output |
| --- | ---: | ---: | ---: | ---: | --- |
| Short TTS clip (`--lang en --clean`) | 3.4s | 0.26s | **13.3× RT** | 0.075 | 1 cue / 6 words |
| TTS clip (cold auto-detect + model extract) | 9.0s | 1.05s | **8.6× RT** | 0.116 | 3 cues / 20 words |
| TTS clip (warm `--lang en --clean`) | 9.0s | 0.73s | **12.4× RT** | 0.081 | 3 cues / 20 words |
| Batch folder — clip 1 (loads model) | 2.0s | 0.51s | **3.9× RT** | 0.255 | 1 cue / 3 words |
| Batch folder — clip 2 (model reused) | 2.1s | 0.13s | **15.2× RT** | 0.066 | 1 cue / 3 words |
| **Real 15-min YouTube `.mp4` (95.8 MB, auto-detect `'en'` `p=0.98`)** | **902.4s** | **27.36s** | **33.0× RT** | **0.030** | **217 cues / 2,760 words** |

*Extrapolated movie time at `RTF 0.030` (CPU only):*
- **45-min TV episode:** ~**80 seconds**
- **2-hour movie:** ~**3.6 minutes**

### Real-World Accuracy Observation

On the 15-minute NBA video (`Steph Curry Has Never Had This Before.mp4`), sentence structure, punctuation, and cue timing were clean and immediately watchable. The expected weakness of a ~35 MB INT4 model appeared on rare proper nouns:

- *"Kristaps Porziņģis"* → *"Chris Oz for Zingus"*
- *"Steph"* → *"Staff"* (in one line; *"Steph"* correctly elsewhere)

---

## 4. Setup Time for a New User

| Install Path | Estimated Time | Prerequisites |
| --- | ---: | --- |
| **Pre-built release `.exe`** *(recommended for GitHub Releases)* | **~30–60 sec** | `winget install Gyan.FFmpeg` + run `install-context-menu.ps1` |
| **From source (Rust already installed)** | **~1–2 min** | `cargo build --release` |
| **From source (fresh Windows machine)** | **~3–5 min** | Install Rustup + FFmpeg + clone + release build |
| **First-run model download** *(one-time)* | **~5–15 sec** | ~30–38 MB download over typical Wi-Fi |

---

## 5. Comparison vs. Other Alternatives

*(Speed numbers for other tools are typical ranges on a modern desktop CPU; GPU-enabled Whisper tools run much faster when you have an NVIDIA/Apple Silicon GPU.)*

| Tool | Local Footprint | RAM Usage | CPU Speed | GPU Speed | Accuracy (General) | Rare Proper Nouns & Noise | Languages | Setup Friction | Everyday UX | Cost / Privacy |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **`tinyasr-srt`** | **~43 MB** *(+ ffmpeg)* | **~120 MB** | **~33× RT** *(measured)* | N/A (CPU only) | Good (strong for size) | Fair (phonetic errors on rare names) | 75 | **Very low** *(1 exe + ffmpeg)* | **Best** *(right-click, drag & drop, batch, CLI)* | Free, 100% offline |
| **`whisper.cpp` (base/small)** | ~150–500 MB | ~400 MB–1 GB | ~2–10× RT | Very fast (CUDA/Metal/Vulkan) | Good (`small` > `tinyasr` slightly) | Better on `small`/`medium` | 99 | Medium *(manual binary + model download)* | CLI-first (no Explorer menu by default) | Free, 100% offline |
| **`faster-whisper` (Python)** | ~500 MB–2+ GB | ~1–4 GB | ~4–15× RT *(INT8)* | **Very fast** (CUDA) | Very good (`medium`/`large-v3`) | Strong (`large-v3`) | 99 | High *(Python, venv, pip, CUDA/cuDNN)* | Script/CLI-oriented | Free, 100% offline |
| **`openai-whisper` (PyTorch)** | **2–6+ GB** | ~2–8 GB | ~0.5–3× RT | Fast (CUDA) | Very good (`large-v3`) | Strong (`large-v3`) | 99 | Highest *(PyTorch + CUDA + ffmpeg)* | CLI/Python only | Free, 100% offline |
| **Subtitle Edit / Buzz (GUI)** | ~500 MB–3 GB | ~1–5 GB | Depends on Whisper backend | Fast w/ CUDA | Very good on large models | Strong on large models | 99 | Low–Medium *(installer + model download)* | Easy GUI, slower multi-click workflow | Free, 100% offline |
| **Cloud APIs** *(OpenAI, Deepgram, AssemblyAI)* | ~0 MB local | Minimal | ~10–50× RT *(upload + API)* | Cloud GPUs | **Best** | **Best** (context, slang, jargon) | 90+ | Low–Medium *(API key + billing)* | Great once scripted | Paid per min; sends audio to cloud |

### Ease-of-Use Comparison (Steps to Subtitle One Video)

| Tool | Steps to Go from File → `.srt` |
| --- | --- |
| **`tinyasr-srt`** | Right-click video → **Generate Subtitles (.srt)** *(1 click; or drag onto Desktop icon)* |
| **Subtitle Edit / Buzz** | Open app → load video → pick model/language → generate → export/save `.srt` |
| **`whisper.cpp` / `faster-whisper`** | Open terminal → activate env (Python) → remember flags & model path → run command |
| **Cloud API** | Write/run upload script → wait for upload + billing → download transcript |

---

## 6. When to Choose What

- **Choose `tinyasr-srt` when:**
  - You want **instant, zero-friction subtitles** on local movies, lectures, podcasts, or YouTube downloads.
  - You care about **tiny disk/RAM footprint** and **fast CPU-only speed** without a dedicated GPU.
  - You want **100% offline privacy** and zero API costs.
- **Choose `whisper.cpp` or `faster-whisper` (`large-v3`) when:**
  - You have a strong GPU and need **maximum local accuracy** on heavy accents, overlapping speakers, or loud SFX/music.
  - You're transcribing niche technical talks, anime/foreign films with difficult names, or production-grade captions.
- **Choose Cloud APIs (Deepgram / OpenAI / AssemblyAI) when:**
  - Accuracy on rare proper nouns, speaker diarization, and noisy real-world audio matters more than cost or keeping audio local.

---

## 7. Current Limitations & High-Leverage Upgrades

1. **Proper-noun accuracy → add `--context` hotwords:**
   `tinyasr::Transcription` already exposes `set_context(...)` / `set_context_phrases(...)`. Automatically feeding the video filename/title (or an optional `--glossary names.txt`) biases beam search toward rare names without increasing model size.
2. **Dev repo size → switch `Cargo.toml` to a git dependency:**
   Replaces the local 2.6 GB `tinyasr\` clone so anyone can run `git clone ... && cargo build --release` in one step.
3. **Zero-setup distribution → GitHub Actions release binaries + `install.ps1`:**
   Publish pre-built `tinyasr-srt.exe` on GitHub Releases so end users never need Rust installed.
4. **Windows 11 top-level right-click menu:**
   Classic `HKCU\...\shell` entries appear under **Show more options** (`Shift+F10`) on Windows 11. Adding a thin sparse MSIX package would promote it to the primary Windows 11 context menu if desired.
5. **More output formats & speed preset:**
   Adding `--format srt,vtt,txt` and `--fast` (`--beam 1`) takes only a few lines of Rust and makes the CLI even more versatile.
6. **Smart `--clean` default for noisy movie audio:**
   `--clean` runs `highpass=f=80,lowpass=f=8000,loudnorm` with minimal speed penalty (`13.3× RT` measured on the test clip). Exposing a toggleable default or `--raw` flag can help dialogue buried under movie SFX.
