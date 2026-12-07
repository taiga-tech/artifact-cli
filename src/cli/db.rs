use clap::Subcommand;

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
