use artifact_cli::{cli::Cli, commands, log, output};
use clap::Parser;
use tracing::Instrument;

#[tokio::main]
async fn main() {
    let json_requested = std::env::args_os().any(|arg| arg == "--json");
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            if json_requested && error.use_stderr() {
                let value = serde_json::json!({"ok":false,"error":{"code":"invalid_arguments","message":error.to_string()}});
                println!("{value}");
                std::process::exit(2);
            }
            error.exit();
        }
    };
    let json_output = cli.json;
    // A dry run writes nothing locally, so it is not logged either.
    if !cli.command.is_dry_run() {
        log::init(cli.verbose);
    }
    let span = log::run_span(cli.command.name());
    let result = commands::run(cli)
        .instrument(span.clone())
        .await
        .and_then(|value| output::success(value, json_output));
    match result {
        Ok(true) => (),
        Ok(false) => std::process::exit(1),
        Err(error) => {
            span.in_scope(|| commands::record_failure(&error));
            output::failure(&error, json_output);
            std::process::exit(error.exit_code());
        }
    }
}
