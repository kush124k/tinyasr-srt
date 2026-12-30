use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use flate2::read::GzDecoder;

const REPO_MODELS_URL: &str = "https://raw.githubusercontent.com/dkaraush/tinyasr/main/models";

/// Map of every known TinyASR model pack (base name without `.tzf.gz`) and the base language codes it covers.
/// Ordered so `en` resolves to `en-es-it-pt` first.
pub const MODEL_PACKS: &[(&str, &[&str])] = &[
    ("en-es-it-pt", &["en", "es", "it", "pt"]),
    ("en-ru-uk", &["en", "ru", "uk"]),
    ("en-fa", &["en", "fa"]),
    ("en-km", &["en", "km"]),
    ("fr-de", &["fr", "de"]),
    ("hi-mr-ur", &["hi", "mr", "ur"]),
    ("ar", &["ar"]),
    ("zh", &["zh"]),
    ("yue", &["yue"]),
    ("ja", &["ja"]),
    ("ko", &["ko"]),
    ("vi", &["vi"]),
    ("id-ms", &["id", "ms"]),
    ("th-lo", &["th", "lo"]),
    ("tr-az", &["tr", "az"]),
    ("fa", &["fa"]),
    ("he", &["he"]),
    ("el", &["el"]),
    ("bn", &["bn"]),
    ("gu-bn-pa-si-or-as", &["gu", "bn", "pa", "si", "or", "as"]),
    ("ta-te-kn-ml", &["ta", "te", "kn", "ml"]),
    ("nl-sv-no-da-is-af", &["nl", "sv", "no", "da", "is", "af"]),
    ("pl-cs-sk", &["pl", "cs", "sk"]),
    ("bg-sr-hr-bs-sl-mk", &["bg", "sr", "hr", "bs", "sl", "mk"]),
    ("ro-sq", &["ro", "sq"]),
    ("hu-fi-et", &["hu", "fi", "et"]),
    ("lt-lv", &["lt", "lv"]),
    ("be", &["be"]),
    ("ka-hy", &["ka", "hy"]),
    ("kk-ky", &["kk", "ky"]),
    ("tt-ba", &["tt", "ba"]),
    ("uz", &["uz"]),
    ("tg", &["tg"]),
    ("tk", &["tk"]),
    ("mn", &["mn"]),
    ("my", &["my"]),
    ("am", &["am"]),
    ("ku", &["ku"]),
];

/// Returns all unique base language codes supported by the shipped TinyASR packs.
pub fn all_supported_langs() -> Vec<&'static str> {
    let mut langs = Vec::new();
    for &(_, codes) in MODEL_PACKS {
        for &c in codes {
            if !langs.contains(&c) {
                langs.push(c);
            }
        }
    }
    langs
}

/// Normalize a language code to its base ISO subtag (lowercase, before `-` or `_`).
pub fn base_lang(lang: &str) -> String {
    lang.trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Find the best `.tzf` model pack base name for the requested language code.
pub fn pack_for_lang(lang: &str) -> Option<&'static str> {
    let base = base_lang(lang);
    for &(pack, codes) in MODEL_PACKS {
        if codes.iter().any(|c| *c == base) {
            return Some(pack);
        }
    }
    None
}

/// Resolve the default model cache directory.
pub fn default_model_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local_app_data)
                .join("tinyasr-srt")
                .join("models");
        }
    } else if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(xdg).join("tinyasr-srt").join("models");
    } else if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".cache")
            .join("tinyasr-srt")
            .join("models");
    }
    PathBuf::from("models")
}

/// Candidate local directories where pre-cloned `tinyasr/models/*.gz` files may already live.
fn local_seed_dirs(cache_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![cache_dir.to_path_buf(), PathBuf::from("tinyasr").join("models")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            dirs.push(exe_dir.join("models"));
            if let Some(p1) = exe_dir.parent() {
                dirs.push(p1.join("tinyasr").join("models"));
                if let Some(p2) = p1.parent() {
                    dirs.push(p2.join("tinyasr").join("models"));
                }
            }
        }
    }
    dirs
}

