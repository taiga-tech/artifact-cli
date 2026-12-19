use crate::error::{Error, Result};
use serde_json::Value;
use std::io::{self, Write};

pub fn success(mut value: Value, json_output: bool) -> Result<()> {
    value["ok"] = Value::Bool(true);
    print(&value, json_output)
}

pub fn failure(error: &Error, json_output: bool) {
    if json_output {
        let _ = writeln!(io::stdout().lock(), "{}", error.as_json());
    } else if matches!(error, Error::Partial { .. }) {
        // A partial failure shows what was already done, not only the error.
        let _ = print(&error.as_json(), false);
    } else {
        let _ = writeln!(
            io::stderr().lock(),
            "Error [{}]: {}",
            error.code(),
            error.to_string().escape_debug()
        );
    }
}

fn print(value: &Value, json_output: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json_output {
        serde_json::to_writer(&mut out, value)
            .map_err(|_| Error::Io(io::Error::other("Cannot write JSON output")))?;
        writeln!(out)?;
    } else {
        // JSON escaping prevents control sequences in remote titles or local paths
        // from being interpreted by the terminal.
        let text = serde_json::to_string_pretty(value)
            .map_err(|_| Error::Protocol("Cannot format output".into()))?;
        writeln!(out, "{text}")?;
    }
    Ok(())
}
