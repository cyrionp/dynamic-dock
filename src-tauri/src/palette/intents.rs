//! Typed commands for the dock's widgets, in English or Turkish:
//!
//! - `timer 10m`, `timer 1h30m tea`, `zamanlayıcı 25 dk` → a countdown
//! - `note buy milk`, `not süt al` → a new note
//! - `todo pay the bill`, `yapılacak fatura öde` → a to-do item
//! - `vol 30`, `ses 30`, `mute`, `sessiz` → the volume
//! - `play`, `pause`, `next`, `prev` (`oynat`, `duraklat`, `sonraki`,
//!   `önceki`) → the music
//!
//! Timers, notes and to-dos live in the dock pages' storage, so the
//! launcher page adds them itself; volume and music run in Rust.

#[derive(Clone, Debug, PartialEq)]
pub struct Intent {
    /// timer, note, todo, volume, mute, media.
    pub what: &'static str,
    /// Timer: milliseconds. Volume: 0–100. Media: the action.
    pub value: String,
    /// Timer name, note or to-do text.
    pub text: String,
}

const TIMER: [&str; 6] = ["timer", "countdown", "zamanlayıcı", "zamanlayici", "sayaç", "sayac"];
const NOTE: [&str; 2] = ["note", "not"];
const TODO: [&str; 5] = ["todo", "to-do", "yapılacak", "yapilacak", "görev"];
const VOLUME: [&str; 3] = ["vol", "volume", "ses"];

pub fn parse(text: &str) -> Option<Intent> {
    let text = text.trim();
    let (head, rest) = match text.split_once(char::is_whitespace) {
        Some((h, r)) => (h.to_lowercase(), r.trim()),
        None => (text.to_lowercase(), ""),
    };
    let head = head.as_str();
    let intent = |what, value: String, text: &str| Some(Intent { what, value, text: text.to_string() });
    if TIMER.contains(&head) {
        let (ms, name) = duration(rest)?;
        return intent("timer", ms.to_string(), name);
    }
    if NOTE.contains(&head) && !rest.is_empty() {
        return intent("note", String::new(), rest);
    }
    if TODO.contains(&head) && !rest.is_empty() {
        return intent("todo", String::new(), rest);
    }
    if VOLUME.contains(&head) {
        let n: f64 = rest.trim_end_matches('%').replace(',', ".").parse().ok()?;
        return intent("volume", (n.clamp(0.0, 100.0).round() as u32).to_string(), "");
    }
    if rest.is_empty() {
        let media = match head {
            "mute" | "unmute" | "sessiz" | "sustur" => return intent("mute", String::new(), ""),
            "play" | "pause" | "oynat" | "duraklat" | "çal" => "toggle",
            "next" | "skip" | "sonraki" => "next",
            "prev" | "previous" | "önceki" | "onceki" => "previous",
            _ => return None,
        };
        return intent("media", media.into(), "");
    }
    None
}

/// "10m", "1h30m", "25 dk", "90s", "1,5 saat", a bare "10" (minutes), then
/// an optional name. Returns milliseconds and the name.
pub fn duration(s: &str) -> Option<(u64, &str)> {
    let mut total = 0.0f64;
    let mut rest = s.trim_start();
    let mut found = false;
    loop {
        let digits = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(rest.len());
        if digits == 0 {
            break;
        }
        let Ok(n) = rest[..digits].replace(',', ".").parse::<f64>() else { break };
        let after = rest[digits..].trim_start();
        let unit_len = after.find(|c: char| !c.is_alphabetic()).unwrap_or(after.len());
        let unit = after[..unit_len].to_lowercase();
        let secs = match unit.as_str() {
            "h" | "hr" | "hrs" | "hour" | "hours" | "sa" | "saat" => 3600.0,
            "m" | "min" | "mins" | "minute" | "minutes" | "dk" | "dakika" | "" => 60.0,
            "s" | "sec" | "secs" | "second" | "seconds" | "sn" | "saniye" => 1.0,
            _ => break,
        };
        total += n * secs;
        found = true;
        rest = after[unit_len..].trim_start();
        if unit.is_empty() {
            break;
        }
    }
    let ms = (total * 1000.0).round() as u64;
    (found && ms > 0 && ms <= 24 * 3600 * 1000).then_some((ms, rest.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(duration("10m"), Some((600_000, "")));
        assert_eq!(duration("1h30m tea"), Some((5_400_000, "tea")));
        assert_eq!(duration("25 dk"), Some((1_500_000, "")));
        assert_eq!(duration("1,5 saat ders"), Some((5_400_000, "ders")));
        assert_eq!(duration("10"), Some((600_000, "")));
        assert_eq!(duration("90s"), Some((90_000, "")));
        assert_eq!(duration("tea"), None);
    }

    #[test]
    fn commands() {
        assert_eq!(parse("timer 5m eggs").map(|i| (i.what, i.value, i.text)), Some(("timer", "300000".into(), "eggs".into())));
        assert_eq!(parse("not süt al").map(|i| i.what), Some("note"));
        assert_eq!(parse("todo pay rent").map(|i| i.text), Some("pay rent".into()));
        assert_eq!(parse("vol 30%").map(|i| i.value), Some("30".into()));
        assert_eq!(parse("ses 150").map(|i| i.value), Some("100".into()));
        assert_eq!(parse("next").map(|i| i.value), Some("next".into()));
        assert_eq!(parse("sessiz").map(|i| i.what), Some("mute"));
        assert_eq!(parse("note"), None);
        assert_eq!(parse("notepad"), None);
        assert_eq!(parse("play store"), None);
        assert_eq!(parse("timer"), None);
    }
}
