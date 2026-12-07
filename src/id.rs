//! Artifact identifiers: UUIDs, short browser IDs, viewer URLs and version IDs.

use crate::error::{Error, Result};
use url::Url;
use uuid::Uuid;

/// Viewer URL for an artifact from any surface (Code, chat, Cowork, Design).
pub fn artifact_url(id: &str) -> String {
    format!("https://claude.ai/artifact/{id}")
}

pub fn artifact_id(input: &str) -> Result<String> {
    let value = if let Ok(url) = Url::parse(input) {
        if url.scheme() != "https"
            || url.host_str() != Some("claude.ai")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(Error::Validation(
                "Expected an artifact ID or https://claude.ai/[code/]artifact/<ID>".into(),
            ));
        }
        let path = url.path().trim_end_matches('/');
        path.strip_prefix("/code/artifact/")
            .or_else(|| path.strip_prefix("/artifact/"))
            .ok_or_else(|| Error::Validation("Invalid Claude artifact URL".into()))?
            .to_owned()
    } else {
        input.to_owned()
    };
    // Browser links use the short (Base58) form of the same UUID.
    let value = decode_short(&value).unwrap_or(value);
    if value.len() != 36
        || ![8, 13, 18, 23]
            .iter()
            .all(|&i| value.as_bytes().get(i) == Some(&b'-'))
    {
        return Err(Error::Validation(
            "Artifact ID must be a UUID or the short ID from an artifact URL".into(),
        ));
    }
    Uuid::parse_str(&value)
        .map(|id| id.hyphenated().to_string())
        .map_err(|_| {
            Error::Validation(
                "Artifact ID must be a UUID or the short ID from an artifact URL".into(),
            )
        })
}

pub fn validate_version(version: &str) -> Result<()> {
    if version.is_empty()
        || version.len() > 128
        || !version
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(Error::Validation("Invalid artifact version ID".into()));
    }
    Ok(())
}

const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Decode a short ID to a hyphenated UUID. Returns None for anything that is
/// not a plausible short ID (wrong length, foreign characters, over 128 bits).
fn decode_short(input: &str) -> Option<String> {
    // A random 128-bit value takes 21 or 22 digits; shorter strings are far
    // more likely to be typos than real IDs.
    if !(20..=22).contains(&input.len()) {
        return None;
    }
    let mut value: u128 = 0;
    for byte in input.bytes() {
        let digit = ALPHABET.iter().position(|&c| c == byte)? as u128;
        value = value.checked_mul(58)?.checked_add(digit)?;
    }
    Some(uuid::Uuid::from_u128(value).hyphenated().to_string())
}

#[cfg(test)]
mod tests {
    use super::decode_short as decode;

    #[test]
    fn decodes_observed_pairs_and_rejects_invalid_input() {
        assert_eq!(
            decode("5M7UeXXcx16TP3vzVFNDzd").as_deref(),
            Some("23336be2-ea67-47fa-abc1-ead8c645a326")
        );
        assert_eq!(
            decode("58og6qEpN6bPWNoHGEN4dD").as_deref(),
            Some("217b8666-16f2-4c64-9816-3642239ec918")
        );
        assert!(decode("0OIl0OIl0OIl0OIl0OIl0O").is_none());
        assert!(decode("zzzzzzzzzzzzzzzzzzzzzz").is_none());
        assert!(decode("short").is_none());
        assert!(decode("../../credentials/x").is_none());
    }
}
