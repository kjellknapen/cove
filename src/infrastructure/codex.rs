use crate::{
    Result,
    domain::ticket::{Event, EventKind, Harness},
};
use serde::Deserialize;

pub fn forward_notification(command: &[String], payload: &str) -> Result<()> {
    let Some(program) = command.first() else {
        return Ok(());
    };
    if std::path::Path::new(program)
        .file_name()
        .is_some_and(|name| name == "cove")
        && command.get(1).is_some_and(|arg| arg == "codex-notify")
    {
        return Err("Refusing to forward a notification back into Cove".into());
    }
    let status = std::process::Command::new(program)
        .args(&command[1..])
        .arg(payload)
        .status()?;
    if !status.success() {
        return Err("The existing Codex notification handler failed".into());
    }
    Ok(())
}

#[derive(Deserialize)]
struct Notification {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "thread-id")]
    thread_id: String,
    #[serde(rename = "turn-id")]
    turn_id: String,
    #[serde(default)]
    cwd: String,
}

pub fn completion(payload: &str, now: u64) -> Result<Event> {
    if payload.len() > 256_000 {
        return Err("Codex notification exceeds 256 KB".into());
    }
    let input: Notification = serde_json::from_str(payload)?;
    if input.kind != "agent-turn-complete" {
        return Err("Only agent-turn-complete notifications are supported".into());
    }
    let project = std::path::Path::new(&input.cwd)
        .file_name()
        .and_then(|p| p.to_str())
        .unwrap_or("Codex");
    let event = Event {
        integration: Harness::Codex,
        conversation_id: input.thread_id,
        event_id: format!("complete:{}", input.turn_id),
        turn_id: input.turn_id,
        kind: EventKind::Completed,
        occurred_at: now,
        sequence: None,
        title: format!("Codex · {}", super::cairn::display_text(project, 100)),
        project: super::cairn::display_text(project, 160),
        reason: "Response ready to review".into(),
        origin_id: None,
    };
    event.validate(now).map_err(std::io::Error::other)?;
    Ok(event)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarding_cannot_recurse_into_the_cove_hook() {
        assert!(
            forward_notification(
                &[
                    "/Applications/Cove.app/Contents/MacOS/cove".into(),
                    "codex-notify".into()
                ],
                "{}"
            )
            .is_err()
        );
    }

    #[test]
    fn notification_preserves_identity_without_importing_message_content() {
        let event = completion(r#"{"type":"agent-turn-complete","thread-id":"abc-123","turn-id":"turn-2","cwd":"/code/cove","last-assistant-message":"PRIVATE","input-messages":["SECRET"]}"#, 100).unwrap();
        assert_eq!(event.conversation_id, "abc-123");
        assert_eq!(event.project, "cove");
        let serialized = serde_json::to_string(&event).unwrap();
        assert!(!serialized.contains("PRIVATE"));
        assert!(!serialized.contains("SECRET"));
        assert!(
            completion(
                r#"{"type":"agent-turn-complete","thread-id":"bad/id","turn-id":"t"}"#,
                100
            )
            .is_err()
        );
    }
}
