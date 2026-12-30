mod models;
mod srt;

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use tinyasr::{DEFAULT_BEAM, Models, SAMPLE_RATE, Transcription, Word};

const SAMPLES_PER_READ: usize = SAMPLE_RATE as usize; // 1.0 s chunks
const AUTO_DETECT_SECONDS: usize = 45;
const CLEAN_FILTER: &str = "highpass=f=80,lowpass=f=8000,loudnorm";
const MEDIA_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "avi", "mov", "webm", "m4v", "wmv", "flv", "ts", "m2ts", "mp3", "wav", "flac",
    "m4a", "aac", "ogg", "opus", "wma",
];

struct Args {
    inputs: Vec<PathBuf>,
    output: Option<PathBuf>,
    track: Option<String>,
    clean: bool,
    overwrite: bool,
    lang: Option<String>,
    glossary: Option<PathBuf>,
    no_context: bool,
    model_dir: PathBuf,
    threads: usize,
    beam: usize,
    ffmpeg: Option<PathBuf>,
    pause_at_end: bool,
}

fn print_usage() {
    eprintln!(
        "\
tinyasr-srt - Generate synchronized .srt subtitles locally using ffmpeg + tinyasr

USAGE:
  tinyasr-srt [input_file_or_folder ...] [OPTIONS]

EASIEST WAYS TO USE:
  - Double-click tinyasr-srt.exe (opens a file picker)
  - Drag and drop one or more videos onto tinyasr-srt.exe (or its Desktop shortcut)
  - Run from any terminal:  tinyasr-srt movie.mkv
  - Process a whole folder: tinyasr-srt C:\\Movies\\Show\\

OPTIONS:
  -o, --output <path>       Output .srt path (single input only; default: next to input)
  --track <index|lang>      Select audio track by index (e.g. 1) or language (e.g. eng)
  --clean                   Apply speech-band filter: highpass=80, lowpass=8000, loudnorm
  --overwrite               Re-generate .srt even if it already exists
  --pause                   Wait for Enter before closing (useful for Explorer menu)
  --lang <code|auto>        Language code (default: auto via TinyLID, fallback en)
  --glossary <path>         Text file of hotwords/names (one per line) for biasing
  --no-context              Disable automatic hotword biasing from filename/title
  --model-dir <dir>         Cache directory for TinyASR models
  --threads <n>             Worker threads for inference (default: min(4, cpu count))
  --beam <n>                Beam width for full-context pass (default: {DEFAULT_BEAM}, 1=greedy)
  --ffmpeg <path>           Custom path to ffmpeg executable
  -h, --help                Show this help message"
    );
}

#[cfg(windows)]
fn pick_files_dialog() -> Result<Vec<PathBuf>, String> {
    let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$dlg = New-Object System.Windows.Forms.OpenFileDialog
$dlg.Title = 'tinyasr-srt - Select video or audio files'
$dlg.Multiselect = $true
$dlg.Filter = 'Video & Audio|*.mkv;*.mp4;*.avi;*.mov;*.webm;*.m4v;*.wmv;*.flv;*.ts;*.m2ts;*.mp3;*.wav;*.flac;*.m4a;*.aac;*.ogg;*.opus;*.wma|All Files|*.*'
if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
    $dlg.FileNames | ForEach-Object { [Console]::Out.WriteLine($_) }
}
"#;
    let out = Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", script])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to open file picker: {e}"))?;
    if !out.status.success() {
        return Err("file picker failed".to_string());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect())
}

#[cfg(not(windows))]
fn pick_files_dialog() -> Result<Vec<PathBuf>, String> {
    Ok(Vec::new())
}

fn is_media_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| MEDIA_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn expand_inputs(raw_inputs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for p in raw_inputs {
        if p.is_dir() {
            if let Ok(entries) = fs::read_dir(p) {
                let mut dir_files: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|c| c.is_file() && is_media_file(c))
                    .collect();
                dir_files.sort();
                files.extend(dir_files);
            }
        } else {
            files.push(p.clone());
        }
    }
    files
}

