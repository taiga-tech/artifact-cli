use clap::Subcommand;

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
