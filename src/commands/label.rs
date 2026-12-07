//! Validation of titles and version labels.
use crate::error::{Error, Result};

pub(super) fn validate_label(text: &str, name: &str, max: usize) -> Result<()> {
    if text.trim().is_empty() || text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(Error::Validation(format!(
            "The {name} must contain 1–{max} characters without control characters"
        )));
    }
    Ok(())
}
