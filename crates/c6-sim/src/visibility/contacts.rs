//! XP2 calls ViewPlotContents on a transition into sight, then UnitMoved
//! after the moving unit's footprint. A rebuild alone triggers neither.
use super::*;
use crate::progression::ages::exploration::Discovery;

use crate::state::espionage::{Spy, post_plot};

// Index by city because the district selected by a mission can change
// without the agent receiving a new assignment.
#[derive(Clone, Debug, Default)]
pub(crate) struct Index {
    pub(crate) observers: Vec<BitMask64>,
    stationed: Vec<Vec<(u64, PlayerId, u16)>>,
}

impl Index {
    pub(super) fn hydrate(&mut self, s: &GameState) {
        self.observers = vec![BitMask64::EMPTY; s.board().plot_count()];
        self.stationed.clear();
        for (id, p) in s.players().iter() {
            for i in p.visible.iter_ones() {
                self.observers[i].insert(id.index());
            }
            for (slot, spy) in p.spies_in_slot_order() {
                self.place(id, slot, None, Some(*spy));
            }
        }
    }

    pub(crate) fn visible(&mut self, viewer: PlayerId, plot: PlotId, visible: bool) {
        if let Some(mask) = self.observers.get_mut(plot.index()) {
            if visible {
                mask.insert(viewer.index());
            } else {
                mask.remove(viewer.index());
            }
        }
    }

    pub(crate) fn place(&mut self, owner: PlayerId, slot: u16, old: Option<Spy>, new: Option<Spy>) {
        let site = |spy: Spy| {
            spy.on_map()
                .then_some((spy.station?.city.into_option()?.index(), spy.arrival))
        };
        if let Some((i, _)) = old.and_then(site)
            && let Some(row) = self.stationed.get_mut(i)
        {
            row.retain(|&(_, id, n)| (id, n) != (owner, slot));
        }
        if let Some((i, arrival)) = new.and_then(site) {
            if i >= self.stationed.len() {
                self.stationed.resize_with(i + 1, Vec::new);
            }
            let row = &mut self.stationed[i];
            let at = row.partition_point(|entry| entry.0 <= arrival);
            row.insert(at, (arrival, owner, slot));
        }
    }
}

// ViewPlotContents visits each grid in creation order, then each unit in
// insertion order. The spatial index already provides the latter.
pub(super) fn unit_contacts(
    s: &GameState,
    index: &Index,
    plot: PlotId,
    mut meet: impl FnMut(PlayerId),
) {
    if s.has_any_unit(plot) {
        for layer in s.unit_layers() {
            for id in s.units_at(plot) {
                let u = s.units().get(id).unwrap();
                if s.rules().unit(u.kind).layer_mask() == layer {
                    meet(u.owner);
                }
            }
        }
    }
    // ViewPlotContents also visits the spy layer. Team visibility hides
    // the agent, but the encounter still introduces the two players.
    let Some(district) = s
        .board()
        .district(plot)
        .and_then(|id| s.districts().get(id))
    else {
        return;
    };
    if index.observers.is_empty() {
        // Detached scenario edits do not maintain live indexes.
        let mut agents = Vec::new();
        for (owner, player) in s.players().iter() {
            for (_, spy) in player.spies_in_slot_order() {
                if spy.on_map()
                    && spy
                        .station
                        .and_then(|at| crate::state::espionage::post_plot(s, at))
                        == Some(plot)
                {
                    agents.push((spy.arrival, owner));
                }
            }
        }
        agents.sort_unstable_by_key(|a| a.0);
        for (_, owner) in agents {
            meet(owner);
        }
    } else if let Some(agents) = index.stationed.get(district.city.index()) {
        for &(_, owner, slot) in agents {
            let player = s.players().get(owner).unwrap();
            if player.espionage.spies[slot as usize]
                .and_then(|spy| spy.station)
                .and_then(|at| post_plot(s, at))
                == Some(plot)
            {
                meet(owner);
            }
        }
    }
}

