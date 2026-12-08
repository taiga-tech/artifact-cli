//! The local operation log: `<config dir>/logs/YYYY-MM-DD.log`.
//!
//! Nothing is written until [`init`] runs, which only the binary does, and not
//! for a dry run. A log that cannot be written never changes a command's result.
//! Callers pass identifiers and outcomes only: never credentials, headers,
//! request or response bodies, URL queries or asset URLs.
mod file;
mod format;
#[cfg(test)]
mod tests;

use crate::config::config_dir;
use format::{date_of, Stamp};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

const KEEP_DAYS: u64 = 90;

struct Logger {
    directory: Result<PathBuf, &'static str>,
    command: &'static str,
    run: String,
    debug: bool,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    swept_on: String,
    warned: bool,
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

/// Start logging this run of `command`. `ARTIFACT_LOG=off` keeps it off and
/// `ARTIFACT_LOG=debug` or `verbose` adds one line per HTTP request.
pub fn init(command: &'static str, verbose: bool) {
    let level = std::env::var("ARTIFACT_LOG").unwrap_or_default();
    if level == "off" {
        return;
    }
    let directory = config_dir().map(|directory| directory.join("logs"));
    let _ = LOGGER.set(Logger::new(directory, command, verbose || level == "debug"));
}

pub fn info(event: &str, fields: &[(&str, &str)]) {
    with(|logger| logger.write("info", event, fields));
}

pub fn error(event: &str, fields: &[(&str, &str)]) {
    with(|logger| logger.write("error", event, fields));
}

/// Recorded only with `--verbose` or `ARTIFACT_LOG=debug`.
pub fn debug(event: &str, fields: &[(&str, &str)]) {
    with(|logger| {
        if logger.debug {
            logger.write("debug", event, fields);
        }
    });
}

fn with(action: impl FnOnce(&Logger)) {
    #[cfg(test)]
    if let Some(logger) = tests::captured() {
        return action(&logger);
    }
    if let Some(logger) = LOGGER.get() {
        action(logger);
    }
}

impl Logger {
    fn new(directory: Result<PathBuf, &'static str>, command: &'static str, debug: bool) -> Self {
        let mut run = uuid::Uuid::new_v4().simple().to_string();
        run.truncate(8);
        Self {
            directory,
            command,
            run,
            debug,
            state: Mutex::default(),
        }
    }

    fn write(&self, level: &str, event: &str, fields: &[(&str, &str)]) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let stamp = Stamp::now();
        let mut all = vec![("run", self.run.as_str()), ("cmd", self.command)];
        all.extend_from_slice(fields);
        let line = format::line(&stamp.time, level, event, &all);
        let written = match &self.directory {
            Ok(directory) => {
                let result = file::append(directory, &stamp.date, &line);
                if result.is_ok() && state.swept_on != stamp.date {
                    file::sweep(directory, &cutoff());
                    state.swept_on = stamp.date;
                }
                result.map_err(|error| error.to_string())
            }
            Err(reason) => Err((*reason).to_owned()),
        };
        if let Err(reason) = written {
            if !state.warned {
                state.warned = true;
                let _ = writeln!(
                    std::io::stderr(),
                    "Warning: cannot write the log: {}",
                    reason.escape_debug()
                );
            }
        }
    }
}

/// Files dated before this are older than the retention period.
fn cutoff() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    date_of((now.as_secs() / 86_400).saturating_sub(KEEP_DAYS))
}
