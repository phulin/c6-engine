//! Staging for a military unit entering a visible religious target's tile.
use super::*;
use crate::movement::profile::UnitMoveProfile;

impl SpatialQueries<'_> {
    /// Ranged units need the tile itself. Melee units reserve the parent
    /// of the last step. Reach keeps just one best label for the target,
    /// so recover the other possible parents from that same observed search.
    pub fn occupation_positions(&mut self, unit: UnitId, target: PlotId) -> &[AttackPosition] {
        self.indexed_reach = false;
        self.scratch.positions.clear();
        let Some(u) = self.own(unit) else { return &[] };
        if target.index() >= self.state.board().plot_count()
            || !self
                .state
                .players()
                .get(self.actor)
                .is_some_and(|p| p.visible.contains(target.index()))
            || !self.search_reach(u, 2, None)
        {
            return &[];
        }
        let def = self.state.rules().unit(u.kind);
        if u.plot == target || def.range > 0 {
            if let Some((at, turn, occupant)) = self.preview_position(u, target, true) {
                let delay = u.plot != target
                    && (at.movement.is_zero()
                        || !crate::combat::can_attack_after_moving(
                            self.state.rules(),
                            self.state,
                            u,
                        ));
                if (!at.embarked || def.flags.fights_embarked) && !(turn > 0 && delay) {
                    self.scratch.positions.push(AttackPosition {
                        plot: target,
                        next_turn: turn > 0 || delay,
                        occupant,
                    });
                }
            }
            return &self.scratch.positions;
        }
        let paths = &self.scratch.paths;
        let Some(arrival) = paths.arrival(target) else {
            return &[];
        };
        if arrival.embarked && !def.flags.fights_embarked {
            return &[];
        }
        let Some(parent) = paths.parent_plot(target) else {
            return &[];
        };
        let Some(profile) = UnitMoveProfile::new(self.state.rules(), self.state, u) else {
            return &[];
        };
        let map = self.state.board().geometry();
        for plot in std::iter::once(parent).chain(
            map.in_radius(target, 1)
                .skip(1)
                .map(|(p, _)| p)
                .filter(|&p| p != parent),
        ) {
            let Some((at, turn, occupant)) = self.preview_position(u, plot, true) else {
                continue;
            };
            let next_turn = if plot == parent {
                if plot == u.plot && arrival.turn > 0 {
                    continue;
                }
                arrival.turn > 0
            } else {
                // An alternate stop must have a legal final edge; the
                // best target path could have used an entirely different
                // river crossing, cost, or embarkation state.
                let Some(dir) = map.neighbors_raw(plot).iter().position(|&p| p == target) else {
                    continue;
                };
                let Some(step) = self
                    .terrain()
                    .and_then(|nav| profile.step(nav.edge(plot, target, dir), at.embarked))
                else {
                    continue;
                };
                if step.next_embarked && !def.flags.fights_embarked {
                    continue;
                }
                let exit = if plot == u.plot {
                    MovementPoints::ZERO
                } else {
                    paths
                        .arrival(plot)
                        .or_else(|| paths.transit(plot))
                        .map_or(MovementPoints::ZERO, |a| a.exit_cost)
                };
                // Occupation still requires a step, unlike a melee attack.
                let locked = if plot == u.plot {
                    u.moved_into_zoc
                } else {
                    paths.arrival(plot).is_some_and(|a| a.remaining.is_zero())
                };
                let delay = locked
                    || at.movement.is_zero()
                    || (at.movement < step.cost + exit
                        && (plot != u.plot || u.has_moved || u.movement != u.movement_start));
                if delay && (turn > 0 || plot == u.plot) {
                    continue;
                }
                turn > 0 || delay
            };
            self.scratch.positions.push(AttackPosition {
                plot,
                next_turn,
                occupant,
            });
        }
        // Preserve the preferred route first, then search order for other
        // parents with the same timing.
        self.scratch.positions.sort_by_key(|p| {
            (
                p.next_turn,
                p.plot != parent,
                paths.arrival_index(p.plot).unwrap_or(usize::MAX),
            )
        });
        &self.scratch.positions
    }
}
