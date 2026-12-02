use crate::{
    Result,
    domain::ticket::{Event, Execution, Harness, Ticket},
};

#[derive(Clone, Copy)]
pub enum Action {
    Done,
    Pause,
    Later,
}

pub trait TicketStore {
    fn ingest(&mut self, event: &Event) -> Result<bool>;
    fn tickets(&self) -> Result<Vec<Ticket>>;
    fn update(&mut self, number: i64, action: Action) -> Result<()>;
    fn disconnect(&mut self, harness: Option<Harness>) -> Result<()>;
    fn reconcile(
        &mut self,
        harness: Harness,
        conversation: &str,
        execution: Execution,
    ) -> Result<()>;
    fn remove_all(&mut self) -> Result<()>;
}

pub fn ingest(store: &mut dyn TicketStore, event: &Event, now: u64) -> Result<bool> {
    event.validate(now).map_err(std::io::Error::other)?;
    store.ingest(event)
}
