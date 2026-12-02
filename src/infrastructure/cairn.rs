use super::{paths::now, settings::Settings, sqlite::SqliteStore};
use crate::{
    Result,
    application::board::{TicketStore, ingest},
    domain::ticket::{Column, Event, EventKind, Execution, Harness, valid_id},
};
use reqwest::blocking::Client;
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Default)]
pub struct AdapterStatus {
    pub connected: bool,
    pub message: String,
}

#[derive(Deserialize)]
struct Discovery {
    pid: u32,
}

#[derive(Deserialize)]
struct Chat {
    id: String,
    workspace: String,
    title: String,
    #[serde(rename = "threadId")]
    thread_id: Option<String>,
}

#[derive(Deserialize)]
struct Workspace {
    id: String,
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Snapshot {
    busy: bool,
    failed: bool,
    recovered: bool,
    outcome: Option<String>,
    question: Option<Question>,
    events: Vec<Notice>,
}

#[derive(Deserialize)]
struct Question {
    id: String,
}

#[derive(Deserialize)]
struct Notice {
    id: u64,
    presentation: Option<Presentation>,
}

#[derive(Deserialize)]
struct Presentation {
    kind: String,
}

struct Observation {
    pid: u32,
    turn: u64,
    kind: EventKind,
}

pub struct CairnAdapter {
    client: Client,
    observed: HashMap<String, Observation>,
}

impl CairnAdapter {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(2))
                .build()?,
            observed: HashMap::new(),
        })
    }

    fn get<T: serde::de::DeserializeOwned>(&self, port: u16, token: &str, path: &str) -> Result<T> {
        let response = self
            .client
            .get(format!("http://127.0.0.1:{port}{path}"))
            .bearer_auth(token)
            .send()?
            .error_for_status()?;
        let mut bytes = Vec::new();
        response.take(3_000_001).read_to_end(&mut bytes)?;
        if bytes.len() > 3_000_000 {
            return Err("Cairn response exceeds 3 MB".into());
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn poll(&mut self, settings: &Settings, store: &mut dyn TicketStore) -> Result<usize> {
        let root = settings
            .cairn_root
            .as_ref()
            .ok_or("Cairn is not connected")?;
        let token = read_token(root)?;
        let discovery: Discovery = self.get(settings.cairn_port, &token, "/api/terminal")?;
        let chats: Vec<Chat> = self.get(settings.cairn_port, &token, "/api/chats")?;
        if chats.len() > 128 {
            return Err("Cairn returned more than 128 active chats".into());
        }
        let workspaces: Vec<Workspace> =
            self.get(settings.cairn_port, &token, "/api/workspaces")?;
        let mut active = HashSet::new();
        let mut failures = 0;
        for chat in &chats {
            if !valid_id(&chat.id) {
                return Err("Invalid Cairn chat identifier".into());
            }
            let Some(thread) = chat.thread_id.as_ref().filter(|id| valid_id(id)) else {
                continue;
            };
            active.insert(thread.clone());
            let snapshot: Snapshot = match self.get(
                settings.cairn_port,
                &token,
                &format!("/api/chats/{}", chat.id),
            ) {
                Ok(snapshot) => snapshot,
                Err(_) => {
                    failures += 1;
                    continue;
                }
            };
            let project = workspaces
                .iter()
                .find(|w| w.id == chat.workspace)
                .map_or(chat.workspace.as_str(), |w| w.name.as_str());
            self.observe(chat, &snapshot, discovery.pid, project, store, now())?;
        }
        if failures > 0 {
            return Err("Some Cairn chats could not be refreshed; activity is unknown".into());
        }
        for ticket in store.tickets()? {
            if ticket.integration() == Harness::Cairn && !active.contains(ticket.conversation_id())
            {
                store.reconcile(Harness::Cairn, ticket.conversation_id(), Execution::Unknown)?;
            }
        }
        self.observed.retain(|id, _| active.contains(id));
        Ok(active.len())
    }
    fn observe(
        &mut self,
        chat: &Chat,
        snapshot: &Snapshot,
        pid: u32,
        project: &str,
        store: &mut dyn TicketStore,
        observed_at: u64,
    ) -> Result<()> {
        let thread = chat
            .thread_id
            .as_ref()
            .filter(|id| valid_id(id))
            .ok_or("Invalid Cairn thread identifier")?;
        if snapshot.events.len() > 2000 {
            return Err("Cairn event count exceeds its contract".into());
        }
        let marker = snapshot
            .events
            .iter()
            .rev()
            .find(|e| e.presentation.as_ref().is_some_and(|p| p.kind == "turn"))
            .map_or(0, |e| e.id);
        let previous = self.observed.get(thread);
        let kind = snapshot_kind(snapshot, previous, pid, marker);
        let Some(kind) = kind else {
            return Ok(());
        };
        let state_id = if let Some(question) = &snapshot.question {
            question.id.as_str()
        } else {
            "state"
        };
        if !valid_id(state_id) {
            return Err("Invalid Cairn question identifier".into());
        }
        let turn_id = format!("{}-{marker}", pid);
        let event_id = format!("{}:{}:{marker}:{kind:?}:{state_id}", pid, chat.id);
        let mut event = Event {
            integration: Harness::Cairn,
            conversation_id: thread.clone(),
            event_id,
            turn_id: turn_id.clone(),
            kind,
            occurred_at: observed_at,
            sequence: None,
            title: display_text(&chat.title, 160),
            project: display_text(project, 160),
            reason: match kind {
                EventKind::NeedsInput => "A decision is waiting in Cairn",
                EventKind::Interrupted => "Turn interrupted or failed; inspect Cairn",
                _ => "",
            }
            .into(),
            origin_id: Some(chat.id.clone()),
        };
        if kind != EventKind::Started && previous.is_some_and(|p| p.pid == pid && marker > p.turn) {
            let mut started = event.clone();
            started.kind = EventKind::Started;
            started.event_id = format!("{}:{}:{marker}:Started:state", pid, chat.id);
            ingest(store, &started, now())?;
            event.occurred_at += 1;
        }
        let pending = store.tickets()?.iter().any(|t| {
            t.integration() == Harness::Cairn
                && t.conversation_id() == thread
                && t.column() == Column::NeedsYou
        });
        if pending
            && snapshot.question.is_none()
            && matches!(kind, EventKind::Completed | EventKind::Interrupted)
        {
            let mut resolved = event.clone();
            resolved.kind = EventKind::InputResolved;
            resolved.event_id.push_str(":resolved");
            ingest(store, &resolved, now())?;
            let mut terminal = event.clone();
            terminal.occurred_at += 1;
            ingest(store, &terminal, now())?;
        } else {
            ingest(store, &event, now())?;
        }
        let execution = match kind {
            EventKind::Started | EventKind::ObservedWorking | EventKind::InputResolved => {
                Execution::Running
            }
            EventKind::NeedsInput | EventKind::Completed => Execution::Idle,
            EventKind::Interrupted => Execution::Interrupted,
            EventKind::Disconnected => Execution::Unknown,
        };
        store.reconcile(Harness::Cairn, thread, execution)?;
        self.observed.insert(
            thread.clone(),
            Observation {
                pid,
                turn: marker,
                kind,
            },
        );
        Ok(())
    }
}

fn snapshot_kind(
    snapshot: &Snapshot,
    previous: Option<&Observation>,
    pid: u32,
    marker: u64,
) -> Option<EventKind> {
    if snapshot.failed || snapshot.recovered {
        return Some(EventKind::Disconnected);
    }
    if snapshot.question.is_some() {
        return Some(EventKind::NeedsInput);
    }
    if snapshot.busy {
        return Some(match previous {
            Some(p) if p.pid == pid && marker > p.turn => EventKind::Started,
            Some(p) if p.pid == pid && p.turn == marker && p.kind == EventKind::NeedsInput => {
                EventKind::InputResolved
            }
            _ => EventKind::ObservedWorking,
        });
    }
    match snapshot.outcome.as_deref() {
        Some("completed") => Some(EventKind::Completed),
        Some("interrupted" | "failed") => Some(EventKind::Interrupted),
        _ => Some(EventKind::Disconnected),
    }
}

fn read_token(root: &Path) -> Result<String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(root.join(".cairn/host-token"))?;
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.permissions().mode() & 0o077 != 0
        || metadata.len() > 128
    {
        return Err("Cairn host token must be a private regular file owned by you".into());
    }
    let mut token = String::new();
    file.take(129).read_to_string(&mut token)?;
    let token = token.trim();
    if token.len() != 43
        || !token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    {
        return Err("Invalid Cairn host token".into());
    }
    Ok(token.into())
}

