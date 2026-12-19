use super::MAX_LOCAL_FILES;
use crate::error::{Error, Result};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

fn invalid() -> Error {
    Error::Validation(
        "Asset paths must be safe relative paths without hidden or reserved components.".into(),
    )
}

pub fn validate_path(path: &str) -> Result<()> {
    if path.is_empty() || path.chars().count() > 512 || path.starts_with('/') || path.ends_with('/')
    {
        return Err(invalid());
    }
    if path.chars().any(|c| c.is_control()
        || matches!(c, '\\' | ':' | '%' | '?' | '#' | ';' | '<' | '>' | '"' | '|' | '*')
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
        return Err(invalid());
    }
    for part in path.split('/') {
        if part.is_empty()
            || part.starts_with('.')
            || part.ends_with('.')
            || part.ends_with(' ')
            || part.starts_with(' ')
            || part.len() > 255
        {
            return Err(invalid());
        }
        let stem = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end_matches(' ')
            .to_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
        ) || stem.strip_prefix("COM").is_some_and(reserved_digit)
            || stem.strip_prefix("LPT").is_some_and(reserved_digit)
        {
            return Err(invalid());
        }
    }
    Ok(())
}

/// Whether source collection leaves this path out: some component is a
/// `node_modules` or `target` directory, in any letter case.
pub fn skipped_by_collect(path: &str) -> bool {
    path.split('/').any(|part| {
        matches!(
            part.to_ascii_lowercase().as_str(),
            "node_modules" | "target"
        )
    })
}

fn reserved_digit(value: &str) -> bool {
    matches!(
        value,
        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
    )
}

/// The name a case-insensitive, normalization-insensitive filesystem (macOS,
/// Windows) sees: NFC and NFD spellings of "é" name one file on macOS.
fn collision_key(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

/// Validate the complete set, including cross-platform filename collisions.
pub fn validate_set<'a>(paths: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut files = BTreeSet::new();
    let mut directories = BTreeMap::new();
    let mut has_index = false;
    for path in paths {
        validate_path(path)?;
        for (position, _) in path.match_indices('/') {
            let directory = &path[..position];
            if directories
                .insert(collision_key(directory), directory)
                .is_some_and(|previous| previous != directory)
            {
                return Err(Error::Validation(
                    "Asset directories contain case-insensitive collisions.".into(),
                ));
            }
        }
        has_index |= path == "index.html";
        if !files.insert(collision_key(path)) {
            return Err(Error::Validation(
                "Asset paths contain duplicates or case-insensitive collisions.".into(),
            ));
        }
        if files.len() > MAX_LOCAL_FILES {
            return Err(Error::Validation(
                "An artifact may contain at most 4080 files.".into(),
            ));
        }
    }
    if !has_index {
        return Err(Error::Validation(
            "The static asset set must include index.html.".into(),
        ));
    }
    for file in &files {
        for (position, _) in file.match_indices('/') {
            if files.contains(&file[..position]) {
                return Err(Error::Validation(
                    "Asset paths contain a file/directory collision.".into(),
                ));
            }
        }
    }
    Ok(())
}
