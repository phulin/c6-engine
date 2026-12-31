//! XP2 Homeland exploration for the units assigned by CreateScouts.
//! A pass chooses all destinations before executing any of the moves.
use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Exploration {
    pass: u8,
    pending: Vec<(UnitId, PlotId)>,
    pub(super) forbidden: Vec<PlotId>,
}

pub(super) fn destination(
    v: &PlayerView<'_>,
    u: &Unit,
    q: &mut SpatialQueries<'_>,
    routes: &mut routes::Routes,
    pass: &Exploration,
    danger: &[u16],
) -> Option<PlotId> {
    let mut legal = q.scout_stop_test(u.id)?;
    let mut valid = |p: PlotId| danger[p.index()] == 0 && !pass.forbidden.contains(&p) && legal(p);
    let mut choices = c6_sim::movement::exploration::Outlook::default();
    q.barbarian_scout_outlooks(u.id, |p, fresh, unseen, road| {
        if valid(p) {
            if v.scout_village(p) {
                choices.consider(p, 0, unseen, false);
            } else {
                choices.consider(p, fresh, unseen, road);
            }
        }
    });
    let (best, fallback) = choices.choices();
    if best.is_none()
        && pass.pass == 0
        && let Some(stop) = q.barbarian_scout_regional_stop(u.id, &pass.forbidden)
    {
        return Some(stop);
    }
    best.or_else(|| if pass.pass == 0 { fallback } else { None })
        .and_then(|goal| routes.ordered(v, q, u, goal, MovePolicy::explore(v.turn() < 1, false)))
        .and_then(|path| {
            path.iter()
                .rev()
                .find(|a| a.turn == 0 && a.can_stop && valid(a.plot))
        })
        .map(|a| a.plot)
}

impl MinorSeat {
    pub(super) fn explore(
        &mut self,
        v: &PlayerView<'_>,
        scratch: &mut SpatialScratch,
        influence: &mut Influence,
    ) -> bool {
        if self
            .activation
            .movement()
            .exploration
            .as_ref()
            .is_some_and(|p| !p.pending.is_empty())
        {
            let mut q = v.spatial_queries(std::mem::take(scratch));
            while let Some((id, to)) = self
                .activation
                .movement()
                .exploration
                .as_mut()
                .unwrap()
                .pending
                .pop()
            {
                if let Some(u) = v.own_unit(id)
                    && let Some(path) = q.ordered(id, to, MovePolicy::explore(v.turn() < 1, false))
                {
                    self.activation.queue_arrivals(v, u, path, &mut Vec::new());
                    self.finish_batch();
                    if !self.activation.steps().is_empty() {
                        break;
                    }
                }
            }
            *scratch = q.into_scratch(None);
            return true;
        }
        if v.player().kind != c6_sim::state::PlayerKind::Barbarian
            || self
                .activation
                .movement()
                .exploration
                .as_ref()
                .is_some_and(|p| p.pass >= 3)
        {
            return false;
        }
        let mut q = v.spatial_queries(std::mem::take(scratch));
        let eligible = |state: &MinorSeat, u: &Unit, q: &mut SpatialQueries<'_>| {
            state.activation.available(u.id)
                && q.can_explore_with_scout(u.id)
                && !u
                    .tribe
                    .and_then(|id| v.own_tribe(id))
                    .is_some_and(|t| t.scout == u.id && t.last_delivery == Some(v.turn()))
                && matches!(
                    TacticalOrder::for_unit(v, &state.operations, u.id),
                    // Tactical releases unused ships at priority end.
                    // can_explore_with_scout checks the assigned AI role.
                    Some(Scout { .. } | DefendHome { .. })
                )
        };
        if !v
            .units_in_slot_order()
            .any(|(_, u)| eligible(self, u, &mut q))
        {
            *scratch = q.into_scratch(None);
            return false;
        }
        let mut reserved = self
            .activation
            .movement()
            .exploration
            .take()
            .unwrap_or_default();
        for (id, u) in v.units_in_slot_order() {
            if !eligible(self, u, &mut q) || reserved.pass != 0 && q.in_enemy_zone_of_control(id) {
                continue;
            }
            let danger = influence.get(&mut q);
            let goal = destination(v, u, &mut q, &mut self.routes, &reserved, danger);
            reserved.forbidden.push(u.plot);
            if let Some(to) = goal {
                reserved.forbidden.push(to);
                reserved.pending.push((id, to));
            }
        }
        *scratch = q.into_scratch(None);
        reserved.pending.reverse();
        let queued = !reserved.pending.is_empty();
        reserved.pass = if queued { reserved.pass + 1 } else { 3 };
        self.activation.movement().exploration = Some(reserved);
        queued
    }
}
