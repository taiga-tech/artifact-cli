//! The user's home and this CLI's own configuration directory.
use std::ffi::OsString;
use std::path::PathBuf;

/// The home directory, if the environment names an absolute one.
pub fn home_dir() -> Option<PathBuf> {
    home_from(&|name| std::env::var_os(name))
}

/// Where this CLI keeps its own files: `ARTIFACT_CONFIG_DIR`, then
/// `$XDG_CONFIG_HOME/artifact-cli`, then `~/.config/artifact-cli`.
pub fn config_dir() -> Result<PathBuf, &'static str> {
    config_from(&|name| std::env::var_os(name))
}

type Lookup<'a> = dyn Fn(&str) -> Option<OsString> + 'a;

fn set(lookup: &Lookup<'_>, name: &str) -> Option<PathBuf> {
    lookup(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn home_from(lookup: &Lookup<'_>) -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    set(lookup, name).filter(|path| path.is_absolute())
}

fn config_from(lookup: &Lookup<'_>) -> Result<PathBuf, &'static str> {
    // An explicit directory never falls back: a mistake must not send files elsewhere.
    if let Some(explicit) = set(lookup, "ARTIFACT_CONFIG_DIR") {
        return if explicit.is_absolute() {
            Ok(explicit)
        } else {
            Err("ARTIFACT_CONFIG_DIR must be an absolute path")
        };
    }
    set(lookup, "XDG_CONFIG_HOME")
        .filter(|path| path.is_absolute())
        .or_else(|| home_from(lookup).map(|home| home.join(".config")))
        .map(|base| base.join("artifact-cli"))
        .ok_or("cannot determine the home directory")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(variables: &[(&str, PathBuf)]) -> Result<PathBuf, &'static str> {
        config_from(&|name| {
            variables
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.clone().into_os_string())
        })
    }

    fn absolute(name: &str) -> PathBuf {
        std::env::temp_dir().join(name)
    }

    #[test]
    fn the_explicit_directory_wins_over_xdg_and_home() {
        let variables = [
            ("ARTIFACT_CONFIG_DIR", absolute("explicit")),
            ("XDG_CONFIG_HOME", absolute("xdg")),
            ("HOME", absolute("home")),
            ("USERPROFILE", absolute("home")),
        ];
        assert_eq!(resolve(&variables), Ok(absolute("explicit")));
        assert_eq!(
            resolve(&variables[1..]),
            Ok(absolute("xdg").join("artifact-cli"))
        );
        assert_eq!(
            resolve(&variables[2..]),
            Ok(absolute("home").join(".config").join("artifact-cli"))
        );
    }

    #[test]
    fn relative_values_are_not_used() {
        let home = [
            ("HOME", absolute("home")),
            ("USERPROFILE", absolute("home")),
        ];
        let mut variables = vec![("XDG_CONFIG_HOME", PathBuf::from("relative"))];
        variables.extend(home.clone());
        assert_eq!(
            resolve(&variables),
            Ok(absolute("home").join(".config").join("artifact-cli"))
        );
        variables.push(("ARTIFACT_CONFIG_DIR", PathBuf::from("relative")));
        assert!(resolve(&variables).is_err());
        assert!(resolve(&[]).is_err());
    }
}
