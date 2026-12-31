//! Land units can airlift an entire formation between airports. A
//! paradrop moves only the issuing unit, including from an airstrip.
use super::*;
use crate::state::air::Base;
use c6_rules::{DistrictRole, training::Training};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flight {
    Airlift,
    Paradrop,
}

pub const SHORT_RANGE: u32 = 7;
pub const LONG_RANGE: u32 = 12;

impl Flight {
    fn field(
        self,
        s: &GameState,
        actor: PlayerId,
        location: PlotId,
        listed_from: Option<PlotId>,
        observed: bool,
    ) -> bool {
        let r = s.rules();
        let b = s.board();
        b.geometry().in_radius(location, 1).any(|(p, _)| {
            if let Some(d) = b.district(p).and_then(|id| s.districts().get(id))
                && let Some(c) = s.cities().get(d.city).filter(|c| c.owner == actor)
            {
                let role = r.district(d.kind).role;
                if crate::combat::air::district_slots(s, d, c) <= 0 {
                    return false;
                }
                // Explicit airlift requests accept positive slots at the
                // center too. The target picker enumerates only aerodromes.
                return match self {
                    Self::Paradrop => role != DistrictRole::Center,
                    Self::Airlift => {
                        listed_from.is_none_or(|from| {
                            role != DistrictRole::Center
                                && d.completed
                                && b.geometry().distance(from, p) >= 2
                        }) && c.buildings.iter_ones().any(|i| {
                            r.buildings[i].training == Some(Training::Airport)
                                && !c.pillaged_buildings.contains(i)
                        })
                    }
                };
            }
            // PROPERTY_AIRLIFT is separate from the AirSlots column.
            // Ordinary stock improvements never supply that property.
            self == Self::Paradrop
                && b.improvement_owner(p) == Some(actor)
                && !b.is_improvement_pillaged(p)
                && b.improvement(p)
                    .is_some_and(|k| r.improvement(k).air_slots > 0)
                && !crate::combat::air::blocked_destination(
                    s,
                    actor,
                    Base::Airstrip(p),
                    p,
                    observed,
                )
        })
    }

    pub(crate) fn prepare(
        self,
        state: &crate::state::GameState,
        actor: PlayerId,
        id: UnitId,
        to: PlotId,
    ) -> Result<StepPlan, &'static str> {
        self.plan(state, actor, id, to, false)
    }

    fn plan(
        self,
        state: &crate::state::GameState,
        actor: PlayerId,
        id: UnitId,
        to: PlotId,
        observed: bool,
    ) -> Result<StepPlan, &'static str> {
        let r = state.rules();

        let u = state
            .units()
            .get(id)
            .filter(|u| u.owner == actor)
            .ok_or("invalid passenger")?;
        let d = r.unit(u.kind);
        if d.domain != Domain::Land
            || d.flags.spy
            || d.flags.is_trader
            || d.great_person
            || u.movement.is_zero()
        {
            return Err("unit cannot fly");
        }
        let b = state.board();
        if to.index() >= b.plot_count() || to == u.plot {
            return Err("invalid landing site");
        }
        match self {
            Self::Airlift => {
                if !self.field(state, actor, u.plot, None, observed)
                    || !self.field(state, actor, to, None, observed)
                {
                    return Err("airlift requires two airport locations");
                }
            }
            Self::Paradrop => {
                if !d.flags.paradrop
                    || u.movement < allowance(state, u, u.plot, u.embarked)
                    || is_in_enemy_zoc(state, id, u.plot, u.embarked)
                {
                    return Err("paradrop requires full movement outside enemy control");
                }
                let range = if self.field(state, actor, u.plot, None, observed) {
                    LONG_RANGE
                } else if borders::territory(state, actor, u.plot) == borders::Territory::Friendly {
                    SHORT_RANGE
                } else {
                    return Err("invalid drop origin");
                };
                if !state
                    .players()
                    .get(actor)
                    .unwrap()
                    .visible
                    .contains(to.index())
                    || b.terrain(to).is_water()
                    || b.geometry().distance(u.plot, to) > range
                {
                    return Err("paradrop requires visible land in range");
                }
            }
        }
        jump::landing(state, u, to, self == Self::Airlift, observed)
    }

    pub fn can_land(
        self,
        state: &crate::state::GameState,
        actor: PlayerId,
        id: UnitId,
        to: PlotId,
    ) -> bool {
        to.index() < state.board().plot_count()
            && state
                .players()
                .get(actor)
                .is_some_and(|p| p.visible.contains(to.index()))
            && self.plan(state, actor, id, to, true).is_ok()
    }
}
