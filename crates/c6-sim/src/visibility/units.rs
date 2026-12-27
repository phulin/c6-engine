//! Apply the difference between published and final unit footprints. Remove
//! dead units using the sight they actually contributed before the action.
use super::*;
use c6_core::{UnitId, UnitKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    owner: PlayerId,
    plot: PlotId,
    kind: UnitKind,
    range: u32,
    through: bool,
}

impl Source {
    pub(crate) fn resolve(r: &CompiledRules, s: &GameState, u: &c6_state::Unit) -> Self {
        Self {
            owner: u.owner,
            plot: u.plot,
            kind: u.kind,
            range: sight_range(r, s, u),
            through: through_features(r, s, u),
        }
    }
    pub(crate) fn visit(
        self,
        r: &CompiledRules,
        b: &Board,
        districts: &c6_core::EntityStore<c6_core::DistrictId, c6_state::District>,
        add: impl FnMut(usize, bool),
    ) {
        unit_sight(
            b,
            self.plot,
            self.range,
            elevated(r, b, districts, self.plot),
            self.through,
            r.unit(self.kind),
            add,
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Change {
    id: UnitId,
    before: Option<Source>,
    after: Option<Source>,
    from: BitMask64,
    to: BitMask64,
}

pub(crate) fn plan(
    rules: &CompiledRules,
    state: &GameState,
    rt: &mut SimRuntime,
    targets: BitMask64,
    entries: &[Delta],
) -> bool {
    let changes = &mut rt.scratch.sight_changes;
    changes.clear();
    for &d in entries {
        let (id, spawned) = match d {
            Delta::UnitSpawned { id, .. } => (id, true),
            Delta::UnitRemoved { id, .. } | Delta::UnitMoved { id, .. } => (id, false),
            // Changes that affect blockers or eye height also emit a
            // SightGeometryChanged or SightOriginChanged delta.
            Delta::PlotChanged { .. }
            | Delta::DistrictChanged { .. }
            | Delta::UnitChanged { .. }
            | Delta::OrderChanged { .. }
            | Delta::DiplomaticOpinionChanged { .. }
            | Delta::RaidCooldownChanged { .. }
            | Delta::TribeChanged { .. }
            | Delta::QuestsChanged
            | Delta::ArmyReportsChanged { .. }
            | Delta::TreasuryChanged { .. }
            | Delta::GameplayRngAccessed
            | Delta::IntelligenceChanged
            | Delta::PolicyRngAccessed
            | Delta::MapRngAccessed
            | Delta::PlayerChanged { .. }
            | Delta::CityChanged { .. }
            | Delta::TradeRoutesChanged
            | Delta::TurnChanged
            | Delta::PhaseChanged
            | Delta::CampsChanged => continue,
            _ => return false,
        };
        // Transfers are a removal followed by a spawn, and a displacement can
        // cover several steps. Only the first and final positions contribute.
        if changes.iter().any(|c| c.id == id) {
            continue;
        }
        let before = if spawned {
            None
        } else {
            let Some(&Some(source)) = rt.unit_sight.get(id.index()) else {
                return false;
            };
            Some(source)
        };
        let after = state
            .units()
            .get(id)
            .map(|u| Source::resolve(rules, state, u));
        let observers = |src: Source| recipients(rules, state, BitMask64::bit(src.owner.index()));
        let from = before.map_or(BitMask64::EMPTY, observers);
        let to = if before.map(|s| s.owner) == after.map(|s| s.owner) {
            from
        } else {
            after.map_or(BitMask64::EMPTY, observers)
        };
        changes.push(Change {
            id,
            before,
            after,
            from,
            to,
        });
    }
    if changes.is_empty() {
        return false;
    }
    for i in targets.iter_ones() {
        let id = PlayerId::from_index(i);
        let Some(p) = state.players().get(id) else {
            return false;
        };
        if !p.alive
            || rt
                .sight_paths
                .get(i)
                .is_none_or(|row| row.len() != state.board().plot_count())
        {
            return false;
        }
        for ch in changes.iter() {
            for (mask, src) in [(ch.from, ch.before), (ch.to, ch.after)] {
                if mask.contains(i)
                    && let Some(src) = src
                    && src.owner != id
                    && (p.kind != c6_state::PlayerKind::Major
                        || !state.players().get(src.owner).is_some_and(|p| p.alive))
                {
                    return false;
                }
            }
        }
    }
    true
}

pub(crate) fn publish(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    rt: &mut SimRuntime,
    targets: BitMask64,
) {
    let changes = &rt.scratch.sight_changes;
    rt.unit_sight
        .resize(world.state().units().slot_count(), None);
    for ch in changes {
        rt.unit_sight[ch.id.index()] = ch.after;
    }
    for i in targets.iter_ones() {
        let paths = &mut rt.sight_paths[i];
        let mut order = [0usize; 64];
        let mut discoveries = super::Discoveries::start(world.state(), PlayerId::from_index(i));
        world.update_player_sight(PlayerId::from_index(i), |p, b, districts| {
            // Add the entire batch first so overlaps never lose visibility.
            for ch in changes {
                if ch.to.contains(i)
                    && let Some(src) = ch.after
                {
                    src.visit(rules, b, districts, |i, detected| {
                        order[src.owner.index()] += 1;
                        if detected {
                            paths[i].detected += 1;
                            if paths[i].detected == 1 {
                                p.detection.insert(i);
                            }
                        }
                        paths[i].visible += 1;
                        if paths[i].visible == 1 {
                            rt.scratch.introductions.view(
                                src.owner,
                                src.plot,
                                i,
                                order[src.owner.index()],
                            );
                            p.visible.insert(i);
                            if let Some(found) = &mut discoveries {
                                let plot = PlotId::from_index(i);
                                if src.owner == p.id {
                                    found.unit_sight(b, plot, ch.id, !p.discovered.contains(i));
                                }
                                found.visit(p.discovered, b, i, true);
                            }
                            p.discovered.insert(i);
                            let plot = PlotId::from_index(i);
                            let memory = snapshot(rules, b, districts, Some(p.resources), plot);
                            if p.remembered[i] != memory {
                                rt.terrain.changed(p.id, plot);
                                p.remembered[i] = memory;
                            }
                        }
                    });
                }
            }
            for ch in changes {
                if ch.from.contains(i)
                    && let Some(src) = ch.before
                {
                    src.visit(rules, b, districts, |i, detected| {
                        if detected {
                            paths[i].detected -= 1;
                            if paths[i].detected == 0 {
                                p.detection.remove(i);
                            }
                        }
                        paths[i].visible -= 1;
                        if paths[i].visible == 0 {
                            p.visible.remove(i);
                        }
                    });
                }
            }
        });
        rt.scratch
            .introductions
            .collect(world.state(), PlayerId::from_index(i));
        if let Some(found) = discoveries {
            found.finish(rules, world, PlayerId::from_index(i));
        }
    }
    rt.scratch.introductions.finish(rules, world, targets);
}
