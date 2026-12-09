//! Capturing log events in tests, also used by `commands`.
use super::super::subscriber;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use tracing::subscriber::{DefaultGuard, NoSubscriber};
use tracing::Dispatch;

/// Send this thread's events to `directory` until the guard is dropped.
pub(crate) fn capture(directory: &Path, debug: bool) -> DefaultGuard {
    // With a single dispatcher, tracing asks only the thread that reaches a
    // callsite first whether it is wanted. A second one makes it ask them all.
    static SECOND: OnceLock<Dispatch> = OnceLock::new();
    SECOND.get_or_init(|| Dispatch::new(NoSubscriber::default()));
    tracing::subscriber::set_default(subscriber(directory, debug).unwrap())
}

pub(crate) fn files(directory: &Path) -> Vec<String> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

pub(crate) fn contents(directory: &Path) -> String {
    files(directory)
        .iter()
        .map(|name| fs::read_to_string(directory.join(name)).unwrap())
        .collect()
}
