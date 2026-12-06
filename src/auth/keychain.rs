use super::MAX_CREDENTIAL_BYTES;
use crate::error::{Error, Result};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Only item-not-found allows a file fallback. Access denial, cancellation and
/// a locked Keychain are surfaced instead of silently choosing another store.
pub(super) fn read_default() -> Result<Option<Zeroizing<Vec<u8>>>> {
    read_with(Path::new("/usr/bin/security"))
}

/// `read_default` with the reader program as a parameter, so tests can use a
/// dummy program instead of the real Keychain.
pub(super) fn read_with(program: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let mut child = Command::new(program)
        .args([
            "find-generic-password",
            "-s",
            "Claude Code-credentials",
            "-w",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::Auth("The macOS Keychain reader could not start.".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::Auth("The macOS Keychain reader has no output stream.".into()))?;
    let reader = thread::spawn(move || {
        let mut raw = Zeroizing::new(Vec::with_capacity((MAX_CREDENTIAL_BYTES + 1) as usize));
        stdout
            .take(MAX_CREDENTIAL_BYTES + 1)
            .read_to_end(&mut raw)?;
        Ok::<_, std::io::Error>(raw)
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(Error::Auth("The macOS Keychain request did not complete within 30 seconds. Unlock the Keychain and retry.".into()));
            }
        }
    };
    let raw = reader
        .join()
        .map_err(|_| Error::Auth("The macOS Keychain reader stopped unexpectedly.".into()))?
        .map_err(|_| Error::Auth("The macOS Keychain result could not be read.".into()))?;
    // security maps errSecItemNotFound (-25300) to exit status 44.
    if status.code() == Some(44) {
        return Ok(None);
    }
    if !status.success() {
        return Err(Error::Auth("macOS Keychain access failed or was denied. Unlock the Keychain and allow access before retrying.".into()));
    }
    if raw.len() as u64 > MAX_CREDENTIAL_BYTES {
        return Err(Error::Auth(
            "The macOS Keychain credential exceeds 1 MiB.".into(),
        ));
    }
    Ok(Some(raw))
}