fn parse_args() -> Result<Args, String> {
    let raw: Vec<String> = env::args().skip(1).collect();
    if raw.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        std::process::exit(0);
    }

    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut output: Option<PathBuf> = None;
    let mut track: Option<String> = None;
    let mut clean = false;
    let mut overwrite = false;
    let mut lang: Option<String> = None;
    let mut glossary: Option<PathBuf> = None;
    let mut no_context = false;
    let mut model_dir = models::default_model_dir();
    let default_threads = std::thread::available_parallelism()
        .map(|n| n.get().min(4))
        .unwrap_or(1);
    let mut threads = default_threads;
    let mut beam = DEFAULT_BEAM;
    let mut ffmpeg: Option<PathBuf> = None;
    let mut pause_at_end = false;

    let mut i = 0;
    while i < raw.len() {
        match raw[i].as_str() {
            "-o" | "--output" => {
                i += 1;
                output = Some(PathBuf::from(raw.get(i).ok_or("missing value for --output")?));
            }
            "--track" => {
                i += 1;
                track = Some(raw.get(i).ok_or("missing value for --track")?.clone());
            }
            "--clean" => clean = true,
            "--overwrite" => overwrite = true,
            "--pause" => pause_at_end = true,
            "--lang" => {
                i += 1;
                lang = Some(raw.get(i).ok_or("missing value for --lang")?.clone());
            }
            "--glossary" => {
                i += 1;
                glossary = Some(PathBuf::from(raw.get(i).ok_or("missing value for --glossary")?));
            }
            "--no-context" => no_context = true,
            "--model-dir" => {
                i += 1;
                model_dir = PathBuf::from(raw.get(i).ok_or("missing value for --model-dir")?);
            }
            "--threads" => {
                i += 1;
                let s = raw.get(i).ok_or("missing value for --threads")?;
                threads = s.parse::<usize>().map_err(|_| format!("invalid --threads value: {s}"))?.max(1);
            }
            "--beam" => {
                i += 1;
                let s = raw.get(i).ok_or("missing value for --beam")?;
                beam = s.parse::<usize>().map_err(|_| format!("invalid --beam value: {s}"))?.max(1);
            }
            "--ffmpeg" => {
                i += 1;
                ffmpeg = Some(PathBuf::from(raw.get(i).ok_or("missing value for --ffmpeg")?));
            }
            flag if flag.starts_with('-') => {
                return Err(format!("unknown option: {flag}"));
            }
            pos => {
                inputs.push(PathBuf::from(pos));
            }
        }
        i += 1;
    }

    if inputs.is_empty() {
        let picked = pick_files_dialog()?;
        if picked.is_empty() {
            print_usage();
            std::process::exit(0);
        }
        inputs = picked;
        pause_at_end = true;
    }

    let expanded = expand_inputs(&inputs);
    if expanded.is_empty() {
        return Err("no supported video/audio files found".to_string());
    }
    if output.is_some() && expanded.len() > 1 {
        return Err("--output can only be used with a single input file".to_string());
    }

    Ok(Args {
        inputs: expanded,
        output,
        track,
        clean,
        overwrite,
        lang,
        glossary,
        no_context,
        model_dir,
        threads,
        beam,
        ffmpeg,
        pause_at_end,
    })
}

fn resolve_ffmpeg(explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
        return Err(format!("ffmpeg not found at {}", p.display()));
    }

    // Check PATH first.
    if Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
    {
        return Ok(PathBuf::from("ffmpeg"));
    }

    // Common Windows fallback if ffmpeg isn't added to PATH yet.
    if cfg!(windows) {
        let fallbacks = [
            r"C:\Program Files\Softdeluxe\Free Download Manager\ffmpeg.exe",
            r"C:\ffmpeg\bin\ffmpeg.exe",
        ];
        for fb in fallbacks {
            let p = PathBuf::from(fb);
            if p.is_file() {
                return Ok(p);
            }
        }
    }

    Err("ffmpeg not found on PATH. Install ffmpeg or pass --ffmpeg <path>.".to_string())
}