/// Ensure an uncompressed model file exists in `cache_dir`.
/// Resolution order:
/// 1. Already uncompressed in `cache_dir` (e.g. `en-es-it-pt.tzf`)
/// 2. `.gz` exists in `cache_dir` or nearby `tinyasr/models/` -> decompress once into `cache_dir`
/// 3. Download `.gz` from GitHub using `curl` -> decompress once into `cache_dir`
pub fn ensure_model_file(cache_dir: &Path, uncompressed_name: &str) -> Result<PathBuf, String> {
    let target = cache_dir.join(uncompressed_name);
    if target.is_file() && target.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(target);
    }

    fs::create_dir_all(cache_dir)
        .map_err(|e| format!("failed to create model dir {}: {e}", cache_dir.display()))?;

    let gz_name = format!("{uncompressed_name}.gz");

    // Check if an already-present `.gz` can be decompressed locally.
    for dir in local_seed_dirs(cache_dir) {
        let candidate_gz = dir.join(&gz_name);
        if candidate_gz.is_file() {
            eprintln!(
                "[model] Extracting {} -> {} (one-time cache)...",
                candidate_gz.display(),
                target.display()
            );
            decompress_gz(&candidate_gz, &target)?;
            return Ok(target);
        }
    }

    // Download the `.gz` into cache_dir using curl.
    let cached_gz = cache_dir.join(&gz_name);
    let url = format!("{REPO_MODELS_URL}/{gz_name}");
    eprintln!("[model] Downloading {url} ...");
    download_file(&url, &cached_gz)?;

    eprintln!(
        "[model] Extracting {} -> {} (one-time cache)...",
        cached_gz.display(),
        target.display()
    );
    decompress_gz(&cached_gz, &target)?;
    // Keep cache compact by removing the .gz copy after successful extraction.
    let _ = fs::remove_file(&cached_gz);
    Ok(target)
}

fn decompress_gz(src: &Path, dst: &Path) -> Result<(), String> {
    let input =
        File::open(src).map_err(|e| format!("failed to open {}: {e}", src.display()))?;
    let mut decoder = GzDecoder::new(input);
    let tmp = dst.with_extension(format!(
        "{}.tmp",
        dst.extension().and_then(|s| s.to_str()).unwrap_or("bin")
    ));
    let mut out =
        File::create(&tmp).map_err(|e| format!("failed to create {}: {e}", tmp.display()))?;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = decoder
            .read(&mut buf)
            .map_err(|e| format!("gzip decode failed for {}: {e}", src.display()))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])
            .map_err(|e| format!("failed to write {}: {e}", tmp.display()))?;
    }
    out.flush()
        .map_err(|e| format!("failed to flush {}: {e}", tmp.display()))?;
    drop(out);
    fs::rename(&tmp, dst)
        .map_err(|e| format!("failed to move {} -> {}: {e}", tmp.display(), dst.display()))?;
    Ok(())
}

fn download_file(url: &str, dst: &Path) -> Result<(), String> {
    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    let tmp = dst.with_extension("download.tmp");
    let status = Command::new(curl)
        .args(["-fL", "--retry", "3", "-o"])
        .arg(&tmp)
        .arg(url)
        .status()
        .map_err(|e| {
            format!(
                "failed to run `{curl}` to download model ({e}). Pass --model-dir pointing to cached models."
            )
        })?;
    if !status.success() {
        let _ = fs::remove_file(&tmp);
        return Err(format!("download failed for {url} (exit code {status})"));
    }
    fs::rename(&tmp, dst)
        .map_err(|e| format!("failed to save downloaded file {}: {e}", dst.display()))?;
    io::stderr().flush().ok();
    Ok(())
}
