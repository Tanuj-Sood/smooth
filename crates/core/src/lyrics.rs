//! Synced lyrics, parsed once when a song changes and then only looked up.
//!
//! The network answer is capped before it reaches this module's caller, and
//! this parser caps it again: a hostile or broken answer must not turn into a
//! large resident data structure in a shell whose whole point is staying tiny.

use serde_json::Value;

const MAX_LINES: usize = 1_000;
const MAX_LINE_CHARS: usize = 240;

/// How far through a track, 0–1, for the progress ring in the pill.
pub fn progress(position: f64, duration: f64, elapsed: f64, playing: bool) -> f32 {
    if duration <= 0.0 {
        return 0.0;
    }
    let at = if playing { position + elapsed.max(0.0) } else { position };
    (at / duration).clamp(0.0, 1.0) as f32
}

/// Whether a program using the microphone is Discord, from its path or id.
pub fn is_discord(program: &str) -> bool {
    program.to_lowercase().contains("discord")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lyrics {
    /// `(seconds from the start, words)`, oldest first.
    pub lines: Vec<(f64, String)>,
    /// Used only when no timed line exists.
    pub plain: String,
}

impl Lyrics {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.plain.trim().is_empty()
    }

    /// The line being sung at `position`, or the next line during a short
    /// intro so the pill is not blank while the first words approach.
    pub fn at(&self, position: f64) -> Option<&str> {
        if self.lines.is_empty() {
            return (!self.plain.trim().is_empty()).then_some(self.plain.trim());
        }
        let position = position.max(0.0);
        match self.lines.binary_search_by(|(at, _)| at.total_cmp(&position)) {
            Ok(i) => Some(&self.lines[i].1),
            Err(0) => (self.lines[0].0 - position <= 8.0).then_some(&self.lines[0].1),
            Err(i) => Some(&self.lines[i - 1].1),
        }
    }
}

/// LRCLIB's exact-match endpoint. Title and artist leave the PC only when the
/// user has switched lyrics on; duration helps choose the right recording.
pub fn query_url(title: &str, artist: &str, duration: f64) -> Option<String> {
    let title = title.trim();
    let artist = artist.trim();
    if title.is_empty() || artist.is_empty() || !duration.is_finite() || duration < 20.0 {
        return None;
    }
    Some(format!("https://lrclib.net/api/get?track_name={}&artist_name={}&duration={}", crate::search::encode(title), crate::search::encode(artist), duration.round() as i64))
}

/// An LRCLIB answer. Instrumental tracks and empty answers are `None`.
pub fn from_lrclib(json: &str) -> Option<Lyrics> {
    let v: Value = serde_json::from_str(json).ok()?;
    if v.get("instrumental").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let lines = v.get("syncedLyrics").and_then(Value::as_str).map(parse_lrc).unwrap_or_default();
    let plain = v.get("plainLyrics").and_then(Value::as_str).map(|s| s.lines().map(str::trim).find(|s| !s.is_empty()).unwrap_or("").chars().take(MAX_LINE_CHARS).collect()).unwrap_or_default();
    let lyrics = Lyrics { lines, plain };
    (!lyrics.is_empty()).then_some(lyrics)
}

/// LRC timestamps: `[01:23.45] words`, including several stamps on one line.
/// Metadata tags such as `[ar:Someone]` are ignored.
pub fn parse_lrc(text: &str) -> Vec<(f64, String)> {
    let mut out = Vec::new();
    for raw in text.lines().take(MAX_LINES * 2) {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else { break };
            let Some(at) = stamp(&rest[1..end]) else { break };
            stamps.push(at);
            rest = rest[end + 1..].trim_start();
        }
        if stamps.is_empty() {
            continue;
        }
        let words: String = rest.trim().chars().take(MAX_LINE_CHARS).collect();
        if words.is_empty() {
            continue;
        }
        for at in stamps {
            out.push((at, words.clone()));
            if out.len() >= MAX_LINES {
                out.sort_by(|a, b| a.0.total_cmp(&b.0));
                return out;
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.dedup_by(|a, b| (a.0 - b.0).abs() < 0.001 && a.1 == b.1);
    out
}

fn stamp(s: &str) -> Option<f64> {
    let (minutes, rest) = s.split_once(':')?;
    let minutes: f64 = minutes.trim().parse().ok()?;
    let seconds: f64 = rest.trim().replace(',', ".").parse().ok()?;
    (minutes >= 0.0 && (0.0..60.0).contains(&seconds)).then_some(minutes * 60.0 + seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_and_discord_detection() {
        assert_eq!(progress(30.0, 120.0, 0.0, true), 0.25);
        assert_eq!(progress(30.0, 120.0, 30.0, true), 0.5);
        assert_eq!(progress(30.0, 120.0, 30.0, false), 0.25, "paused does not advance");
        assert_eq!(progress(999.0, 120.0, 0.0, true), 1.0);
        assert_eq!(progress(30.0, 0.0, 0.0, true), 0.0, "streams have no ring");
        assert!(is_discord(r"C:\Users\x\AppData\Local\Discord\app-1.0\Discord.exe"));
        assert!(!is_discord(r"C:\Program Files\Zoom\Zoom.exe"));
    }
    #[test]
    fn reads_synced_lyrics_and_finds_the_line() {
        let l = from_lrclib(r#"{"syncedLyrics":"[ar:Someone]\n[00:05.50]First line\n[00:10.00][00:20.00]Again\n[00:15.25]Middle","plainLyrics":"First line"}"#).unwrap();
        assert_eq!(l.at(0.0), Some("First line"));
        assert_eq!(l.at(6.0), Some("First line"));
        assert_eq!(l.at(16.0), Some("Middle"));
        assert_eq!(l.at(21.0), Some("Again"));
    }

    #[test]
    fn plain_and_instrumental_answers_are_handled() {
        assert_eq!(from_lrclib(r#"{"plainLyrics":"\nHello there\nnext"}"#).unwrap().at(3.0), Some("Hello there"));
        assert!(from_lrclib(r#"{"instrumental":true,"plainLyrics":"x"}"#).is_none());
        assert!(from_lrclib("{}").is_none());
        assert!(from_lrclib("not json").is_none());
    }

    #[test]
    fn query_is_exact_and_encoded() {
        assert_eq!(query_url("A Song & Dance", "The Band", 201.6).as_deref(), Some("https://lrclib.net/api/get?track_name=A%20Song%20%26%20Dance&artist_name=The%20Band&duration=202"));
        assert!(query_url("Song", "", 200.0).is_none());
        assert!(query_url("Song", "Band", 5.0).is_none());
    }

    #[test]
    fn garbage_is_bounded() {
        let text = (0..5_000).map(|i| format!("[00:{:02}.00]{}", i % 60, "x".repeat(500))).collect::<Vec<_>>().join("\n");
        let lines = parse_lrc(&text);
        assert!(lines.len() <= MAX_LINES);
        assert!(lines.iter().all(|(_, s)| s.chars().count() <= MAX_LINE_CHARS));
    }
}
