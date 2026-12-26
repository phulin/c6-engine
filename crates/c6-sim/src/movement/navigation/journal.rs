//! A reusable query may skip any number of commands, switch observers or
//! cross a checkpoint restore. A cursor is valid only in its original history.
use super::*;
use std::sync::Arc;

const WINDOW: usize = 1024;

#[derive(Debug, Default)]
pub(crate) struct TerrainJournal {
    history: Arc<()>,
    end: u64,
    changes: Vec<(PlayerId, PlotId)>,
}

impl Clone for TerrainJournal {
    fn clone(&self) -> Self {
        // A fork can reach the same sequence number via entirely different edits.
        Self::default()
    }
}

#[derive(Clone, Debug)]
pub(super) struct Cursor {
    history: Arc<()>,
    actor: PlayerId,
    next: u64,
}

impl TerrainJournal {
    pub(crate) fn record(&mut self, delta: Delta) {
        match delta {
            Delta::PlotChanged { plot }
            | Delta::DistrictChanged { plot, .. }
            | Delta::CityFounded { plot, .. }
            | Delta::CityRemoved { plot, .. }
            | Delta::CityOwnerChanged { plot, .. } => self.changed(PlayerId::NONE, plot),
            Delta::MapSurveyed { .. } => *self = Self::default(),
            _ => {}
        }
    }

    pub(crate) fn changed(&mut self, observer: PlayerId, plot: PlotId) {
        if self.end == u64::MAX {
            *self = Self::default();
        }
        if self.changes.len() < WINDOW {
            self.changes.push((observer, plot));
        } else {
            self.changes[self.end as usize % WINDOW] = (observer, plot);
        }
        self.end += 1;
    }

    pub(super) fn since(
        &self,
        cursor: &mut Option<Cursor>,
        actor: PlayerId,
        out: &mut Vec<PlotId>,
    ) -> bool {
        out.clear();
        if let Some(c) = cursor
            && Arc::ptr_eq(&self.history, &c.history)
            && c.actor == actor
            && self.end - c.next <= WINDOW as u64
        {
            for seq in c.next..self.end {
                let (viewer, plot) = self.changes[seq as usize % WINDOW];
                if viewer.is_none() || viewer == actor {
                    out.push(plot);
                }
            }
            c.next = self.end;
            true
        } else {
            *cursor = Some(Cursor {
                history: self.history.clone(),
                actor,
                next: self.end,
            });
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn journal_requires_the_same_history_observer_and_retained_window() {
        let mut journal = TerrainJournal::default();
        let mut cursor = None;
        let mut out = Vec::new();
        let a = PlayerId::new(0);
        let b = PlayerId::new(1);
        let p = PlotId::new(3);
        assert!(!journal.since(&mut cursor, a, &mut out));
        journal.changed(b, PlotId::new(4));
        journal.changed(a, p);
        journal.record(Delta::PlotChanged { plot: p });
        assert!(journal.since(&mut cursor, a, &mut out));
        assert_eq!(out, [p, p]);
        assert!(!journal.since(&mut cursor, b, &mut out));
        for _ in 0..WINDOW {
            journal.changed(b, p);
        }
        assert!(journal.since(&mut cursor, b, &mut out));
        assert_eq!(out.len(), WINDOW);
        for _ in 0..=WINDOW {
            journal.changed(a, p);
        }
        assert!(!journal.since(&mut cursor, b, &mut out));
        assert!(!journal.clone().since(&mut cursor, b, &mut out));
    }
}
