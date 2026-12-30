# tinyasr-srt

A fast, local, offline CLI tool that generates synchronized `.srt` subtitles from video or audio files **without decoding or playing the video**.

Built directly on [dkaraush/tinyasr](https://github.com/dkaraush/tinyasr) (zero-dependency pure Rust INT4 Zipformer + Silero VAD + TinyLID) and `ffmpeg`.

## How It Works

```mermaid
flowchart LR
    subgraph Input["1. Input"]
        A["Video / Audio / Folder<br/>(Right-click, Drag & Drop, Picker, CLI)"]
    end

    subgraph Extract["2. Audio Pipe (Zero Video Decode)"]
        B["ffmpeg -vn<br/>-ac 1 -ar 16000 -f s16le pipe:1<br/>(optional --track / --clean)"]
    end

    subgraph Prep["3. Language & Context"]
        C["TinyLID + Silero VAD<br/>(opening ~45s if --lang omitted,<br/>fallback: en)"]
        D["Context Biasing<br/>filename title / --glossary"]
        M[("Model Cache<br/>*.tzf + silero_vad.onnx + tinylid.bin<br/>(downloaded once)")]
    end

    subgraph ASR["4. Offline ASR (tinyasr)"]
        E["Chunked Full-Context Pass<br/>1s PCM chunks · INT4 Zipformer<br/>Silero VAD + EOU · ~2-3 MiB audio RAM"]
    end

    subgraph Out["5. SRT Generation"]
        F["Cue Formatter (src/srt.rs)<br/>gap > 0.6s · max 42 ch/line (2 lines)<br/>max 5.5s · non-overlapping"]
        G["video.srt<br/>(next to input, or -o path)"]
    end

    A --> B
    B -->|"16 kHz mono PCM stream"| C
    B -->|"16 kHz mono PCM stream"| E
    A -.->|"stem / glossary"| D
    M -.-> C
    M -.-> E
    C -->|"lang code"| E
    D -->|"ContextGraph"| E
    E -->|"word timestamps"| F
    F --> G
```

## Easiest Ways to Use (Windows)

`tinyasr-srt.exe` is installed to `%LOCALAPPDATA%\tinyasr-srt\bin` (on `PATH`) with a **Desktop shortcut**:

1. **Right-click in File Explorer:** Right-click any video, audio file, or folder → **Generate Subtitles (.srt)** *(on Windows 11, click **Show more options** first, or press `Shift+F10`)*
2. **Drag & drop** one or more videos (or a whole folder of videos) onto the **`tinyasr-srt`** Desktop shortcut.
3. **Double-click** the **`tinyasr-srt`** Desktop shortcut to pick one or more files in the Windows Open File dialog.
4. **Run from any terminal:**
   ```powershell
   tinyasr-srt movie.mkv
   tinyasr-srt "C:\Movies\Season 1"
   ```

To install/remove the right-click menu (no admin rights required):
```powershell
.\scripts\install-context-menu.ps1
.\scripts\uninstall-context-menu.ps1
```

The `.srt` file is saved right next to each video. In batch/folder mode, files that already have a `.srt` are skipped automatically (pass `--overwrite` to redo them).

## Options

```powershell
# Explicit English + dialogue cleanup + custom output path
tinyasr-srt movie.mkv --lang en --clean -o movie.en.srt

# Select audio track by language or stream index (for multi-track .mkv files)
tinyasr-srt movie.mkv --track eng --clean
tinyasr-srt movie.mkv --track 1

# Redo existing .srt files in a folder
tinyasr-srt "C:\Movies\Season 1" --overwrite

# Custom model cache directory and thread count
tinyasr-srt lecture.mp4 --lang en --model-dir .\models --threads 4
```

| Flag | Description |
| --- | --- |
| `-o, --output <path>` | Output `.srt` path (single input only; default: `<input_stem>.srt` next to input) |
| `--track <index\|lang>` | Select audio track by index (e.g. `1`) or language (e.g. `eng`) |
| `--clean` | Apply speech-band filter (`highpass=f=80,lowpass=f=8000,loudnorm`) |
| `--overwrite` | Re-generate `.srt` even if it already exists |
| `--lang <code\|auto>` | Language code (default: auto-detect via TinyLID, fallback `en`) |
| `--glossary <path>` | Text file of hotwords/names (one per line, `#` comments ignored) for biasing |
| `--no-context` | Disable automatic hotword biasing from the video filename/title |
| `--model-dir <dir>` | Cache directory for TinyASR models (default: `%LOCALAPPDATA%\tinyasr-srt\models`) |
| `--threads <n>` | Worker threads for inference (default: `min(4, cpu count)`) |
| `--beam <n>` | Beam width for full-context pass (default: `4`, `1` = greedy) |
| `--ffmpeg <path>` | Custom path to `ffmpeg` executable |

## Build from Source

```powershell
winget install Rustlang.Rustup
winget install Gyan.FFmpeg
cargo build --release
```

`tinyasr` is fetched automatically as a pinned Cargo git dependency — no manual clone needed. The binary is built at `target\release\tinyasr-srt.exe`.

## Quick Test (Windows)

```powershell
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$s.SetOutputToWaveFile("$PWD\sample.wav")
$s.Speak("Hello world. This is a quick offline subtitle test using tiny A S R.")
$s.Dispose()

tinyasr-srt .\sample.wav --lang en
Get-Content .\sample.srt
```
