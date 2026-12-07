use clap::Subcommand;
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum FileAction {
    /// List the files of a version with sizes, hashes and whether the artifact's type owns them.
    List {
        target: String,
        #[arg(long)]
        version: Option<String>,
    },
    /// Read one file of a version; --output saves it to a new file.
    Get {
        target: String,
        path: String,
        #[arg(long)]
        version: Option<String>,
        /// New file to write the content to (never overwrites).
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Replace text in one live file; the edit is based on the version it was read from.
    Replace {
        target: String,
        path: String,
        /// Text to find; it must occur exactly once unless --all is given.
        #[arg(long)]
        old: String,
        #[arg(long)]
        new: String,
        /// Replace every occurrence.
        #[arg(long)]
        all: bool,
        /// Read and check the edit but send nothing.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        label: Option<String>,
    },
    /// Add, replace or delete several files at once; other files are kept.
    Patch {
        target: String,
        /// The version the change is based on. A different live version stops the write.
        #[arg(long)]
        base_version: String,
        /// Add or replace a file: REMOTE_PATH=LOCAL_FILE.
        #[arg(long, value_name = "REMOTE_PATH=LOCAL_FILE")]
        put: Vec<String>,
        /// Delete a file.
        #[arg(long, value_name = "REMOTE_PATH")]
        delete: Vec<String>,
        /// Send a change of more than 256 files as several writes in order.
        #[arg(long)]
        split: bool,
        /// Copy files from this other artifact (ID or URL); name them with --copy.
        #[arg(long, value_name = "SOURCE")]
        copy_from: Option<String>,
        /// A version of the source to copy from (default: its live version, fixed when planned).
        #[arg(long, value_name = "VERSION")]
        source_version: Option<String>,
        /// A file to copy: SOURCE_PATH or SOURCE_PATH=DEST_PATH.
        #[arg(long, value_name = "SOURCE_PATH[=DEST_PATH]")]
        copy: Vec<String>,
        /// Check the change against the base version but send nothing.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        label: Option<String>,
    },
}
