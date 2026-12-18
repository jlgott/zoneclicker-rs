//! Action log: one JSON line per action, in log/YYYY-MM-DD.jsonl (UTC date).
//! Same format as the Python version, so each can read the other's logs.

use crate::core::{Action, FailKind, Rect};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Year, month, day for a count of days since 1970-01-01.
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 {
        month_part + 3
    } else {
        month_part - 9
    };
    let year = year_of_era + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

/// "YYYY-MM-DD" in UTC.
pub fn date_string(now: SystemTime) -> String {
    let seconds = since_epoch_seconds(now);
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

/// "YYYY-MM-DDTHH:MM:SS.ffffff+00:00" in UTC.
pub fn time_string(now: SystemTime) -> String {
    let seconds = since_epoch_seconds(now);
    let micros = match now.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.subsec_micros(),
        Err(_) => 0,
    };
    let in_day = seconds.rem_euclid(86_400);
    let hour = in_day / 3600;
    let minute = in_day % 3600 / 60;
    let second = in_day % 60;
    format!(
        "{}T{hour:02}:{minute:02}:{second:02}.{micros:06}+00:00",
        date_string(now)
    )
}

fn since_epoch_seconds(now: SystemTime) -> i64 {
    match now.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_secs() as i64,
        Err(_) => 0,
    }
}

fn json_text(text: &str) -> String {
    serde_json::Value::String(text.to_string()).to_string()
}

/// One log line (no newline). `time` is the ISO time text.
pub fn action_line(action: &Action, time: &str) -> String {
    let start = format!("{{\"t\": {}", json_text(time));
    match action {
        Action::Toggle => format!("{start}, \"action\": \"Toggle\"}}"),
        Action::Letter { ch } => format!(
            "{start}, \"action\": \"Letter\", \"ch\": {}}}",
            json_text(&ch.to_string())
        ),
        Action::Arrow { dx, dy } => {
            format!("{start}, \"action\": \"Arrow\", \"dx\": {dx}, \"dy\": {dy}}}")
        }
        Action::Space => format!("{start}, \"action\": \"Space\"}}"),
        Action::Enter => format!("{start}, \"action\": \"Enter\"}}"),
        Action::Escape => format!("{start}, \"action\": \"Escape\"}}"),
        Action::Help => format!("{start}, \"action\": \"Help\"}}"),
        Action::Opened { screen } => format!(
            "{start}, \"action\": \"Opened\", \"screen\": {{\"x\": {}, \"y\": {}, \"w\": {}, \"h\": {}}}}}",
            screen.x, screen.y, screen.w, screen.h
        ),
        Action::Failed { kind, detail } => format!(
            "{start}, \"action\": \"Failed\", \"kind\": \"{}\", \"detail\": {}}}",
            kind.name(),
            json_text(detail)
        ),
    }
}

pub fn append_action(log_dir: &Path, action: &Action) -> Result<(), String> {
    let now = SystemTime::now();
    std::fs::create_dir_all(log_dir)
        .map_err(|error| format!("cannot create {}: {error}", log_dir.display()))?;
    let path = log_dir.join(format!("{}.jsonl", date_string(now)));
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    let line = action_line(action, &time_string(now));
    writeln!(file, "{line}").map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn as_int(value: &serde_json::Value) -> Result<i32, String> {
    match value.as_i64().map(i32::try_from) {
        Some(Ok(number)) => Ok(number),
        _ => Err(format!("log field should be an int: {value}")),
    }
}

fn parse_rect(value: &serde_json::Value) -> Result<Rect, String> {
    if !value.is_object() {
        return Err(format!("log field should be an object: {value}"));
    }
    Ok(Rect {
        x: as_int(&value["x"])?,
        y: as_int(&value["y"])?,
        w: as_int(&value["w"])?,
        h: as_int(&value["h"])?,
    })
}

fn parse_letter(value: &serde_json::Value) -> Result<char, String> {
    let text = value
        .as_str()
        .ok_or_else(|| format!("log field should be a letter: {value}"))?;
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => Ok(ch),
        _ => Err(format!("log field should be one letter: {value}")),
    }
}

