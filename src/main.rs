use artifact_cli::{cli::Cli, commands, output};
use clap::Parser;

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
    let result = commands::run(cli)
        .await
        .and_then(|value| output::success(value, json_output));
    match result {
        Ok(true) => (),
        Ok(false) => std::process::exit(1),
        Err(error) => {
            output::failure(&error, json_output);
            std::process::exit(error.exit_code());
        }
    }
}
