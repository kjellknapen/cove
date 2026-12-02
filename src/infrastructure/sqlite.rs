use crate::{
    Result,
    application::board::{Action, TicketStore},
    domain::ticket::{Event, Execution, Harness, Ticket},
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{path::Path, time::Duration};

pub struct SqliteStore {
    connection: Connection,
}

impl SqliteStore {
    pub fn open(path: &Path) -> Result<Self> {
        super::paths::private_file(path)?;
        Self::from_connection(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(connection: Connection) -> Result<Self> {
        connection.busy_timeout(Duration::from_secs(3))?;
        connection.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS tickets (number INTEGER PRIMARY KEY AUTOINCREMENT, integration TEXT NOT NULL, conversation TEXT NOT NULL, data TEXT NOT NULL, UNIQUE(integration,conversation));
            CREATE TABLE IF NOT EXISTS events (number INTEGER PRIMARY KEY, integration TEXT NOT NULL, identity TEXT NOT NULL, UNIQUE(integration,identity));")?;
        Ok(Self { connection })
    }
}

impl TicketStore for SqliteStore {
    fn ingest(&mut self, event: &Event) -> Result<bool> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let integration = serde_json::to_string(&event.integration)?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO events(integration,identity) VALUES (?1,?2)",
            params![integration, event.event_id],
        )?;
        if inserted == 0 {
            return Ok(false);
        }
        let existing: Option<(i64, String)> = tx
            .query_row(
                "SELECT number,data FROM tickets WHERE integration=?1 AND conversation=?2",
                params![integration, event.conversation_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (mut ticket, attention) = match existing {
            Some((number, data)) => {
                let mut ticket: Ticket = serde_json::from_str(&data)?;
                ticket.number = number;
                let attention = ticket.apply(event);
                (ticket, attention)
            }
            None => {
                let ticket = Ticket::from_event(event);
                let attention = ticket.notification();
                (ticket, attention)
            }
        };
        if ticket.number == 0 {
            tx.execute(
                "INSERT INTO tickets(integration,conversation,data) VALUES (?1,?2,?3)",
                params![
                    integration,
                    event.conversation_id,
                    serde_json::to_string(&ticket)?
                ],
            )?;
            ticket.number = tx.last_insert_rowid();
        }
        tx.execute(
            "UPDATE tickets SET data=?1 WHERE number=?2",
            params![serde_json::to_string(&ticket)?, ticket.number],
        )?;
        tx.execute(
            "DELETE FROM events WHERE number <= (SELECT COALESCE(MAX(number),0)-10000 FROM events)",
            [],
        )?;
        tx.commit()?;
        Ok(attention)
    }

    fn tickets(&self) -> Result<Vec<Ticket>> {
        let mut statement = self
            .connection
            .prepare("SELECT number,data FROM tickets ORDER BY number DESC")?;
        let values =
            statement.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        values
            .map(|row| {
                let (number, data) = row?;
                let mut ticket: Ticket = serde_json::from_str(&data)?;
                ticket.number = number;
                Ok(ticket)
            })
            .collect()
    }

    fn update(&mut self, number: i64, action: Action) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let data: String =
            tx.query_row("SELECT data FROM tickets WHERE number=?1", [number], |r| {
                r.get(0)
            })?;
        let mut ticket: Ticket = serde_json::from_str(&data)?;
        match action {
            Action::Done => ticket.mark_done(),
            Action::Pause => ticket.pause(),
            Action::Later => ticket.later(),
        }
        tx.execute(
            "UPDATE tickets SET data=?1 WHERE number=?2",
            params![serde_json::to_string(&ticket)?, number],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn disconnect(&mut self, harness: Option<Harness>) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let values: Vec<(i64, String)> = tx
            .prepare("SELECT number,data FROM tickets")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        for (number, data) in values {
            let mut ticket: Ticket = serde_json::from_str(&data)?;
            if harness.is_none_or(|h| ticket.integration() == h) {
                ticket.disconnect();
                tx.execute(
                    "UPDATE tickets SET data=?1 WHERE number=?2",
                    params![serde_json::to_string(&ticket)?, number],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn remove_all(&mut self) -> Result<()> {
        self.connection.execute_batch("PRAGMA secure_delete=ON; BEGIN IMMEDIATE; DELETE FROM tickets; DELETE FROM events; COMMIT; VACUUM;")?;
        Ok(())
    }

    fn reconcile(
        &mut self,
        harness: Harness,
        conversation: &str,
        execution: Execution,
    ) -> Result<()> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let row: Option<(i64, String)> = tx
            .query_row(
                "SELECT number,data FROM tickets WHERE integration=?1 AND conversation=?2",
                params![serde_json::to_string(&harness)?, conversation],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((number, data)) = row {
            let mut ticket: Ticket = serde_json::from_str(&data)?;
            ticket.reconcile_execution(execution);
            tx.execute(
                "UPDATE tickets SET data=?1 WHERE number=?2",
                params![serde_json::to_string(&ticket)?, number],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        application::board::ingest,
        domain::ticket::{Column, EventKind, Execution},
    };

    fn event(harness: Harness, kind: EventKind, at: u64) -> Event {
        Event {
            integration: harness,
            conversation_id: "same-id".into(),
            event_id: format!("e-{at}"),
            turn_id: "turn-1".into(),
            kind,
            occurred_at: at,
            sequence: Some(at),
            title: "Build Cove".into(),
            project: "cove".into(),
            reason: String::new(),
            origin_id: None,
        }
    }

    #[test]
    fn restart_replay_cross_harness_identity_and_manual_done_are_durable() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("board.sqlite");
        {
            let mut store = SqliteStore::open(&path).unwrap();
            ingest(
                &mut store,
                &event(Harness::Cairn, EventKind::Started, 1),
                10,
            )
            .unwrap();
            assert!(
                ingest(
                    &mut store,
                    &event(Harness::Cairn, EventKind::Completed, 2),
                    10
                )
                .unwrap()
            );
            let number = store.tickets().unwrap()[0].number;
            store.update(number, Action::Done).unwrap();
        }
        let mut store = SqliteStore::open(&path).unwrap();
        assert!(
            !ingest(
                &mut store,
                &event(Harness::Cairn, EventKind::Completed, 2),
                10
            )
            .unwrap()
        );
        assert_eq!(store.tickets().unwrap()[0].column(), Column::Done);
        ingest(
            &mut store,
            &event(Harness::Codex, EventKind::Completed, 2),
            10,
        )
        .unwrap();
        assert_eq!(store.tickets().unwrap().len(), 2);
        store.disconnect(None).unwrap();
        assert!(
            store
                .tickets()
                .unwrap()
                .iter()
                .all(|t| t.execution() == Execution::Unknown)
        );
        ingest(
            &mut store,
            &event(Harness::Cairn, EventKind::Started, 3),
            10,
        )
        .unwrap();
        assert!(
            store
                .tickets()
                .unwrap()
                .iter()
                .any(|t| t.column() == Column::Working)
        );
    }

    #[test]
    fn invalid_event_is_not_persisted() {
        let mut store = SqliteStore::in_memory().unwrap();
        let mut e = event(Harness::Cairn, EventKind::Started, 1);
        e.origin_id = Some("https://evil.example/".into());
        assert!(ingest(&mut store, &e, 10).is_err());
        assert!(store.tickets().unwrap().is_empty());
    }

    #[test]
    fn reconnection_restores_execution_without_repeating_dismissed_attention() {
        let mut store = SqliteStore::in_memory().unwrap();
        let event = event(Harness::Cairn, EventKind::Completed, 1);
        ingest(&mut store, &event, 10).unwrap();
        let number = store.tickets().unwrap()[0].number;
        store.update(number, Action::Later).unwrap();
        store.disconnect(Some(Harness::Cairn)).unwrap();
        assert!(!ingest(&mut store, &event, 10).unwrap());
        store
            .reconcile(Harness::Cairn, "same-id", Execution::Idle)
            .unwrap();
        let ticket = store.tickets().unwrap().remove(0);
        assert_eq!(ticket.column(), Column::Review);
        assert_eq!(ticket.execution(), Execution::Idle);
        assert!(!ticket.notification());
    }
}
