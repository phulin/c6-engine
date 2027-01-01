//! Only placement footprints that differ from current terrain go in snapshots.
use super::*;
use crate::state::reports::PlacedSight;

#[derive(Clone, Debug, Default)]
pub(crate) struct Footprints {
    pub(super) origins: Vec<masks::Origin>,
    pub(super) units: Vec<Option<Footprint>>,
    pub(super) viewers: Vec<BitMask64>,
    spies: Vec<Vec<Option<Footprint>>>,
}

impl Footprints {
    pub(super) fn spy_slot(&mut self, owner: PlayerId, index: u16) -> &mut Option<Footprint> {
        if self.spies.len() <= owner.index() {
            self.spies.resize_with(owner.index() + 1, Vec::new);
        }
        let row = &mut self.spies[owner.index()];
        if row.len() <= index as usize {
            row.resize(index as usize + 1, None);
        }
        &mut row[index as usize]
    }

    // Roster order followed by stationed spies in local slot order.
    pub(in crate::visibility) fn for_player<'a>(
        &'a self,
        p: &'a Player,
    ) -> impl Iterator<Item = (UnitInstance, &'a Footprint)> {
        let units = p.units.iter().filter_map(|&id| {
            Some((
                UnitInstance::Unit(id),
                self.units.get(id.index())?.as_ref()?,
            ))
        });
        let spies = self
            .spies
            .get(p.id.index())
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(i, f)| Some((UnitInstance::Spy(i as u16), f.as_ref()?)));
        units.chain(spies)
    }

    pub(in crate::visibility) fn rebuild(&mut self, s: &GameState, players: BitMask64) {
        self.units.resize(s.units().slot_count(), None);
        self.viewers
            .resize(s.players().slot_count(), BitMask64::EMPTY);
        self.spies.resize_with(s.players().slot_count(), Vec::new);
        for i in players.iter_ones() {
            let Some(p) = s.players().get(PlayerId::from_index(i)) else {
                continue;
            };
            self.viewers[i] = shares_with(s, p.id);
            for &id in &p.units {
                let slot = &mut self.units[id.index()];
                *slot = None;
                if let Some(unit) = s.units().get(id).filter(|u| u.plot.is_some()) {
                    *slot = Some(restore(
                        s,
                        UnitInstance::Unit(id),
                        Source::resolve(s, unit),
                        &self.origins,
                    ));
                }
            }
            let row = &mut self.spies[i];
            row.clear();
            row.resize(p.espionage.spies.len(), None);
            for (idx, spy) in p.espionage.spies.iter().enumerate() {
                if let Some(agent) = spy.filter(|a| a.on_map())
                    && let Some(at) = agent.station
                    && let Some(plot) = crate::espionage::post_plot(s, at)
                {
                    let src = spy_source(s, p.id, plot);
                    row[idx] = Some(restore(
                        s,
                        UnitInstance::Spy(idx as u16),
                        src,
                        &self.origins,
                    ));
                }
            }
        }
    }
}

fn stored(s: &GameState, key: UnitInstance, source: Source) -> Option<&PlacedSight> {
    s.placed_sight().iter().find(|p| {
        p.owner == source.owner
            && p.member == key
            && p.origin == source.plot
            && p.kind == source.kind
            && p.range == source.range
            && p.through == source.through
    })
}

pub(crate) fn visit_placed(
    s: &GameState,
    key: UnitInstance,
    source: Source,
    mut visit: impl FnMut(usize, bool),
) {
    if let Some(record) = stored(s, key, source) {
        for &(p, d) in record.plots.iter() {
            visit(p.index(), d);
        }
    } else {
        source.visit(s.rules(), s.board(), s.districts(), visit);
    }
}

fn restore(
    s: &GameState,
    key: UnitInstance,
    source: Source,
    origins: &[masks::Origin],
) -> Footprint {
    let plots = if let Some(saved) = stored(s, key, source) {
        Coverage::List(saved.plots.to_vec())
    } else if let Some(at) = origins
        .get(source.plot.index())
        .filter(|_| source.range <= masks::RANGE)
    {
        Coverage::Local(at.sight(s.rules(), source))
    } else {
        let mut plots = Vec::new();
        source.visit(s.rules(), s.board(), s.districts(), |i, d| {
            plots.push((PlotId::from_index(i), d))
        });
        Coverage::List(plots)
    };
    Footprint { source, plots }
}

pub(crate) enum Edit {
    Feature(PlotId),
    Terrain(PlotId),
    District(PlotId),
}

pub(crate) fn preserve(w: &mut WorldMut, edit: Edit) {
    if !w.runtime().is_live() {
        return;
    }
    let (s, rt) = w.split();
    rt.unit_sight.update_origins(s, &edit);
    let mut records = Vec::new();
    for (_, player) in s.players().iter().filter(|(_, p)| p.alive) {
        for (member, f) in rt.unit_sight.for_player(player) {
            let src = f.source;
            let affected = match edit {
                Edit::District(p) => src.plot == p,
                Edit::Feature(p) | Edit::Terrain(p) => {
                    s.board().geometry().distance(src.plot, p) <= src.range
                }
            };
            if !affected {
                if let Some(prior) = stored(s, member, src) {
                    records.push(prior.clone());
                }
                continue;
            }
            if let Coverage::Local(old) = f.plots {
                if rt.unit_sight.mask(s.rules(), src) == Some(old) {
                    continue;
                }
            } else {
                let plots = f.expand(&rt.unit_sight);
                let mut prior = plots.iter();
                let mut same = true;
                src.visit(s.rules(), s.board(), s.districts(), |i, d| {
                    same &= prior.next() == Some(&(PlotId::from_index(i), d));
                });
                if same && prior.next().is_none() {
                    continue;
                }
            }
            records.push(PlacedSight {
                owner: src.owner,
                member,
                origin: src.plot,
                range: src.range,
                through: src.through,
                kind: src.kind,
                plots: f.expand(&rt.unit_sight).into_boxed_slice(),
            });
        }
    }
    if records != s.placed_sight() {
        w.replace_placed_sight(records);
    }
}
