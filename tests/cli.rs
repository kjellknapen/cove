use std::{
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
};

fn private_directory() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    directory
}

fn run(directory: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_cove"))
        .env("COVE_DATA_DIR", directory)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    child.stdin.take();
    child.wait_with_output().unwrap()
}

#[test]
fn codex_hook_is_durable_deduplicated_and_keeps_transcripts_out_of_storage() {
    let directory = private_directory();
    let payload = r#"{"type":"agent-turn-complete","thread-id":"thread-1","turn-id":"turn-1","cwd":"/code/cove","last-assistant-message":"PRIVATE","input-messages":["SECRET"]}"#;
    for _ in 0..2 {
        assert!(
            run(directory.path(), &["codex-notify", payload], None)
                .status
                .success()
        );
    }
    let output = run(directory.path(), &["list"], None);
    assert!(output.status.success());
    let tickets: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(tickets.as_array().unwrap().len(), 1);
    assert_eq!(tickets[0]["column"], "review");
    let database = std::fs::read(directory.path().join("board.sqlite")).unwrap();
    assert!(!database.windows(7).any(|chunk| chunk == b"PRIVATE"));
    assert!(!database.windows(6).any(|chunk| chunk == b"SECRET"));
}

#[test]
fn normalized_events_validate_the_boundary_and_survive_process_restart() {
    let directory = private_directory();
    let at = cove::infrastructure::paths::now() - 10;
    let mut event = serde_json::json!({"integration":"cairn","conversation_id":"thread-1","event_id":"start-1","turn_id":"turn-1","kind":"started","occurred_at":at,"sequence":1,"title":"Build Cove","project":"cove","reason":"","origin_id":"host-chat-1"});
    assert!(
        run(directory.path(), &["event"], Some(&event.to_string()))
            .status
            .success()
    );
    event["kind"] = "completed".into();
    event["event_id"] = "complete-1".into();
    event["sequence"] = 2.into();
    event["occurred_at"] = (at + 1).into();
    assert!(
        run(directory.path(), &["event"], Some(&event.to_string()))
            .status
            .success()
    );
    let output = run(directory.path(), &["list"], None);
    let tickets: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(tickets[0]["column"], "review");
    event["origin_id"] = "https://untrusted.example/".into();
    event["event_id"] = "unsafe-1".into();
    assert!(
        !run(directory.path(), &["event"], Some(&event.to_string()))
            .status
            .success()
    );
}

#[test]
fn forwarding_preserves_the_original_payload_even_when_cove_rejects_it() {
    let directory = private_directory();
    let script = directory.path().join("capture.sh");
    let output = directory.path().join("forwarded.json");
    std::fs::write(&script, "printf '%s' \"$2\" > \"$1\"\n").unwrap();
    let valid = r#"{"type":"agent-turn-complete","thread-id":"thread-1","turn-id":"turn-1","cwd":"/code/cove","last-assistant-message":"Literal $(command), quotes and spaces"}"#;
    for (payload, success) in [(valid, true), ("not a Cove event", false)] {
        let result = run(
            directory.path(),
            &[
                "codex-notify",
                "--forward",
                "/bin/sh",
                script.to_str().unwrap(),
                output.to_str().unwrap(),
                payload,
            ],
            None,
        );
        assert_eq!(
            result.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(std::fs::read_to_string(&output).unwrap(), payload);
    }
}

#[test]
fn claude_lifecycle_replays_reopens_and_stays_separate_from_other_harnesses() {
    use cove::application::board::{Action, TicketStore};
    use cove::infrastructure::sqlite::SqliteStore;
    let directory = private_directory();
    let hook = |name: &str, prompt: Option<&str>| {
        let payload = serde_json::json!({"session_id":"shared-session-1","prompt_id":prompt,"cwd":"/code/cove","hook_event_name":name,"prompt":"SECRET","last_assistant_message":"PRIVATE","transcript_path":"/never/read/this"}).to_string();
        let result = run(directory.path(), &["claude-hook"], Some(&payload));
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(result.stdout.is_empty());
    };
    let tickets = || -> serde_json::Value {
        serde_json::from_slice(&run(directory.path(), &["list"], None).stdout).unwrap()
    };
    hook("SessionStart", None);
    hook("UserPromptSubmit", Some("prompt-1"));
    assert_eq!(tickets()[0]["column"], "working");
    hook("Stop", Some("prompt-1"));
    let first = tickets();
    assert_eq!(first[0]["column"], "review");
    let attention = first[0]["attention_at"].clone();
    hook("Stop", Some("prompt-1"));
    assert_eq!(tickets()[0]["attention_at"], attention);
    {
        let mut store = SqliteStore::open(&directory.path().join("board.sqlite")).unwrap();
        store
            .update(first[0]["number"].as_i64().unwrap(), Action::Done)
            .unwrap();
    }
    hook("Stop", Some("prompt-1"));
    assert_eq!(tickets()[0]["column"], "done");
    hook("UserPromptSubmit", Some("prompt-2"));
    hook("Stop", Some("prompt-1"));
    assert_eq!(tickets()[0]["column"], "working");
    hook("StopFailure", Some("prompt-2"));
    assert_eq!(tickets()[0]["column"], "paused");
    assert_eq!(tickets()[0]["execution"], "interrupted");
    hook("SessionEnd", None);
    assert_eq!(tickets()[0]["column"], "paused");
    assert_eq!(tickets()[0]["execution"], "unknown");
    let codex = r#"{"type":"agent-turn-complete","thread-id":"shared-session-1","turn-id":"codex-turn-1","cwd":"/code/cove"}"#;
    assert!(
        run(directory.path(), &["codex-notify", codex], None)
            .status
            .success()
    );
    let at = cove::infrastructure::paths::now();
    let cairn = serde_json::json!({"integration":"cairn","conversation_id":"shared-session-1","event_id":"cairn-start-1","turn_id":"cairn-turn-1","kind":"started","occurred_at":at,"sequence":1,"title":"Cairn session","project":"cove","reason":""});
    assert!(
        run(directory.path(), &["event"], Some(&cairn.to_string()))
            .status
            .success()
    );
    let all = tickets();
    assert_eq!(all.as_array().unwrap().len(), 3);
    assert!(
        all.as_array()
            .unwrap()
            .iter()
            .any(|ticket| ticket["integration"] == "claude_code")
    );
    let database = std::fs::read(directory.path().join("board.sqlite")).unwrap();
    assert!(!database.windows(7).any(|chunk| chunk == b"PRIVATE"));
    assert!(!database.windows(6).any(|chunk| chunk == b"SECRET"));
}
