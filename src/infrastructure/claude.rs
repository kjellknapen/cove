use crate::{
    Result,
    domain::ticket::{Event, EventKind, Harness},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct Hook {
    session_id: String,
    prompt_id: Option<String>,
    hook_event_name: String,
    cwd: String,
    agent_id: Option<String>,
}

pub fn lifecycle(payload: &str, now: u64) -> Result<Option<Event>> {
    if payload.len() > 256_000 {
        return Err("Claude hook exceeds 256 KB".into());
    }
    let hook: Hook = serde_json::from_str(payload).map_err(|_| "Invalid Claude hook JSON")?;
    if hook.agent_id.is_some() {
        return Ok(None);
    }
    let kind = match hook.hook_event_name.as_str() {
        "UserPromptSubmit" => EventKind::Started,
        "Stop" => EventKind::Completed,
        "StopFailure" => EventKind::Interrupted,
        "SessionStart" | "SessionEnd" => EventKind::Disconnected,
        _ => return Ok(None),
    };
    let turn = match hook.prompt_id {
        Some(prompt) => prompt,
        None if kind == EventKind::Disconnected => "session".into(),
        None => {
            return Err("Claude lifecycle hooks must include prompt_id; update Claude Code".into());
        }
    };
    let identity = serde_json::to_vec(&(&hook.session_id, &turn, &hook.hook_event_name))?;
    let event_id = format!("claude:{:x}", Sha256::digest(identity));
    let project = std::path::Path::new(&hook.cwd)
        .file_name()
        .and_then(|p| p.to_str())
        .unwrap_or("Claude Code");
    let event = Event {
        integration: Harness::ClaudeCode,
        conversation_id: hook.session_id,
        event_id,
        turn_id: turn,
        kind,
        occurred_at: now,
        sequence: None,
        title: format!("Claude Code · {}", super::cairn::display_text(project, 100)),
        project: super::cairn::display_text(project, 160),
        reason: if kind == EventKind::Interrupted {
            "Turn failed in Claude Code"
        } else {
            ""
        }
        .into(),
        origin_id: None,
    };
    event.validate(now).map_err(std::io::Error::other)?;
    Ok(Some(event))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_main_agent_lifecycle_without_retaining_prompt_or_response() {
        for (hook, kind) in [
            ("UserPromptSubmit", EventKind::Started),
            ("Stop", EventKind::Completed),
            ("StopFailure", EventKind::Interrupted),
            ("SessionStart", EventKind::Disconnected),
            ("SessionEnd", EventKind::Disconnected),
        ] {
            let payload = serde_json::json!({"session_id":"session-1","prompt_id":"prompt-1","cwd":"/code/cove","hook_event_name":hook,"prompt":"SECRET","last_assistant_message":"PRIVATE","transcript_path":"/never/read/this"}).to_string();
            let event = lifecycle(&payload, 100).unwrap().unwrap();
            assert_eq!(event.kind, kind);
            assert_eq!(event.integration, Harness::ClaudeCode);
            assert_eq!(event.conversation_id, "session-1");
            let stored = serde_json::to_string(&event).unwrap();
            assert!(
                !stored.contains("SECRET")
                    && !stored.contains("PRIVATE")
                    && !stored.contains("/never/read")
            );
        }
    }

    #[test]
    fn identity_is_stable_across_metadata_changes_and_missing_turns_are_explicit() {
        let mut payload = serde_json::json!({"session_id":"session-1","prompt_id":"prompt-1","cwd":"/code/cove","hook_event_name":"Stop","last_assistant_message":"first"});
        let first = lifecycle(&payload.to_string(), 100).unwrap().unwrap();
        payload["last_assistant_message"] = "different".into();
        let second = lifecycle(&payload.to_string(), 200).unwrap().unwrap();
        assert_eq!(first.event_id, second.event_id);
        payload.as_object_mut().unwrap().remove("prompt_id");
        assert!(lifecycle(&payload.to_string(), 200).is_err());
        payload["hook_event_name"] = "SessionStart".into();
        assert!(lifecycle(&payload.to_string(), 200).unwrap().is_some());
    }

    #[test]
    fn ignores_subagents_and_unsupported_events_and_rejects_unsafe_identity() {
        let mut payload = serde_json::json!({"session_id":"session-1","prompt_id":"prompt-1","cwd":"/code/cove","hook_event_name":"Stop","agent_id":"subagent-1"});
        assert!(lifecycle(&payload.to_string(), 100).unwrap().is_none());
        payload.as_object_mut().unwrap().remove("agent_id");
        payload["hook_event_name"] = "PermissionRequest".into();
        assert!(lifecycle(&payload.to_string(), 100).unwrap().is_none());
        payload["hook_event_name"] = "Stop".into();
        payload["session_id"] = "$(command)".into();
        assert!(lifecycle(&payload.to_string(), 100).is_err());
    }
}
