use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "artifact",
    version,
    about = "Manage Claude Artifacts with existing Claude Code credentials"
)]
#[command(
    after_help = "Credentials stay in Claude Code. This CLI never logs in or refreshes tokens.\nUse artifact <command> --help for command-specific options."
)]
pub struct Cli {
    /// Print compact JSON, including failures (watch emits JSON Lines).
    #[arg(long, global = true)]
    pub json: bool,
    /// Read .credentials.json from this directory (overrides CLAUDE_CONFIG_DIR).
    #[arg(long, global = true, value_name = "DIRECTORY")]
    pub claude_config_dir: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Inspect local credentials; --online also makes a read-only API request.
    Doctor {
        #[arg(long)]
        online: bool,
    },
    /// List all artifacts visible to the account, including other surfaces and shared ones.
    List {
        /// Maximum number of artifacts to return.
        #[arg(long, default_value_t = 1000, value_parser = clap::value_parser!(u32).range(1..=1000))]
        limit: u32,
        /// Artifacts you own, ones shared with you, or both.
        #[arg(long, value_parser = ["mine", "shared", "all"], default_value = "all")]
        scope: String,
        /// Only artifacts pinned to your sidebar.
        #[arg(long)]
        pinned: bool,
        /// Continue a listing from the next_page_token it returned.
        #[arg(long)]
        page_token: Option<String>,
    },
    /// Show artifact metadata without credentials or signed URLs.
    Info { target: Option<String> },
    /// Associate a directory with an existing artifact; does not contact the API.
    Init {
        target: String,
        #[arg(long, default_value = ".")]
        source: PathBuf,
        #[arg(long)]
        title: Option<String>,
    },
    /// List the artifact types available to `create --type`, or inspect one.
    #[command(args_conflicts_with_subcommands = true)]
    Types {
        /// Filter types by text in their title or description.
        #[arg(long)]
        query: Option<String>,
        #[command(subcommand)]
        action: Option<TypeAction>,
    },
    /// Show the runtime contract: capabilities a page can declare, the author guide, or TypeScript definitions.
    Contract {
        /// A contract version such as 0.2.47.
        #[arg(default_value = "latest")]
        version: String,
        /// Include the page-author guide.
        #[arg(long, conflicts_with = "defs")]
        prompt: bool,
        /// Include TypeScript definitions for these names (default: claude and every capability).
        #[arg(long, num_args = 0.., value_name = "NAME")]
        defs: Option<Vec<String>>,
    },
    /// Create a new artifact from HTML or a prebuilt static directory, or from a type.
    Create {
        #[arg(default_value = ".")]
        source: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, conflicts_with = "artifact_type")]
        label: Option<String>,
        /// Create from an artifact type (type_id or exact name from `artifact types`).
        #[arg(
            long = "type",
            value_name = "TYPE",
            requires = "output",
            conflicts_with_all = ["source", "capabilities", "clear_capabilities", "contract"]
        )]
        artifact_type: Option<String>,
        /// New directory to pull the created typed artifact into.
        #[arg(long, requires = "artifact_type")]
        output: Option<PathBuf>,
        #[command(flatten)]
        declaration: DeclarationArgs,
        /// Validate files without credentials, network access or local writes.
        #[arg(long)]
        dry_run: bool,
    },
    /// Download a complete artifact version into a new directory.
    Pull {
        target: String,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long)]
        version: Option<String>,
    },
    /// Replace the deployed file set, with a version precondition.
    Push {
        #[arg(long)]
        artifact: Option<String>,
        #[arg(long)]
        source: Option<PathBuf>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        label: Option<String>,
        /// Require this version instead of the locally saved version.
        #[arg(long)]
        base_version: Option<String>,
        /// Validate files without credentials, network access or local writes.
        #[arg(long)]
        dry_run: bool,
        /// Resend a push whose outcome was unknown, using the attempt_id it reported.
        #[arg(long, value_name = "ATTEMPT_ID", conflicts_with = "dry_run")]
        resend_attempt: Option<String>,
        #[command(flatten)]
        declaration: DeclarationArgs,
    },
    /// Show hashes that changed since the last pull/create/push (offline).
    Status,
    /// Read and edit single files of an artifact without a local copy.
    File {
        #[command(subcommand)]
        action: FileAction,
    },
    /// Show local added/modified/deleted paths; --remote checks live files.
    Diff {
        #[arg(long)]
        remote: bool,
    },
    /// Show retained versions of an artifact.
    History { target: Option<String> },
    /// Inspect sharing, or set owner-only/organization access with --yes.
    Share {
        target: Option<String>,
        #[arg(long, value_parser = ["private", "org"], requires = "yes", conflicts_with_all = ["add", "remove"])]
        mode: Option<String>,
        /// Share with a person by claude.ai account UUID (repeatable). Requires --yes.
        #[arg(long, value_name = "ACCOUNT_UUID", requires = "yes")]
        add: Vec<String>,
        /// Stop sharing with a person by account UUID (repeatable). Requires --yes.
        #[arg(long, value_name = "ACCOUNT_UUID", requires = "yes")]
        remove: Vec<String>,
        /// What people added with --add may do.
        #[arg(long, value_parser = ["view", "comment"], default_value = "comment", requires = "add")]
        access: String,
        #[arg(long)]
        yes: bool,
    },
    /// Read comment threads, or reply to and resolve threads a person sent to Claude.
    Comments {
        #[command(subcommand)]
        action: CommentAction,
    },
    /// Display names for person IDs (u_...) known to an artifact that declares `user`.
    Profiles {
        target: String,
        #[arg(required = true, num_args = 1..=64, value_name = "PERSON_ID")]
        ids: Vec<String>,
    },
    /// Read and write the artifact's database (shared and per-person documents).
    Db {
        #[command(subcommand)]
        action: DbAction,
    },
    /// Manage the uploaded asset store (kept apart from published files).
    Assets {
        #[command(subcommand)]
        action: AssetAction,
    },
    /// Change an artifact's title (recorded as a new version).
    Rename { target: String, title: String },
    /// Pin an artifact to your claude.ai sidebar.
    Pin { target: String },
    /// Unpin an artifact from your claude.ai sidebar.
    Unpin { target: String },
    /// Restore retained original files as a new version at the same URL.
    Rollback {
        target: Option<String>,
        #[arg(long)]
        to_version: String,
        #[arg(long)]
        base_version: Option<String>,
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Print or open an artifact URL (no credentials needed).
    Open {
        target: Option<String>,
        /// Print the URL without launching a browser.
        #[arg(long)]
        print: bool,
    },
    /// Delete an artifact. An explicit ID and --yes are required.
    Delete {
        target: String,
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Watch a synchronized project and publish stable local changes.
    Watch {
        #[arg(long, default_value_t = 2000, value_parser = clap::value_parser!(u64).range(200..=60000))]
        interval_ms: u64,
        #[arg(long, default_value_t = 750, value_parser = clap::value_parser!(u64).range(200..=10000))]
        debounce_ms: u64,
        /// Check and, if changed, publish once, then exit.
        #[arg(long)]
        once: bool,
    },
}

pub use crate::cli_actions::{AssetAction, CommentAction, DbAction, DeclarationArgs, TypeAction};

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
