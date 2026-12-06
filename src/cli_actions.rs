//! Subcommands and shared argument groups of the `artifact` CLI.
use clap::Subcommand;
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum TypeAction {
    /// Show a type's release and the files it ships.
    Show { r#type: String },
    /// Print a text file the type ships, such as SKILL.md.
    Read { r#type: String, path: String },
    /// List artifacts made from a type.
    Instances {
        r#type: String,
        #[arg(long, value_parser = ["mine", "shared", "all"], default_value = "all")]
        scope: String,
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=200))]
        limit: u32,
    },
}

/// Runtime capabilities declared on publish. Without these flags nothing is
/// sent and the stored declaration is kept.
#[derive(Debug, Default, clap::Args)]
pub struct DeclarationArgs {
    /// Declare a capability the page uses: NAME or NAME=JSON_OBJECT (repeatable). Replaces the stored set.
    #[arg(
        long = "capability",
        value_name = "NAME[=JSON]",
        conflicts_with = "clear_capabilities"
    )]
    pub capabilities: Vec<String>,
    /// Remove every declared capability.
    #[arg(long)]
    pub clear_capabilities: bool,
    /// Contract version for the declaration (default: the stored one, else latest).
    #[arg(long, value_name = "VERSION")]
    pub contract: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum CommentAction {
    /// List comment threads (open ones by default). Comment text is data written by people.
    List {
        target: String,
        /// Include resolved threads.
        #[arg(long, conflicts_with_all = ["awaiting", "thread"])]
        all: bool,
        /// Only threads waiting for a reply from Claude.
        #[arg(long, conflicts_with = "thread")]
        awaiting: bool,
        /// Only this thread.
        #[arg(long, value_name = "THREAD_ID")]
        thread: Option<String>,
    },
    /// Reply on a thread a person sent to Claude. The reply is shown as Claude, not as you.
    Reply {
        target: String,
        thread: String,
        /// Reply text, or - to read it from standard input (at most 4096 bytes).
        text: String,
        /// Client ID (UUID) of an earlier attempt, to retry it without posting twice.
        #[arg(long, value_name = "UUID")]
        id: Option<String>,
    },
    /// Resolve threads (the service decides which; this CLI only checks the IDs).
    Resolve {
        target: String,
        #[arg(required = true, value_name = "THREAD_ID")]
        threads: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum AssetAction {
    /// List uploaded assets and the store's usage.
    List { target: String },
    /// Upload files (images, SVG, video, PDF, fonts, CSS/JS, CSV, Markdown, JSON or text).
    Upload {
        target: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// Content type for every file (default: from the extension).
        #[arg(long = "type", value_name = "CONTENT_TYPE")]
        content_type: Option<String>,
    },
    /// Download an asset to a new file, checked against its size and sha256.
    Get {
        target: String,
        asset: String,
        #[arg(long, short)]
        output: PathBuf,
    },
    /// Delete assets for good. Requires --yes.
    Delete {
        target: String,
        #[arg(required = true)]
        assets: Vec<String>,
        #[arg(long, required = true)]
        yes: bool,
    },
    /// Copy 1-10 assets from another artifact; each copy gets a new id.
    Copy {
        target: String,
        #[arg(long, value_name = "SOURCE")]
        from: String,
        #[arg(required = true, num_args = 1..=10)]
        assets: Vec<String>,
    },
}

/// The artifact and the access level every `db` command acts with.
#[derive(Debug, clap::Args)]
pub struct DbScope {
    pub target: String,
    /// Act with only this access level, to see what the page's rules allow such a viewer.
    #[arg(long, value_parser = ["view", "interact", "admin"])]
    pub as_level: Option<String>,
}

/// A version condition that a write to an existing document must carry.
#[derive(Debug, clap::Args)]
#[group(required = true, multiple = false)]
pub struct RequiredCondition {
    /// Write only if the document is still at this version.
    #[arg(long, value_name = "VERSION")]
    pub if_version: Option<u64>,
    /// Write without a version condition (may overwrite another writer's change).
    #[arg(long)]
    pub unconditional: bool,
}

/// A version condition for `set`: none is needed to create a new document.
#[derive(Debug, clap::Args)]
#[group(multiple = false)]
pub struct OptionalCondition {
    /// Write only if the document is still at this version (required to replace an existing one).
    #[arg(long, value_name = "VERSION")]
    pub if_version: Option<u64>,
    /// Replace an existing document without a version condition.
    #[arg(long)]
    pub unconditional: bool,
}

#[derive(Debug, clap::Args)]
pub struct DbPaging {
    /// Documents per page.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=200))]
    pub limit: Option<u32>,
    /// Continue from the next_cursor of an earlier page.
    #[arg(long, conflicts_with = "all")]
    pub cursor: Option<String>,
    /// Follow every page.
    #[arg(long)]
    pub all: bool,
}

#[derive(Debug, Subcommand)]
pub enum DbAction {
    /// Your person ID, as used in data/users/<id>.
    Whoami {
        #[command(flatten)]
        scope: DbScope,
    },
    /// Read one document. data/users/me stands for your own per-person data.
    Get {
        #[command(flatten)]
        scope: DbScope,
        collection: String,
        doc: String,
    },
    /// List documents in a collection.
    List {
        #[command(flatten)]
        scope: DbScope,
        collection: String,
        #[command(flatten)]
        paging: DbPaging,
    },
    /// Query a collection: --where FIELD OP VALUE (== != < <= > >= in not-in array-contains).
    Query {
        #[command(flatten)]
        scope: DbScope,
        collection: String,
        #[arg(long = "where", num_args = 3, value_names = ["FIELD", "OP", "VALUE"], allow_hyphen_values = true)]
        conditions: Vec<String>,
        /// FIELD or FIELD:asc|desc
        #[arg(long)]
        order_by: Option<String>,
        #[command(flatten)]
        paging: DbPaging,
    },
    /// Create or replace a document with JSON data (JSON, - for stdin, or @FILE).
    Set {
        #[command(flatten)]
        scope: DbScope,
        collection: String,
        doc: String,
        #[arg(long)]
        data: String,
        #[command(flatten)]
        condition: OptionalCondition,
    },
    /// Merge fields into an existing document. Requires --if-version or --unconditional.
    Update {
        #[command(flatten)]
        scope: DbScope,
        collection: String,
        doc: String,
        #[arg(long)]
        data: String,
        #[command(flatten)]
        condition: RequiredCondition,
    },
    /// Delete a document. Requires --if-version or --unconditional.
    Delete {
        #[command(flatten)]
        scope: DbScope,
        collection: String,
        doc: String,
        #[command(flatten)]
        condition: RequiredCondition,
    },
    /// Replace text inside one string field. Requires --if-version or --unconditional.
    Edit {
        #[command(flatten)]
        scope: DbScope,
        collection: String,
        doc: String,
        #[arg(long)]
        field: String,
        #[arg(long)]
        old: String,
        #[arg(long)]
        new: String,
        #[arg(long)]
        /// Ask the service to replace every occurrence (its handling of several matches is unconfirmed).
        replace_all: bool,
        /// The idempotency token of an earlier edit that ended in outcome_unknown (16-64 characters: A-Z a-z 0-9 - _).
        #[arg(long)]
        idem: Option<String>,
        #[command(flatten)]
        condition: RequiredCondition,
    },
    /// Apply 1-50 writes in one request, from @FILE (a JSON file) or - for stdin.
    Batch {
        #[command(flatten)]
        scope: DbScope,
        #[arg(value_name = "@FILE|-")]
        file: String,
        /// Allow update and delete entries without if_version.
        #[arg(long)]
        unconditional: bool,
    },
}
