use crate::domain::ticket::{Column, Ticket};
use std::time::{Duration, Instant};

const NOTIFICATION_DURATION: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum IslandMode {
    #[default]
    Hidden,
    Compact,
    Notification(i64),
    Expanded,
}

#[derive(Default)]
pub(super) struct Island {
    signature: Vec<(i64, u64)>,
    notification: Option<(i64, u64, Instant)>,
    suppressed: bool,
}

impl Island {
    pub fn dismiss(&mut self) {
        self.suppressed = true;
        self.notification = None;
    }

    pub fn update(
        &mut self,
        tickets: &[&Ticket],
        forced: bool,
        enabled: bool,
        now: Instant,
    ) -> IslandMode {
        let newest = tickets
            .iter()
            .filter(|t| !self.signature.contains(&(t.number, t.attention_at())))
            .min_by_key(|t| {
                (
                    t.column() != Column::NeedsYou,
                    std::cmp::Reverse(t.attention_at()),
                )
            });
        if let Some(ticket) = newest {
            self.suppressed = false;
            self.notification = enabled.then_some((ticket.number, ticket.attention_at(), now));
        }
        self.signature = tickets
            .iter()
            .map(|t| (t.number, t.attention_at()))
            .collect();
        if forced || !enabled {
            self.notification = None;
        }
        if forced {
            return IslandMode::Expanded;
        }
        if !enabled || self.suppressed {
            return IslandMode::Hidden;
        }
        if let Some((number, at, started)) = self.notification {
            if now.duration_since(started) < NOTIFICATION_DURATION
                && self.signature.contains(&(number, at))
            {
                return IslandMode::Notification(number);
            }
            self.notification = None;
        }
        if tickets.iter().any(|t| t.column() == Column::NeedsYou) {
            IslandMode::Compact
        } else {
            IslandMode::Hidden
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ticket::{Event, EventKind, Harness};

    fn ticket(number: i64, kind: EventKind, at: u64) -> Ticket {
        let mut ticket = Ticket::from_event(&Event {
            integration: Harness::Cairn,
            conversation_id: format!("chat-{number}"),
            event_id: format!("event-{at}"),
            turn_id: "turn-1".into(),
            kind,
            occurred_at: at,
            sequence: Some(at),
            title: "Build Cove".into(),
            project: "cove".into(),
            reason: "Input requested".into(),
            origin_id: None,
        });
        ticket.number = number;
        ticket
    }

    #[test]
    fn completion_disappears_without_dismissing_the_ticket() {
        let mut island = Island::default();
        let ticket = ticket(1, EventKind::Completed, 1);
        let now = Instant::now();
        assert_eq!(
            island.update(&[&ticket], false, true, now),
            IslandMode::Notification(1)
        );
        assert_eq!(
            island.update(&[&ticket], false, true, now + Duration::from_secs(3)),
            IslandMode::Notification(1)
        );
        assert_eq!(
            island.update(&[&ticket], false, true, now + NOTIFICATION_DURATION),
            IslandMode::Hidden
        );
        assert_eq!(
            island.update(&[&ticket], false, true, now + Duration::from_secs(10)),
            IslandMode::Hidden
        );
        assert!(ticket.notification());
        assert_eq!(ticket.column(), Column::Review);
    }

    #[test]
    fn input_collapses_and_clears_when_resolved() {
        let mut island = Island::default();
        let ticket = ticket(1, EventKind::NeedsInput, 1);
        let now = Instant::now();
        assert_eq!(
            island.update(&[&ticket], false, true, now),
            IslandMode::Notification(1)
        );
        assert_eq!(
            island.update(&[&ticket], false, true, now + NOTIFICATION_DURATION),
            IslandMode::Compact
        );
        assert_eq!(
            island.update(&[], false, true, now + NOTIFICATION_DURATION),
            IslandMode::Hidden
        );
    }

    #[test]
    fn only_new_attention_restarts_the_timer_and_input_has_priority() {
        let mut island = Island::default();
        let input = ticket(1, EventKind::NeedsInput, 1);
        let review = ticket(2, EventKind::Completed, 2);
        let now = Instant::now();
        assert_eq!(
            island.update(&[&review, &input], false, true, now),
            IslandMode::Notification(1)
        );
        assert_eq!(
            island.update(&[&input], false, true, now + NOTIFICATION_DURATION),
            IslandMode::Compact
        );
        let review = ticket(2, EventKind::Completed, 3);
        assert_eq!(
            island.update(&[&input, &review], false, true, now + NOTIFICATION_DURATION),
            IslandMode::Notification(2)
        );
        assert_eq!(
            island.update(
                &[&input, &review],
                false,
                true,
                now + NOTIFICATION_DURATION * 2
            ),
            IslandMode::Compact
        );
    }

    #[test]
    fn hide_manual_preview_and_disabled_notifications() {
        let mut island = Island::default();
        let input = ticket(1, EventKind::NeedsInput, 1);
        let now = Instant::now();
        island.update(&[&input], false, true, now);
        island.dismiss();
        assert_eq!(
            island.update(&[&input], false, true, now),
            IslandMode::Hidden
        );
        assert_eq!(
            island.update(&[&input], true, false, now),
            IslandMode::Expanded
        );
        assert_eq!(
            island.update(&[&input], false, false, now),
            IslandMode::Hidden
        );
        let input = ticket(1, EventKind::NeedsInput, 2);
        assert_eq!(
            island.update(&[&input], false, false, now),
            IslandMode::Hidden
        );
        assert_eq!(
            island.update(&[&input], false, true, now),
            IslandMode::Compact
        );
        let input = ticket(1, EventKind::NeedsInput, 3);
        assert_eq!(
            island.update(&[&input], false, true, now),
            IslandMode::Notification(1)
        );
        assert_eq!(island.update(&[], true, false, now), IslandMode::Expanded);
    }
}