/// Territory can introduce its owner before the unit stack is inspected.
/// Map grants have no revealing source for the human discovery test.
pub(super) fn view_plot(
    w: &mut WorldMut<'_>,
    viewer: PlayerId,
    plot: PlotId,
    source: Option<PlotId>,
    visible: bool,
) {
    let mut known = w.state().diplomacy().met_mask(viewer);
    known.insert(viewer.index());
    if known.count() as usize == w.players().slot_count() {
        return;
    }
    let meet = |w: &mut WorldMut<'_>, id: PlayerId, unit: bool| {
        if id == viewer || w.state().diplomacy().has_met(viewer, id) {
            return;
        }
        let Some(owner) = w.players().get(id).filter(|p| p.alive) else {
            return;
        };
        if owner.human_difficulty.is_some() {
            if source.is_some_and(|p| !owner.discovered.contains(p.index())) {
                return;
            }
            crate::diplomacy::meetings::contact(
                w,
                id,
                viewer,
                if unit { source.unwrap_or(plot) } else { plot },
            );
        } else {
            crate::diplomacy::meetings::contact(w, viewer, id, plot);
        }
    };
    if let Some(owner) = w.board().owner(plot) {
        meet(w, owner, false);
    }
    if visible {
        let mut owners = Vec::new();
        unit_contacts(w.state(), &w.runtime().contacts, plot, |id| {
            if id != viewer && !w.state().diplomacy().has_met(viewer, id) {
                owners.push(id);
            }
        });
        for id in owners {
            meet(w, id, true);
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct View {
    donor: PlayerId,
    source: PlotId,
    plot: PlotId,
    order: usize,
    discovery: Option<Discovery>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Observation {
    Meet(PlayerId, PlayerId, PlotId),
    Discover(PlayerId, Discovery),
}

impl Observation {
    pub(super) fn apply(self, w: &mut WorldMut<'_>) {
        match self {
            Self::Meet(a, b, plot) => crate::diplomacy::meetings::contact(w, a, b, plot),
            Self::Discover(actor, discovery) => discovery.apply(w, actor),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Ordered {
    // Source player, sight order, direct before shared.
    order: (usize, usize, bool),
    event: Observation,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Batch {
    views: Vec<View>,
    events: Vec<Ordered>,
}

impl Batch {
    pub(super) fn view(
        &mut self,
        donor: PlayerId,
        source: PlotId,
        i: usize,
        order: usize,
        discovery: Option<Discovery>,
    ) {
        self.views.push(View {
            donor,
            source,
            plot: PlotId::from_index(i),
            order,
            discovery,
        });
    }

    pub(super) fn collect(&mut self, s: &GameState, index: &Index, viewer: PlayerId) {
        let mut known = s.diplomacy().met_mask(viewer);
        known.insert(viewer.index());
        for view in self.views.drain(..) {
            let order = (view.donor.index(), view.order, view.donor != viewer);
            let needs_contact = (known.count() as usize) < s.players().slot_count();
            let mut meet = |id: PlayerId, unit: bool| {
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
                self.events.push(Ordered {
                    order,
                    // ViewUnit uses the revealing source for a human owner.
                    // ViewPlot always uses the actual territory plot.
                    event: Observation::Meet(
                        first,
                        second,
                        if human && unit {
                            view.source
                        } else {
                            view.plot
                        },
                    ),
                });
            };
            // Territory precedes every unit, including concealed units.
            if needs_contact {
                if let Some(owner) = s.board().owner(view.plot) {
                    meet(owner, false);
                }
                unit_contacts(s, index, view.plot, |owner| meet(owner, true));
            }
            if let Some(found) = view.discovery {
                self.events.push(Ordered {
                    order,
                    event: Observation::Discover(viewer, found),
                });
            }
        }
    }

    /// Standalone refreshes have no placement log. Visible computer
    /// units always imply contact, even on an already visible tile.
    pub(super) fn reconcile(&mut self, s: &GameState, targets: BitMask64) {
        for (owner, p) in s.players().iter() {
            if !p.alive || !targets.contains(owner.index()) || p.human_difficulty.is_some() {
                continue;
            }
            for (viewer, other) in s.players().iter() {
                if owner != viewer
                    && other.alive
                    && !s.diplomacy().has_met(owner, viewer)
                    && let Some(plot) = p.units_in_slot_order().find_map(|id| {
                        let u = s.units().get(id)?;
                        other.visible.contains(u.plot.index()).then_some(u.plot)
                    })
                {
                    self.events.push(Ordered {
                        order: (owner.index(), usize::MAX, false),
                        event: Observation::Meet(viewer, owner, plot),
                    });
                }
            }
        }
    }

    pub(super) fn finish(&mut self, w: &mut WorldMut<'_>, targets: BitMask64) {
        self.reconcile(w.state(), targets);
        self.events.sort_by_key(|m| m.order);
        for event in self.events.drain(..) {
            event.event.apply(w);
        }
    }
}

// UnitMoved follows the entire footprint. Only a human observer can make
// this introduction for a human mover.
pub(super) fn arrival(w: &mut WorldMut<'_>, owner: PlayerId, plot: PlotId) {
    if let Some(p) = w.state().players().get(owner).filter(|p| p.alive) {
        let human = p.human_difficulty.is_some();
        crate::world::barbarians::interaction::arrival(w, owner, plot);
        let mut pending = w.runtime().contacts.observers[plot.index()];
        pending.0 &= !w.state().diplomacy().met_mask(owner).0;
        pending.remove(owner.index());
        // A meeting can change shared sight. Re-read later seats after it.
        while !pending.is_empty() {
            let i = pending.0.trailing_zeros() as usize;
            let viewer = PlayerId::from_index(i);
            if w.players()
                .get(viewer)
                .is_some_and(|other| other.alive && (!human || other.human_difficulty.is_some()))
            {
                Observation::Meet(viewer, owner, plot).apply(w);
                pending = w.runtime().contacts.observers[plot.index()];
                pending.0 &= !w.state().diplomacy().met_mask(owner).0;
                pending.remove(owner.index());
            }
            pending.0 &= (u64::MAX << i) << 1;
        }
    }
}