fn spawn_ffmpeg(ffmpeg_bin: &Path, input: &Path, track: Option<&str>, clean: bool) -> Result<std::process::Child, String> {
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(input);

    if let Some(track) = track {
        if track.chars().all(|c| c.is_ascii_digit()) {
            cmd.args(["-map", &format!("0:a:{track}")]);
        } else {
            cmd.args(["-map", &format!("0:a:m:language:{track}")]);
        }
    }

    // Zero video decoding; mono 16 kHz raw signed 16-bit LE PCM to stdout.
    cmd.arg("-vn");
    if clean {
        cmd.args(["-af", CLEAN_FILTER]);
    }
    cmd.args(["-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1"]);

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

    cmd.spawn()
        .map_err(|e| format!("failed to spawn ffmpeg ({}): {e}", ffmpeg_bin.display()))
}

fn read_pcm_chunk(reader: &mut impl Read, byte_buf: &mut [u8], out: &mut Vec<f32>) -> Result<bool, String> {
    out.clear();
    let mut filled = 0;
    while filled < byte_buf.len() {
        match reader.read(&mut byte_buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("error reading PCM stream from ffmpeg: {e}")),
        }
    }
    // Round down to whole i16 samples.
    let usable = filled - (filled % 2);
    if usable == 0 {
        return Ok(false);
    }
    out.reserve(usable / 2);
    for pair in byte_buf[..usable].chunks_exact(2) {
        let sample = i16::from_le_bytes([pair[0], pair[1]]);
        out.push(sample as f32 / 32768.0);
    }
    Ok(true)
}

fn detect_language(
    initial_audio: &[f32],
    vad_path: &Path,
    model_dir: &Path,
    threads: usize,
) -> String {
    let Ok(lid_path) = models::ensure_model_file(model_dir, "tinylid.bin") else {
        eprintln!("[lang] TinyLID unavailable; defaulting to 'en'.");
        return "en".to_string();
    };
    let Ok(vad_bytes) = fs::read(vad_path) else {
        eprintln!("[lang] Could not read VAD model for TinyLID; defaulting to 'en'.");
        return "en".to_string();
    };
    let mut lid = match tinyasr::lid::Model::from_file(&lid_path) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("[lang] Failed to load TinyLID ({e}); defaulting to 'en'.");
            return "en".to_string();
        }
    };
    if let Err(e) = lid.set_vad(&vad_bytes) {
        eprintln!("[lang] Failed to attach VAD to TinyLID ({e}); defaulting to 'en'.");
    }
    lid.set_threads(threads);

    let candidates = models::all_supported_langs();
    match lid.detect(initial_audio, &candidates) {
        Some((lang, prob)) => {
            eprintln!("[lang] Auto-detected '{lang}' (p={prob:.2}) via TinyLID.");
            lang
        }
        None => {
            eprintln!("[lang] No speech detected in opening clip; defaulting to 'en'.");
            "en".to_string()
        }
    }
}

fn default_output_path(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|s| s.to_owned())
        .unwrap_or_else(|| std::ffi::OsString::from("output"));
    let parent = input.parent().unwrap_or_else(|| Path::new("."));
    let mut name = stem;
    name.push(".srt");
    parent.join(name)
}

fn title_from_filename(input: &Path) -> String {
    let raw = input.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '_' | '.' | '-' | '[' | ']' | '(' | ')' | '{' | '}' => ' ',
            other => other,
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn load_glossary(path: &Path) -> Result<Vec<String>, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("failed to read glossary {}: {e}", path.display()))?;
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(ToOwned::to_owned)
        .collect())
}

