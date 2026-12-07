use clap::Subcommand;
use std::path::PathBuf;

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
