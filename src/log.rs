//! The local operation log: `<config dir>/logs/YYYY-MM-DD.log`, written with
//! `tracing`. This is the one place that configures it.
//!
//! Nothing is written until [`init`] runs, which only the binary does, and not
//! for a dry run. A log that cannot be opened never changes a command's result.
//! Events carry identifiers and outcomes only: never credentials, headers,
//! request or response bodies, URL queries, asset URLs or error messages.
//! Pass outside strings as plain values, not with `%`, so they stay escaped.
#[cfg(test)]
pub(crate) mod tests;

use crate::config::config_dir;
use std::io::Write;
use std::path::Path;
use tracing::level_filters::LevelFilter;
use tracing::{Span, Subscriber};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::Targets;
use tracing_subscriber::layer::{Layer, SubscriberExt};

/// Daily files always kept, today's included.
const KEEP_FILES: usize = 90;

/// Start logging. `ARTIFACT_LOG=off` keeps it off, and `--verbose` or
/// `ARTIFACT_LOG=debug` adds one line per HTTP request.
pub fn init(verbose: bool) {
    let level = std::env::var("ARTIFACT_LOG").unwrap_or_default();
    if level.eq_ignore_ascii_case("off") {
        return;
    }
    let started = config_dir()
        .map_err(str::to_owned)
        .and_then(|directory| {
            subscriber(
                &directory.join("logs"),
                verbose || level.eq_ignore_ascii_case("debug"),
            )
        })
        .and_then(|subscriber| {
            tracing::subscriber::set_global_default(subscriber).map_err(|error| error.to_string())
        });
    if let Err(reason) = started {
        let _ = writeln!(
            std::io::stderr(),
            "Warning: cannot write the log: {}",
            reason.escape_debug()
        );
    }
}

/// The span that marks every line of one run of `command`.
pub fn run_span(command: &'static str) -> Span {
    let mut id = uuid::Uuid::new_v4().simple().to_string();
    id.truncate(8);
    tracing::info_span!("run", %id, cmd = command)
}

fn subscriber(directory: &Path, debug: bool) -> Result<impl Subscriber + Send + Sync, String> {
    // The appender reads the directory (to prune) before it would create it.
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    // Written synchronously: a line is on disk before the next request is sent,
    // and `process::exit` loses nothing.
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_suffix("log")
        // It prunes to one below this before opening today's file, which may
        // already be among those counted.
        .max_log_files(KEEP_FILES + 1)
        .build(directory)
        .map_err(|error| error.to_string())?;
    let level = if debug {
        LevelFilter::DEBUG
    } else {
        LevelFilter::INFO
    };
    // Only this crate: dependencies can log URLs and headers.
    let only_ours = Targets::new().with_target(env!("CARGO_CRATE_NAME"), level);
    let layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(appender)
        .with_filter(only_ours);
    Ok(tracing_subscriber::registry().with(layer))
}
