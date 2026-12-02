use crate::Result;
use serde::Deserialize;
use std::{
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Config {
    notify: Option<Vec<String>>,
}

pub struct NotifySetup {
    pub configured: bool,
    pub preserving_handler: bool,
    pub config_line: String,
}

impl NotifySetup {
    pub fn load() -> Result<Self> {
        let directory = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".codex")
            });
        let path = directory.join("config.toml");
        let source = match std::fs::File::open(path) {
            Ok(file) => {
                let mut source = String::new();
                file.take(262145).read_to_string(&mut source)?;
                if source.len() > 262144 {
                    return Err("Codex configuration exceeds 256 KB".into());
                }
                source
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error.into()),
        };
        let installed = Path::new("/Applications/Cove.app/Contents/MacOS/cove");
        let executable = if installed.is_file() {
            installed.to_owned()
        } else {
            std::env::current_exe()?
        };
        Self::from_config(&source, &executable)
    }

    fn from_config(source: &str, executable: &Path) -> Result<Self> {
        let config: Config = toml::from_str(source)
            .map_err(|_| "Could not parse Codex configuration; check its TOML syntax")?;
        let existing = config.notify.unwrap_or_default();
        if existing.len() > 128
            || existing
                .iter()
                .any(|arg| arg.len() > 4096 || arg.contains('\0'))
        {
            return Err("Codex notification command exceeds its supported size".into());
        }
        let configured = existing.first().is_some_and(|program| {
            Path::new(program)
                .file_name()
                .is_some_and(|name| name == "cove")
        }) && existing.get(1).is_some_and(|arg| arg == "codex-notify");
        let preserving_handler = !configured && !existing.is_empty();
        let mut command = vec![executable.display().to_string(), "codex-notify".into()];
        if preserving_handler {
            command.push("--forward".into());
            command.extend(existing);
        }
        let config_line = format!(
            "notify = {}",
            toml::Value::Array(command.into_iter().map(toml::Value::String).collect())
        );
        Ok(Self {
            configured,
            preserving_handler,
            config_line,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_cove_hook_is_recognized_without_suggesting_a_duplicate() {
        let setup = NotifySetup::from_config(
            r#"notify = ["/Applications/Cove.app/Contents/MacOS/cove", "codex-notify"]"#,
            Path::new("/code/cove"),
        )
        .unwrap();
        assert!(setup.configured);
        assert!(!setup.preserving_handler);
    }

    #[test]
    fn another_handler_is_preserved_in_a_valid_combined_command() {
        let setup = NotifySetup::from_config("notify = [\n '/Applications/Other App/notify', 'turn-ended',\n]\n[projects.example]\ntrust_level = 'trusted'", Path::new("/Applications/Cove.app/Contents/MacOS/cove")).unwrap();
        assert!(!setup.configured);
        assert!(setup.preserving_handler);
        let config: Config = toml::from_str(&setup.config_line).unwrap();
        assert_eq!(
            config.notify.unwrap(),
            [
                "/Applications/Cove.app/Contents/MacOS/cove",
                "codex-notify",
                "--forward",
                "/Applications/Other App/notify",
                "turn-ended"
            ]
        );
    }

    #[test]
    fn missing_hook_is_configurable_and_invalid_toml_does_not_expose_source() {
        let setup =
            NotifySetup::from_config("", Path::new("/Applications/Cove.app/Contents/MacOS/cove"))
                .unwrap();
        assert!(!setup.configured);
        assert!(!setup.preserving_handler);
        let error = NotifySetup::from_config("notify = SECRET", Path::new("/cove"))
            .err()
            .unwrap()
            .to_string();
        assert!(!error.contains("SECRET"));
    }
}
