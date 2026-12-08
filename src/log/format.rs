//! One logfmt line per event, with UTC timestamps.
use std::fmt::Write;
use std::time::{SystemTime, UNIX_EPOCH};

/// Longer values are cut so that one line stays one small write.
const MAX_VALUE_CHARS: usize = 2000;

/// A UTC point in time, split for the line and the file name.
pub(super) struct Stamp {
    pub date: String,
    pub time: String,
}

impl Stamp {
    pub fn now() -> Self {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Self::at(since.as_secs(), since.subsec_millis())
    }

    pub fn at(seconds: u64, millis: u32) -> Self {
        let (days, rest) = (seconds / 86_400, seconds % 86_400);
        let date = date_of(days);
        let time = format!(
            "{date}T{:02}:{:02}:{:02}.{millis:03}Z",
            rest / 3600,
            rest / 60 % 60,
            rest % 60
        );
        Self { date, time }
    }
}

/// The civil date `days` after 1970-01-01 (H. Hinnant's `civil_from_days`).
pub(super) fn date_of(days: u64) -> String {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

pub(super) fn line(time: &str, level: &str, event: &str, fields: &[(&str, &str)]) -> String {
    let mut line = format!("ts={time} level={level} event={event}");
    for (key, value) in fields {
        let _ = write!(line, " {key}=");
        push_value(&mut line, value);
    }
    line.push('\n');
    line
}

/// Characters that could split a line or reorder how a terminal shows it.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

fn push_value(line: &mut String, value: &str) {
    let cut = value.char_indices().nth(MAX_VALUE_CHARS);
    let value = cut.map_or(value, |(end, _)| &value[..end]);
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| !c.is_whitespace() && !is_hidden(c) && !matches!(c, '"' | '=' | '\\'));
    if plain {
        line.push_str(value);
        return;
    }
    line.push('"');
    for c in value.chars() {
        match c {
            '"' => line.push_str("\\\""),
            '\\' => line.push_str("\\\\"),
            '\n' => line.push_str("\\n"),
            '\r' => line.push_str("\\r"),
            '\t' => line.push_str("\\t"),
            c if is_hidden(c) => {
                let _ = write!(line, "\\u{{{:x}}}", u32::from(c));
            }
            c => line.push(c),
        }
    }
    line.push('"');
}
