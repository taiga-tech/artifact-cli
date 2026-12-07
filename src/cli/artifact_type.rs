use clap::Subcommand;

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
