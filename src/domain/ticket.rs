use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Harness {
    Cairn,
    Codex,
    ClaudeCode,
}

impl Harness {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cairn => "CAIRN",
            Self::Codex => "CODEX",
            Self::ClaudeCode => "CLAUDE CODE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    Working,
    NeedsYou,
    Review,
    Paused,
    Done,
}

impl Column {
    pub const ALL: [Self; 5] = [
        Self::NeedsYou,
        Self::Working,
        Self::Review,
        Self::Paused,
        Self::Done,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Working => "WORKING",
            Self::NeedsYou => "NEEDS YOU",
            Self::Review => "REVIEW",
            Self::Paused => "PAUSED",
            Self::Done => "DONE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Execution {
    Running,
    Idle,
    Interrupted,
    Unknown,
}

impl Execution {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "RUNNING",
            Self::Idle => "IDLE",
            Self::Interrupted => "INTERRUPTED",
            Self::Unknown => "UNKNOWN",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Started,
    ObservedWorking,
    NeedsInput,
    InputResolved,
    Completed,
    Interrupted,
    Disconnected,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub integration: Harness,
    pub conversation_id: String,
    pub event_id: String,
    pub turn_id: String,
    pub kind: EventKind,
    pub occurred_at: u64,
    pub sequence: Option<u64>,
    pub title: String,
    pub project: String,
    pub reason: String,
    pub origin_id: Option<String>,
}

impl Event {
    pub fn validate(&self, now: u64) -> Result<(), &'static str> {
        for id in [&self.conversation_id, &self.event_id, &self.turn_id] {
            if !valid_id(id) {
                return Err(
                    "Identifiers must contain 1–200 ASCII letters, digits, dots, colons, underscores or hyphens",
                );
            }
        }
        if self.origin_id.as_ref().is_some_and(|id| !valid_id(id)) {
            return Err("Invalid origin identifier");
        }
        for (text, max) in [
            (&self.title, 160),
            (&self.project, 160),
            (&self.reason, 240),
        ] {
            if text.len() > max || text.chars().any(char::is_control) {
                return Err("Display metadata is too long or contains control characters");
            }
        }
        if self.title.trim().is_empty()
            || self.occurred_at == 0
            || self.occurred_at > now.saturating_add(60_000)
        {
            return Err("A title and a valid timestamp are required");
        }
        if self.occurred_at > i64::MAX as u64 || self.sequence.is_some_and(|s| s > i64::MAX as u64)
        {
            return Err("Event ordering exceeds the supported range");
        }
        Ok(())
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ticket {
    pub number: i64,
    integration: Harness,
    conversation_id: String,
    turn_id: String,
    column: Column,
    execution: Execution,
    title: String,
    project: String,
    reason: String,
    origin_id: Option<String>,
    occurred_at: u64,
    sequence: Option<u64>,
    pending_input: bool,
    notification: bool,
    #[serde(default)]
    attention_at: u64,
}

impl Ticket {
    pub fn from_event(event: &Event) -> Self {
        let mut ticket = Self {
            number: 0,
            integration: event.integration,
            conversation_id: event.conversation_id.clone(),
            turn_id: event.turn_id.clone(),
            column: Column::Paused,
            execution: Execution::Unknown,
            title: event.title.clone(),
            project: event.project.clone(),
            reason: String::new(),
            origin_id: event.origin_id.clone(),
            occurred_at: 0,
            sequence: None,
            pending_input: false,
            notification: false,
            attention_at: 0,
        };
        ticket.apply(event);
        ticket
    }

    pub fn apply(&mut self, event: &Event) -> bool {
        if event.integration != self.integration || event.conversation_id != self.conversation_id {
            return false;
        }
        let stale = match (event.sequence, self.sequence) {
            (Some(incoming), Some(current)) => incoming <= current,
            _ => event.occurred_at <= self.occurred_at,
        };
        let completion_only = self.integration == Harness::Codex
            && event.kind == EventKind::Completed
            && self.execution != Execution::Running
            && !self.pending_input;
        if stale
            || (event.turn_id != self.turn_id
                && !matches!(
                    event.kind,
                    EventKind::Started | EventKind::ObservedWorking | EventKind::NeedsInput
                )
                && !completion_only
                && self.occurred_at != 0)
        {
            return false;
        }
        self.occurred_at = event.occurred_at;
        self.sequence = event.sequence;
        if self.column == Column::Done && event.kind != EventKind::Started {
            self.execution = match event.kind {
                EventKind::Disconnected => Execution::Unknown,
                EventKind::Completed => Execution::Idle,
                _ => self.execution,
            };
            return false;
        }
        self.title.clone_from(&event.title);
        self.project.clone_from(&event.project);
        self.origin_id.clone_from(&event.origin_id);
        match event.kind {
            EventKind::Started => {
                self.turn_id.clone_from(&event.turn_id);
                self.pending_input = false;
                self.column = Column::Working;
                self.execution = Execution::Running;
                self.notification = false;
                self.reason.clear();
            }
            EventKind::ObservedWorking => {
                if event.turn_id != self.turn_id {
                    self.pending_input = false;
                    self.turn_id.clone_from(&event.turn_id);
                }
                if !self.pending_input {
                    self.column = Column::Working;
                }
                self.execution = Execution::Running;
            }
            EventKind::NeedsInput => {
                self.turn_id.clone_from(&event.turn_id);
                self.pending_input = true;
                self.column = Column::NeedsYou;
                self.execution = Execution::Idle;
                self.reason.clone_from(&event.reason);
            }
            EventKind::InputResolved => {
                self.pending_input = false;
                self.column = Column::Working;
                self.execution = Execution::Running;
                self.notification = false;
                self.reason.clear();
            }
            EventKind::Completed => {
                if completion_only {
                    self.turn_id.clone_from(&event.turn_id);
                }
                self.execution = Execution::Idle;
                if !self.pending_input {
                    self.column = Column::Review;
                    self.reason = "Response ready to review".into();
                }
            }
            EventKind::Interrupted => {
                self.execution = Execution::Interrupted;
                if !self.pending_input {
                    self.column = Column::Paused;
                    self.reason.clone_from(&event.reason);
                    self.notification = false;
                }
            }
            EventKind::Disconnected => self.execution = Execution::Unknown,
        }
        let attention = event.kind == EventKind::NeedsInput
            || (event.kind == EventKind::Completed && !self.pending_input);
        if attention {
            self.notification = true;
            self.attention_at = event.occurred_at;
        }
        attention
    }

