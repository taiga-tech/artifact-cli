//! Short artifact IDs, as in https://claude.ai/artifact/5M7UeXXcx16TP3vzVFNDzd.
//! A short ID is the artifact UUID's 128-bit value in Bitcoin-alphabet Base58.

const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Decode a short ID to a hyphenated UUID. Returns None for anything that is
/// not a plausible short ID (wrong length, foreign characters, over 128 bits).
pub(super) fn decode(input: &str) -> Option<String> {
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
    use super::decode;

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
