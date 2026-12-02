use crate::Result;
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

const EVENTS: [&str; 5] = [
    "UserPromptSubmit",
    "Stop",
    "StopFailure",
    "SessionStart",
    "SessionEnd",
];

pub struct ClaudeSetup {
    pub configured: bool,
    pub disabled: bool,
    pub config_json: String,
}

impl ClaudeSetup {
    pub fn load() -> Result<Self> {
        let path = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?)
            .join(".claude/settings.json");
        let source = match std::fs::File::open(path) {
            Ok(file) => {
                let mut source = String::new();
                file.take(262145).read_to_string(&mut source)?;
                if source.len() > 262144 {
                    return Err("Claude settings exceed 256 KB".into());
                }
                source
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => "{}".into(),
            Err(error) => return Err(error.into()),
        };
        let installed = Path::new("/Applications/Cove.app/Contents/MacOS/cove");
        let executable = if installed.is_file() {
            installed.to_owned()
        } else {
            std::env::current_exe()?
        };
        Self::from_settings(&source, &executable)
    }

    fn from_settings(source: &str, executable: &Path) -> Result<Self> {
        let settings: Value = serde_json::from_str(source)
            .map_err(|_| "Could not parse Claude settings; check their JSON syntax")?;
        if !settings.is_object() {
            return Err("Claude settings must be a JSON object".into());
        }
        let disabled = settings
            .get("disableAllHooks")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut hooks = settings.get("hooks").cloned().unwrap_or_else(|| json!({}));
        let object = hooks
            .as_object_mut()
            .ok_or("Claude hooks must be an object")?;
        let mut configured = true;
        for event in EVENTS {
            let groups = object
                .entry(event)
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .ok_or("Claude hook event entries must be arrays")?;
            let present = groups.iter().any(|group| {
                group
                    .get("matcher")
                    .is_none_or(|matcher| matcher == "" || matcher == "*")
                    && group
                        .get("hooks")
                        .and_then(Value::as_array)
                        .is_some_and(|handlers| handlers.iter().any(is_cove_hook))
            });
            configured &= present;
            if !present {
                groups.push(json!({"hooks":[{"type":"command","command":executable,"args":["claude-hook"],"timeout":5,"onFailure":"continue"}]}));
            }
        }
        Ok(Self {
            configured,
            disabled,
            config_json: serde_json::to_string_pretty(&json!({"hooks":hooks}))?,
        })
    }
}

fn is_cove_hook(handler: &Value) -> bool {
    handler.get("type").and_then(Value::as_str) == Some("command")
        && handler
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(|program| {
                Path::new(program)
                    .file_name()
                    .is_some_and(|name| name == "cove")
            })
        && handler.get("args") == Some(&json!(["claude-hook"]))
        && handler.get("async").and_then(Value::as_bool) != Some(true)
        && !handler.as_object().unwrap().contains_key("if")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_existing_hooks_without_copying_unrelated_settings_or_duplicating_cove() {
        let source = json!({"hooks":{"Stop":[{"hooks":[{"type":"command","command":"existing-stop-handler"}]}]},"permissions":{"private":"SECRET"}}).to_string();
        let setup = ClaudeSetup::from_settings(
            &source,
            Path::new("/Applications/Cove.app/Contents/MacOS/cove"),
        )
        .unwrap();
        assert!(!setup.configured);
        assert!(!setup.config_json.contains("SECRET"));
        let merged: Value = serde_json::from_str(&setup.config_json).unwrap();
        assert_eq!(merged["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(
            merged["hooks"]["Stop"][0]["hooks"][0]["command"],
            "existing-stop-handler"
        );
        let second = ClaudeSetup::from_settings(
            &setup.config_json,
            Path::new("/Applications/Cove.app/Contents/MacOS/cove"),
        )
        .unwrap();
        assert!(second.configured);
        assert_eq!(second.config_json, setup.config_json);
    }

    #[test]
    fn reports_disabled_hooks_and_does_not_count_filtered_or_async_handlers() {
        let setup = ClaudeSetup::from_settings(r#"{"disableAllHooks":true,"hooks":{"Stop":[{"matcher":"never","hooks":[{"type":"command","command":"/cove","args":["claude-hook"]}]}]}}"#, Path::new("/cove")).unwrap();
        assert!(setup.disabled);
        assert!(!setup.configured);
        assert!(ClaudeSetup::from_settings(r#"{"hooks":[]}"#, Path::new("/cove")).is_err());
        assert!(!is_cove_hook(
            &json!({"type":"command","command":"/cove","args":["claude-hook"],"async":true})
        ));
        assert!(!is_cove_hook(
            &json!({"type":"command","command":"/cove","args":["claude-hook"],"if":"Bash(*)"})
        ));
    }
}
