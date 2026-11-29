use crate::error::{Error, Result};
use reqwest::Response;
use serde_json::Value;
use std::io::{self, Write};

use super::MAX_BYTES;

pub(super) fn encode_request(body: &Value) -> Result<Vec<u8>> {
    let mut buffer = LimitedBuffer(Vec::new());
    serde_json::to_writer(&mut buffer, body)
        .map_err(|_| Error::Validation("Encoded upload exceeds 16 MiB".into()))?;
    Ok(buffer.0)
}

struct LimitedBuffer(Vec<u8>);

impl Write for LimitedBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BYTES.saturating_sub(self.0.len()) {
            return Err(io::Error::other("Request size limit exceeded"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) async fn read_limited(mut response: Response, limit: usize) -> Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(Error::Protocol(
            "Response exceeds the permitted size".into(),
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Network)? {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err(Error::Protocol(
                "Response exceeds the permitted size".into(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn limit_applies_to_json_escaping_and_not_just_raw_source_size() {
        let oversized = json!({"content":"\"".repeat(MAX_BYTES / 2)});
        assert!(matches!(
            encode_request(&oversized),
            Err(Error::Validation(_))
        ));
    }
}
