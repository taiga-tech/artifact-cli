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