pub fn display_text(value: &str, max_bytes: usize) -> String {
    let mut text = String::new();
    for ch in value.chars().filter(|c| !c.is_control()) {
        if text.len() + ch.len_utf8() > max_bytes {
            break;
        }
        text.push(ch);
    }
    if text.trim().is_empty() {
        "Untitled".into()
    } else {
        text
    }
}

pub fn start_worker(
    directory: std::path::PathBuf,
    ctx: eframe::egui::Context,
    status: Arc<Mutex<AdapterStatus>>,
    stop: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        let run = || -> Result<()> {
            let mut store = SqliteStore::open(&directory.join("board.sqlite"))?;
            let mut adapter = CairnAdapter::new()?;
            while !stop.load(Ordering::Relaxed) {
                let result = Settings::load(&directory).and_then(|settings| {
                    if settings.cairn_root.is_none() {
                        store.disconnect(Some(Harness::Cairn))?;
                        return Ok(AdapterStatus {
                            connected: false,
                            message: "NOT CONNECTED · choose your Cairn library".into(),
                        });
                    }
                    match adapter.poll(&settings, &mut store) {
                        Ok(count) => Ok(AdapterStatus {
                            connected: true,
                            message: format!("CONNECTED · {count:02} conversations · read only"),
                        }),
                        Err(error) => {
                            store.disconnect(Some(Harness::Cairn))?;
                            Err(error)
                        }
                    }
                });
                *status.lock().unwrap() = result.unwrap_or_else(|_| AdapterStatus {
                    connected: false,
                    message: "UNAVAILABLE · check the host, library path and token".into(),
                });
                ctx.request_repaint();
                for _ in 0..15 {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
            Ok(())
        };
        if run().is_err() {
            *status.lock().unwrap() = AdapterStatus {
                connected: false,
                message: "Could not open local state; restart Cove".into(),
            };
            ctx.request_repaint();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{application::board::Action, domain::ticket::Column};

    #[test]
    fn idle_is_not_completion_and_recovery_is_not_reliable_activity() {
        assert_eq!(
            snapshot_kind(&Snapshot::default(), None, 1, 0),
            Some(EventKind::Disconnected)
        );
        let snapshot = Snapshot {
            busy: true,
            recovered: true,
            ..Default::default()
        };
        assert_eq!(
            snapshot_kind(&snapshot, None, 1, 2),
            Some(EventKind::Disconnected)
        );
        let snapshot = Snapshot {
            outcome: Some("completed".into()),
            ..Default::default()
        };
        assert_eq!(
            snapshot_kind(&snapshot, None, 1, 2),
            Some(EventKind::Completed)
        );
    }

    #[test]
    fn only_a_fresh_observed_turn_can_reopen_completed_work() {
        let snapshot = Snapshot {
            busy: true,
            ..Default::default()
        };
        assert_eq!(
            snapshot_kind(&snapshot, None, 1, 2),
            Some(EventKind::ObservedWorking)
        );
        let previous = Observation {
            pid: 1,
            turn: 1,
            kind: EventKind::Completed,
        };
        assert_eq!(
            snapshot_kind(&snapshot, Some(&previous), 1, 2),
            Some(EventKind::Started)
        );
        assert_eq!(
            snapshot_kind(&snapshot, Some(&previous), 2, 2),
            Some(EventKind::ObservedWorking)
        );
    }

    #[test]
    fn snapshots_cover_fast_turns_pending_input_restart_and_replay() {
        let chat = Chat {
            id: "host-chat-1".into(),
            workspace: "workspace-1".into(),
            title: "Build Cove".into(),
            thread_id: Some("stable-thread-1".into()),
        };
        let snapshot = |marker, busy, outcome: Option<&str>, question: Option<&str>| Snapshot {
            busy,
            outcome: outcome.map(String::from),
            question: question.map(|id| Question { id: id.into() }),
            events: vec![Notice {
                id: marker,
                presentation: Some(Presentation {
                    kind: "turn".into(),
                }),
            }],
            ..Default::default()
        };
        let mut adapter = CairnAdapter::new().unwrap();
        let mut store = SqliteStore::in_memory().unwrap();
        adapter
            .observe(
                &chat,
                &snapshot(10, true, None, None),
                1,
                "cove",
                &mut store,
                100,
            )
            .unwrap();
        adapter
            .observe(
                &chat,
                &snapshot(10, false, Some("completed"), None),
                1,
                "cove",
                &mut store,
                200,
            )
            .unwrap();
        let number = store.tickets().unwrap()[0].number;
        store.update(number, Action::Done).unwrap();
        adapter
            .observe(
                &chat,
                &snapshot(20, false, Some("completed"), None),
                1,
                "cove",
                &mut store,
                300,
            )
            .unwrap();
        assert_eq!(store.tickets().unwrap()[0].column(), Column::Review);
        store.update(number, Action::Later).unwrap();
        store.disconnect(Some(Harness::Cairn)).unwrap();
        let mut adapter = CairnAdapter::new().unwrap();
        adapter
            .observe(
                &chat,
                &snapshot(20, false, Some("completed"), None),
                1,
                "cove",
                &mut store,
                400,
            )
            .unwrap();
        let ticket = store.tickets().unwrap().remove(0);
        assert!(!ticket.notification());
        assert_eq!(ticket.execution(), Execution::Idle);
        adapter
            .observe(
                &chat,
                &snapshot(30, true, None, Some("approval-1")),
                1,
                "cove",
                &mut store,
                500,
            )
            .unwrap();
        assert_eq!(store.tickets().unwrap()[0].column(), Column::NeedsYou);
        let mut adapter = CairnAdapter::new().unwrap();
        adapter
            .observe(
                &chat,
                &snapshot(30, false, Some("completed"), None),
                1,
                "cove",
                &mut store,
                600,
            )
            .unwrap();
        let tickets = store.tickets().unwrap();
        assert_eq!(tickets.len(), 1);
        assert_eq!(tickets[0].column(), Column::Review);
        assert_eq!(tickets[0].origin_id(), Some("host-chat-1"));
        assert_eq!(tickets[0].conversation_id(), "stable-thread-1");
    }

    #[test]
    fn protocol_decoding_discards_transcript_and_approval_preview_fields() {
        let snapshot: Snapshot = serde_json::from_str(r#"{"busy":false,"question":{"id":"approval-1","prompt":"SECRET","review":"PRIVATE"},"events":[{"id":1,"type":"delta","text":"TRANSCRIPT"}]}"#).unwrap();
        assert_eq!(snapshot.question.unwrap().id, "approval-1");
        assert_eq!(snapshot.events.len(), 1);
        assert!(snapshot.events[0].presentation.is_none());
    }
}
