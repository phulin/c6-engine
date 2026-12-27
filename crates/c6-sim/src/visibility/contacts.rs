//! XP2 calls ViewPlotContents on a transition into sight, then UnitMoved
//! after the moving unit's footprint. A rebuild alone triggers neither.
use super::*;
use c6_core::UnitId;

#[derive(Clone, Copy, Debug)]
struct View {
    donor: PlayerId,
    source: PlotId,
    plot: PlotId,
    order: usize,
}

#[derive(Clone, Copy, Debug)]
struct Meeting {
    // Placement sequence, source player, sight order, direct before shared.
    order: (usize, usize, usize, bool),
    first: PlayerId,
    second: PlayerId,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Batch {
    placements: Vec<(UnitId, PlayerId, PlotId)>,
    views: Vec<View>,
    meetings: Vec<Meeting>,
}

impl Batch {
    pub(crate) fn placements(&mut self, deltas: &[Delta]) {
        self.placements.clear();
        for &d in deltas {
            match d {
                Delta::UnitMoved {
                    id,
                    owner,
                    to: plot,
                    ..
                }
                | Delta::UnitSpawned { id, owner, plot } => {
                    self.placements.retain(|&(unit, _, _)| unit != id);
                    self.placements.push((id, owner, plot));
                }
                Delta::UnitRemoved { id, .. } => self.placements.retain(|&(unit, _, _)| unit != id),
                _ => {}
            }
        }
    }

    pub(super) fn view(&mut self, donor: PlayerId, source: PlotId, i: usize, order: usize) {
        self.views.push(View {
            donor,
            source,
            plot: PlotId::from_index(i),
            order,
        });
    }

    pub(super) fn collect(&mut self, s: &GameState, viewer: PlayerId) {
        let mut known = s.diplomacy().met_mask(viewer);
        known.insert(viewer.index());
        let rank = |view: &View| {
            self.placements
                .iter()
                .position(|&(_, owner, plot)| owner == view.donor && plot == view.source)
                .unwrap_or(usize::MAX)
        };
        // Full refresh walks the player's roster. Multiple placements in
        // one action still have the same order as the incremental path.
        if self.placements.len() > 1 {
            self.views.sort_by_key(rank);
        }
        for view in self.views.drain(..) {
            if known.count() as usize == s.players().slot_count() {
                break;
            }
            let mut meet = |id: PlayerId| {
                if known.contains(id.index()) {
                    return;
                }
                let Some(owner) = s.players().get(id).filter(|p| p.alive) else {
                    return;
                };
                let human = owner.human_difficulty.is_some();
                if human && !owner.discovered.contains(view.source.index()) {
                    return;
                }
                known.insert(id.index());
                let (first, second) = if human { (id, viewer) } else { (viewer, id) };
                self.meetings.push(Meeting {
                    order: (
                        rank(&view),
                        view.donor.index(),
                        view.order,
                        view.donor != viewer,
                    ),
                    first,
                    second,
                });
            };
            // Territory precedes every unit, including concealed units.
            if let Some(owner) = s.board().owner(view.plot) {
                meet(owner);
            }
            for (_, unit) in s.units().iter() {
                if unit.plot == view.plot {
                    meet(unit.owner);
                }
            }
        }
    }

    pub(super) fn finish(&mut self, r: &CompiledRules, w: &mut WorldMut<'_>, targets: BitMask64) {
        // A stationary observer can see a new arrival without gaining sight.
        // Only a human observer can make this introduction for a human mover.
        let s = w.state();
        for (owner, p) in s.players().iter() {
            if !p.alive || !targets.contains(owner.index()) {
                continue;
            }
            for (viewer, other) in s.players().iter() {
                if owner == viewer
                    || !other.alive
                    || s.diplomacy().has_met(owner, viewer)
                    || p.human_difficulty.is_some() && other.human_difficulty.is_none()
                {
                    continue;
                }
                let arrival = self
                    .placements
                    .iter()
                    .position(|&(_, id, at)| id == owner && other.visible.contains(at.index()));
                // Standalone full refreshes can also be called without a
                // delta log. Visible computer units always imply contact.
                if arrival.is_some()
                    || p.human_difficulty.is_none()
                        && p.units.iter().any(|&id| {
                            s.units()
                                .get(id)
                                .is_some_and(|u| other.visible.contains(u.plot.index()))
                        })
                {
                    self.meetings.push(Meeting {
                        order: (
                            arrival.unwrap_or(usize::MAX),
                            owner.index(),
                            usize::MAX,
                            false,
                        ),
                        first: viewer,
                        second: owner,
                    });
                }
            }
        }
        self.placements.clear();
        self.meetings.sort_by_key(|m| m.order);
        for meeting in self.meetings.drain(..) {
            crate::progression::boosts::met(r, w, meeting.first, meeting.second);
        }
    }
}