fn apply_context_biasing(tx: &mut Transcription<'_>, input: &Path, args: &Args) -> Result<(), String> {
    if args.no_context && args.glossary.is_none() {
        return Ok(());
    }

    let title = if args.no_context {
        String::new()
    } else {
        title_from_filename(input)
    };

    if let Some(ref glossary_path) = args.glossary {
        let mut phrases = load_glossary(glossary_path)?;
        if !title.is_empty() {
            for tok in title.split_whitespace() {
                if tok.chars().count() >= 2
                    && tok.chars().next().is_some_and(|c| c.is_uppercase())
                    && !phrases.iter().any(|p| p.eq_ignore_ascii_case(tok))
                {
                    phrases.push(tok.to_string());
                }
            }
        }
        if !phrases.is_empty() {
            let refs: Vec<&str> = phrases.iter().map(String::as_str).collect();
            tx.set_context_phrases(&refs, 0.0);
            eprintln!("[context] Biased {} hotword phrase(s) from glossary + title.", refs.len());
        }
    } else if !title.is_empty() {
        tx.set_context(&[(title.as_str(), 2.0)], 0.0);
        eprintln!("[context] Biased from filename: \"{title}\"");
    }
    Ok(())
}

fn process_file(
    input: &Path,
    output_path: &Path,
    ffmpeg_bin: &Path,
    vad_path: &Path,
    args: &Args,
    cached_model: &mut Option<(String, Models)>,
) -> Result<(), String> {
    if !input.is_file() {
        return Err(format!("input file not found: {}", input.display()));
    }

    eprintln!("[input] {}", input.display());
    eprintln!(
        "[ffmpeg] Extracting audio via pipe ({})...",
        if args.clean { "speech-band clean filter ON" } else { "raw 16kHz mono" }
    );
    let mut child = spawn_ffmpeg(ffmpeg_bin, input, args.track.as_deref(), args.clean)?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or("failed to capture ffmpeg stdout pipe")?;

    let mut byte_buf = vec![0u8; SAMPLES_PER_READ * 2];
    let mut chunk = Vec::with_capacity(SAMPLES_PER_READ);

    let want_auto = match args.lang.as_deref() {
        None => true,
        Some(l) if l.eq_ignore_ascii_case("auto") => true,
        Some(_) => false,
    };

    let mut prebuffer: Vec<f32> = Vec::new();
    let mut eof = false;

    let start_time = Instant::now();
    let mut total_samples: u64 = 0;

    let lang = if want_auto {
        let target_samples = AUTO_DETECT_SECONDS * SAMPLE_RATE as usize;
        while prebuffer.len() < target_samples {
            if !read_pcm_chunk(&mut stdout, &mut byte_buf, &mut chunk)? {
                eof = true;
                break;
            }
            total_samples += chunk.len() as u64;
            prebuffer.extend_from_slice(&chunk);
        }
        detect_language(&prebuffer, vad_path, &args.model_dir, args.threads)
    } else {
        let specified = args.lang.clone().unwrap();
        eprintln!("[lang] Using specified language '{specified}'.");
        specified
    };

    let pack_name = models::pack_for_lang(&lang).ok_or_else(|| {
        format!(
            "language '{lang}' is not in any known TinyASR model pack. Supported: {}",
            models::all_supported_langs().join(", ")
        )
    })?;

    if cached_model.as_ref().is_none_or(|(p, _)| p != pack_name) {
        let asr_file_name = format!("{pack_name}.tzf");
        let asr_path = models::ensure_model_file(&args.model_dir, &asr_file_name)?;
        eprintln!(
            "[model] Loading {} + silero_vad.onnx (threads={}, beam={})...",
            asr_file_name, args.threads, args.beam
        );
        let mut loaded = Models::load_file(&asr_path, vad_path)
            .map_err(|e| format!("failed to load TinyASR models: {e}"))?;
        loaded.set_threads(args.threads);
        *cached_model = Some((pack_name.to_string(), loaded));
    }

    let loaded = &cached_model.as_ref().unwrap().1;
    let mut tx = Transcription::new(loaded, &lang, args.beam)
        .map_err(|e| format!("failed to start transcription: {e}"))?;
    apply_context_biasing(&mut tx, input, args)?;

    let mut all_words: Vec<Word> = Vec::new();
    let mut last_report = Instant::now();

    if !prebuffer.is_empty() {
        tx.push(&prebuffer);
        prebuffer.clear();
        for piece in tx.by_ref() {
            all_words.extend(piece);
        }
    }

    if !eof {
        while read_pcm_chunk(&mut stdout, &mut byte_buf, &mut chunk)? {
            total_samples += chunk.len() as u64;
            tx.push(&chunk);
            for piece in tx.by_ref() {
                all_words.extend(piece);
            }

            if last_report.elapsed().as_secs_f32() >= 1.0 {
                let audio_s = total_samples as f64 / SAMPLE_RATE as f64;
                let elapsed_s = start_time.elapsed().as_secs_f64();
                let rtf = if audio_s > 0.0 { elapsed_s / audio_s } else { 0.0 };
                let speed = if elapsed_s > 0.0 { audio_s / elapsed_s } else { 0.0 };
                eprint!(
                    "\r[progress] audio: {audio_s:6.1}s | elapsed: {elapsed_s:5.1}s | {speed:5.1}x RT (RTF {rtf:.3}) | words: {}",
                    all_words.len()
                );
                std::io::stderr().flush().ok();
                last_report = Instant::now();
            }
        }
    }

    tx.finish();
    for piece in tx {
        all_words.extend(piece);
    }

    let status = child
        .wait()
        .map_err(|e| format!("failed waiting for ffmpeg: {e}"))?;
    if !status.success() {
        return Err(format!("ffmpeg exited with status {status}"));
    }

    let cues = srt::build_cues(&all_words);
    let srt_text = srt::render_srt(&cues);
    fs::write(output_path, srt_text)
        .map_err(|e| format!("failed to write {}: {e}", output_path.display()))?;

    let audio_s = total_samples as f64 / SAMPLE_RATE as f64;
    let elapsed_s = start_time.elapsed().as_secs_f64();
    let rtf = if audio_s > 0.0 { elapsed_s / audio_s } else { 0.0 };
    let speed = if elapsed_s > 0.0 { audio_s / elapsed_s } else { 0.0 };

    eprintln!(
        "\r[done] audio: {audio_s:.1}s | elapsed: {elapsed_s:.2}s | {speed:.1}x RT (RTF {rtf:.3}) | cues: {} | words: {}",
        cues.len(),
        all_words.len()
    );
    eprintln!("[output] {}", output_path.display());
    Ok(())
}

