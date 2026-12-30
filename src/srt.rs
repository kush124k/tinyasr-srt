use std::fmt::Write as _;

use tinyasr::Word;

pub const MAX_LINE_CHARS: usize = 42;
pub const MAX_CUE_CHARS: usize = 84;
pub const MAX_GAP_SECS: f32 = 0.6;
pub const MAX_CUE_DURATION_SECS: f32 = 5.5;
const MIN_CUE_DURATION_SECS: f32 = 0.05;

#[derive(Debug, Clone)]
pub struct Cue {
    pub start: f32,
    pub end: f32,
    pub text: String,
}

/// Format seconds as SRT timestamp `HH:MM:SS,mmm`.
pub fn format_timestamp(seconds: f32) -> String {
    let total_ms = (seconds.max(0.0) as f64 * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let s = total_s % 60;
    let total_m = total_s / 60;
    let m = total_m % 60;
    let h = total_m / 60;
    format!("{h:02}:{m:02}:{s:02},{ms:03}")
}

/// Convert a sequence of word-level timestamps into well-formed SRT cues.
pub fn build_cues(words: &[Word]) -> Vec<Cue> {
    let mut cues: Vec<Cue> = Vec::new();
    let mut current: Vec<&Word> = Vec::new();

    for w in words {
        let trimmed = w.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !current.is_empty() {
            let prev = *current.last().unwrap();
            let gap = w.start - prev.end;
            let projected_dur = w.end - current[0].start;
            let projected_len = joined_len(&current) + sep_len(w) + trimmed.chars().count();

            let should_split = gap > MAX_GAP_SECS
                || projected_dur > MAX_CUE_DURATION_SECS
                || projected_len > MAX_CUE_CHARS;

            if should_split {
                push_cue(&mut cues, &current);
                current.clear();
            }
        }
        current.push(w);
    }

    if !current.is_empty() {
        push_cue(&mut cues, &current);
    }

    // Ensure non-overlapping timestamps across consecutive cues.
    for i in 1..cues.len() {
        let prev_end = cues[i - 1].end;
        if cues[i].start < prev_end {
            cues[i - 1].end = cues[i].start.max(cues[i - 1].start + MIN_CUE_DURATION_SECS);
            if cues[i].start < cues[i - 1].end {
                cues[i].start = cues[i - 1].end;
            }
        }
        if cues[i].end < cues[i].start + MIN_CUE_DURATION_SECS {
            cues[i].end = cues[i].start + MIN_CUE_DURATION_SECS;
        }
    }

    cues
}

/// Render SRT cues to valid SubRip UTF-8 text.
pub fn render_srt(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (idx, cue) in cues.iter().enumerate() {
        writeln!(out, "{}", idx + 1).ok();
        writeln!(
            out,
            "{} --> {}",
            format_timestamp(cue.start),
            format_timestamp(cue.end)
        )
        .ok();
        writeln!(out, "{}", cue.text).ok();
        writeln!(out).ok();
    }
    out
}

fn push_cue(cues: &mut Vec<Cue>, words: &[&Word]) {
    let start = words[0].start.max(0.0);
    let end = words
        .last()
        .unwrap()
        .end
        .max(start + MIN_CUE_DURATION_SECS);
    let text = wrap_two_lines(words);
    if !text.is_empty() {
        cues.push(Cue { start, end, text });
    }
}

fn sep_len(w: &Word) -> usize {
    if w.join { 0 } else { 1 }
}

fn joined_len(words: &[&Word]) -> usize {
    let mut total = 0usize;
    for (i, w) in words.iter().enumerate() {
        if i > 0 && !w.join {
            total += 1;
        }
        total += w.text.trim().chars().count();
    }
    total
}

fn join_words(words: &[&Word]) -> String {
    let mut s = String::new();
    for (i, w) in words.iter().enumerate() {
        let t = w.text.trim();
        if t.is_empty() {
            continue;
        }
        if i > 0 && !w.join && !s.is_empty() {
            s.push(' ');
        }
        s.push_str(t);
    }
    s
}

/// Format words onto 1 line if <= MAX_LINE_CHARS, otherwise split cleanly into 2 balanced lines.
fn wrap_two_lines(words: &[&Word]) -> String {
    let single = join_words(words);
    let char_count = single.chars().count();
    if char_count <= MAX_LINE_CHARS || words.len() < 2 {
        return single;
    }

    // Choose the word split point that minimizes |len(line1) - len(line2)|
    // while preferring splits where both lines fit within MAX_LINE_CHARS.
    let mut chosen = words.len() / 2;
    let mut best_score = (true, usize::MAX, usize::MAX);
    for k in 1..words.len() {
        if words[k].join {
            continue;
        }
        let l1 = join_words(&words[..k]).chars().count();
        let l2 = join_words(&words[k..]).chars().count();
        let fits = l1 <= MAX_LINE_CHARS && l2 <= MAX_LINE_CHARS;
        let overflow = l1.saturating_sub(MAX_LINE_CHARS) + l2.saturating_sub(MAX_LINE_CHARS);
        let diff = l1.abs_diff(l2);
        let score = (!fits, overflow, diff);
        if score < best_score {
            best_score = score;
            chosen = k;
        }
    }

    let line1 = join_words(&words[..chosen]);
    let line2 = join_words(&words[chosen..]);
    if line2.is_empty() {
        line1
    } else {
        format!("{line1}\n{line2}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, start: f32, end: f32) -> Word {
        Word {
            text: text.to_string(),
            start,
            end,
            join: false,
        }
    }

    #[test]
    fn test_timestamp_format() {
        assert_eq!(format_timestamp(0.0), "00:00:00,000");
        assert_eq!(format_timestamp(3661.234), "01:01:01,234");
        assert_eq!(format_timestamp(5.9999), "00:00:06,000");
    }

    #[test]
    fn test_split_on_pause() {
        let words = vec![w("Hello", 0.0, 0.4), w("world.", 0.5, 0.9), w("Next", 1.7, 2.0)];
        let cues = build_cues(&words);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "Hello world.");
        assert_eq!(cues[1].text, "Next");
    }

    #[test]
    fn test_split_on_duration() {
        let words = vec![
            w("One", 0.0, 1.5),
            w("two", 1.6, 3.0),
            w("three", 3.1, 4.5),
            w("four", 4.6, 6.0),
        ];
        let cues = build_cues(&words);
        assert_eq!(cues.len(), 2);
    }

    #[test]
    fn test_two_line_wrap() {
        let words = vec![
            w("This", 0.0, 0.2),
            w("is", 0.2, 0.4),
            w("a", 0.4, 0.5),
            w("reasonably", 0.5, 0.9),
            w("long", 0.9, 1.1),
            w("subtitle", 1.1, 1.4),
            w("sentence", 1.4, 1.8),
            w("that", 1.8, 2.0),
            w("should", 2.0, 2.3),
            w("wrap.", 2.3, 2.6),
        ];
        let cues = build_cues(&words);
        assert_eq!(cues.len(), 1);
        let lines: Vec<&str> = cues[0].text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].chars().count() <= MAX_LINE_CHARS);
        assert!(lines[1].chars().count() <= MAX_LINE_CHARS);
    }
}