    pub fn mark_done(&mut self) {
        self.column = Column::Done;
        self.notification = false;
        self.pending_input = false;
    }

    pub fn pause(&mut self) {
        if !self.pending_input {
            self.column = Column::Paused;
            self.notification = false;
            self.reason = "Tracking paused by you; the harness keeps running".into();
        }
    }

    pub fn later(&mut self) {
        self.notification = false;
    }
    pub fn disconnect(&mut self) {
        self.execution = Execution::Unknown;
    }
    pub fn reconcile_execution(&mut self, execution: Execution) {
        self.execution = execution;
    }
    pub fn integration(&self) -> Harness {
        self.integration
    }
    pub fn conversation_id(&self) -> &str {
        &self.conversation_id
    }
    pub fn column(&self) -> Column {
        self.column
    }
    pub fn execution(&self) -> Execution {
        self.execution
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn project(&self) -> &str {
        &self.project
    }
    pub fn reason(&self) -> &str {
        &self.reason
    }
    pub fn origin_id(&self) -> Option<&str> {
        self.origin_id.as_deref()
    }
    pub fn occurred_at(&self) -> u64 {
        self.occurred_at
    }
    pub fn notification(&self) -> bool {
        self.notification
    }
    pub fn attention_at(&self) -> u64 {
        self.attention_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn event(kind: EventKind, at: u64) -> Event {
        Event {
            integration: Harness::Cairn,
            conversation_id: "chat-1".into(),
            event_id: format!("event-{at}"),
            turn_id: "turn-1".into(),
            kind,
            occurred_at: at,
            sequence: Some(at),
            title: "Build Cove".into(),
            project: "cove".into(),
            reason: "Input requested".into(),
            origin_id: None,
        }
    }

    #[test]
    fn completion_is_review_and_only_a_new_start_reopens_done() {
        let mut ticket = Ticket::from_event(&event(EventKind::Started, 1));
        assert!(ticket.apply(&event(EventKind::Completed, 2)));
        assert_eq!(ticket.column(), Column::Review);
        ticket.mark_done();
        ticket.apply(&event(EventKind::Completed, 3));
        ticket.apply(&event(EventKind::ObservedWorking, 4));
        assert_eq!(ticket.column(), Column::Done);
        ticket.apply(&event(EventKind::Started, 5));
        assert_eq!(ticket.column(), Column::Working);
    }

    #[test]
    fn input_survives_completion_disconnect_and_manual_pause() {
        let mut ticket = Ticket::from_event(&event(EventKind::NeedsInput, 1));
        ticket.apply(&event(EventKind::Completed, 2));
        ticket.apply(&event(EventKind::Disconnected, 3));
        ticket.pause();
        assert_eq!(ticket.column(), Column::NeedsYou);
        assert_eq!(ticket.execution(), Execution::Unknown);
        ticket.apply(&event(EventKind::InputResolved, 4));
        ticket.apply(&event(EventKind::Completed, 5));
        assert_eq!(ticket.column(), Column::Review);
    }

    #[test]
    fn stale_events_and_previous_turn_results_cannot_override_new_work() {
        let mut ticket = Ticket::from_event(&event(EventKind::Started, 3));
        ticket.apply(&event(EventKind::Completed, 2));
        let mut started = event(EventKind::Started, 4);
        started.turn_id = "turn-2".into();
        ticket.apply(&started);
        ticket.apply(&event(EventKind::Completed, 5));
        assert_eq!(ticket.column(), Column::Working);
    }

    #[test]
    fn a_new_completion_only_result_notifies_without_inventing_a_start() {
        let mut first = event(EventKind::Completed, 1);
        first.integration = Harness::Codex;
        let mut ticket = Ticket::from_event(&first);
        ticket.later();
        let mut second = first.clone();
        second.turn_id = "turn-2".into();
        second.sequence = Some(2);
        second.occurred_at = 2;
        assert!(ticket.apply(&second));
        assert_eq!(ticket.column(), Column::Review);
        assert!(ticket.notification());
        ticket.mark_done();
        second.sequence = Some(3);
        second.occurred_at = 3;
        assert!(!ticket.apply(&second));
        assert_eq!(ticket.column(), Column::Done);
    }

    #[test]
    fn rejects_command_like_identifiers_and_unbounded_metadata() {
        let mut e = event(EventKind::Started, 1);
        e.conversation_id = "$(touch /tmp/nope)".into();
        assert!(e.validate(1).is_err());
        e.conversation_id = "session-1".into();
        e.title = "a".repeat(161);
        assert!(e.validate(1).is_err());
        e.title = "valid".into();
        assert!(e.validate(1).is_ok());
    }
}