fn pause_before_exit() {
    eprint!("\nPress Enter to close...");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let ffmpeg_bin = resolve_ffmpeg(args.ffmpeg.as_deref())?;
    let vad_path = models::ensure_model_file(&args.model_dir, "silero_vad.onnx")?;

    let mut cached_model: Option<(String, Models)> = None;
    let is_batch = args.inputs.len() > 1;
    let mut failures = 0usize;

    for (idx, input) in args.inputs.iter().enumerate() {
        let output_path = args
            .output
            .clone()
            .unwrap_or_else(|| default_output_path(input));

        if is_batch && !args.overwrite && output_path.is_file() {
            eprintln!(
                "[{}/{}] Skipping {} (.srt already exists; pass --overwrite to redo)",
                idx + 1,
                args.inputs.len(),
                input.display()
            );
            continue;
        }

        if is_batch {
            eprintln!("\n=== [{}/{}] ===", idx + 1, args.inputs.len());
        }

        if let Err(e) = process_file(input, &output_path, &ffmpeg_bin, &vad_path, &args, &mut cached_model) {
            eprintln!("error: {e}");
            failures += 1;
            if !is_batch {
                if args.pause_at_end {
                    pause_before_exit();
                }
                return Err(e);
            }
        }
    }

    if args.pause_at_end {
        pause_before_exit();
    }

    if failures > 0 {
        return Err(format!("{failures} file(s) failed"));
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