fn parse_kind(value: &serde_json::Value) -> Result<FailKind, String> {
    match value.as_str() {
        Some("click") => Ok(FailKind::Click),
        Some("draw") => Ok(FailKind::Draw),
        Some("screen") => Ok(FailKind::Screen),
        Some("overlay") => Ok(FailKind::Overlay),
        Some("crash") => Ok(FailKind::Crash),
        Some("hook") => Ok(FailKind::Hook),
        _ => Err(format!("unknown failure kind in log: {value}")),
    }
}

/// Read one log line back into an action.
pub fn parse_action(line: &str) -> Result<Action, String> {
    let data: serde_json::Value =
        serde_json::from_str(line).map_err(|error| format!("bad log line: {error}"))?;
    if !data.is_object() {
        return Err(format!("log line should be an object: {line}"));
    }
    match data["action"].as_str() {
        Some("Toggle") => Ok(Action::Toggle),
        Some("Letter") => Ok(Action::Letter {
            ch: parse_letter(&data["ch"])?,
        }),
        Some("Arrow") => Ok(Action::Arrow {
            dx: as_int(&data["dx"])?,
            dy: as_int(&data["dy"])?,
        }),
        Some("Space") => Ok(Action::Space),
        Some("Enter") => Ok(Action::Enter),
        Some("Escape") => Ok(Action::Escape),
        Some("Help") => Ok(Action::Help),
        Some("Opened") => Ok(Action::Opened {
            screen: parse_rect(&data["screen"])?,
        }),
        Some("Failed") => Ok(Action::Failed {
            kind: parse_kind(&data["kind"])?,
            detail: match data["detail"].as_str() {
                Some(text) => text.to_string(),
                None => data["detail"].to_string(),
            },
        }),
        Some(name) => Err(format!("unknown action in log: {name}")),
        None => Err(format!("log line has no action: {line}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_round_trips_through_a_log_line() {
        let actions = vec![
            Action::Toggle,
            Action::Letter { ch: 'a' },
            Action::Arrow { dx: -1, dy: 0 },
            Action::Space,
            Action::Enter,
            Action::Escape,
            Action::Help,
            Action::Opened {
                screen: Rect {
                    x: 0,
                    y: 0,
                    w: 1920,
                    h: 1080,
                },
            },
        ];
        for action in actions {
            let line = action_line(&action, "2026-12-17T10:33:06.123456+00:00");
            assert_eq!(parse_action(&line), Ok(action));
        }
        let line = action_line(
            &Action::Letter { ch: 'a' },
            "2026-12-17T10:33:06.123456+00:00",
        );
        assert_eq!(
            line,
            "{\"t\": \"2026-12-17T10:33:06.123456+00:00\", \"action\": \"Letter\", \"ch\": \"a\"}"
        );
    }

    #[test]
    fn every_kind_of_failed_round_trips() {
        let kinds = [
            FailKind::Click,
            FailKind::Draw,
            FailKind::Screen,
            FailKind::Overlay,
            FailKind::Crash,
            FailKind::Hook,
        ];
        for kind in kinds {
            let action = Action::Failed {
                kind,
                detail: "bad \"quote\" \u{e9}".to_string(),
            };
            let line = action_line(&action, "2026-01-01T00:00:00.000000+00:00");
            assert_eq!(parse_action(&line), Ok(action));
        }
    }

    #[test]
    fn unknown_kind_is_rejected() {
        let line = "{\"action\": \"Failed\", \"kind\": \"nope\", \"detail\": \"\"}";
        assert!(parse_action(line).is_err());
    }

    #[test]
    fn days_to_date() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_804), (2026, 12, 17));
    }
}
