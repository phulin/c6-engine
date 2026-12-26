//! City transfers use placement rules independently of the movement graph.
use super::{MoveError, infrastructure};
use crate::{SimRuntime, economy, visibility};
use c6_core::{CityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, Domain, UnitDef};
use c6_state::{GameState, StandingOrder, Unit, WorldMut};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Transfer {
    pub unit: UnitId,
    pub from: PlotId,
    pub to: PlotId,
}

impl Transfer {
    pub fn apply(self, world: &mut WorldMut<'_>) {
        // Moving only this unit clears its queued path and unlinks any escort.
        world.move_unit(self.unit, self.to);
        world.edit_unit(self.unit, |u| {
            u.standing_order = StandingOrder::None;
            u.movement = MovementPoints::ZERO;
            u.exit_cost = MovementPoints::ZERO;
            u.has_moved = true;
            u.acted_this_turn = true;
            u.fortified_turns = 0;
            u.embarked = false;
        });
    }
}

struct Origin<'a> {
    unit: &'a Unit,
    def: &'a UnitDef,
}

impl<'a> Origin<'a> {
    fn new(
        rules: &'a CompiledRules,
        state: &'a GameState,
        actor: PlayerId,
        id: UnitId,
    ) -> Result<Self, MoveError> {
        let unit = state.units().get(id).ok_or(MoveError::UnknownUnit)?;
        if unit.owner != actor {
            return Err(MoveError::NotOwned);
        }
        let def = rules.unit(unit.kind);
        if !def.flags.can_transfer_to_city
            || (def.flags.is_trader && economy::trade::is_active_trader(state, id))
        {
            return Err(MoveError::InvalidTransfer);
        }
        if unit.movement.is_zero() {
            return Err(MoveError::NoMovement);
        }
        let (_, city) = state
            .city_at_plot(unit.plot)
            .ok_or(MoveError::InvalidTransfer)?;
        if city.owner != actor && !def.flags.is_trader && !def.flags.spy {
            return Err(MoveError::NotOwned);
        }
        Ok(Self { unit, def })
    }

    fn check(
        &self,
        rules: &CompiledRules,
        state: &GameState,
        runtime: &SimRuntime,
        to: PlotId,
        observed: bool,
    ) -> Result<Transfer, MoveError> {
        let b = state.board();
        if to == self.unit.plot || to.index() >= b.plot_count() {
            return Err(MoveError::InvalidTransfer);
        }
        let owner = self.unit.owner;
        let sea = self.def.domain == Domain::Sea;
        let center = state
            .city_at_plot(to)
            .is_some_and(|(_, city)| city.owner == owner);
        if !center
            && !(sea
                && b.district(to)
                    .and_then(|id| state.districts().get(id))
                    .and_then(|d| state.cities().get(d.city))
                    .is_some_and(|city| city.owner == owner))
        {
            return Err(MoveError::InvalidTransfer);
        }
        if !b.is_passable_land(to) && !b.is_navigable_water(to)
            || sea && !b.is_navigable_water(to) && !infrastructure::dual_domain(rules, state, to)
        {
            return Err(MoveError::Impassable);
        }

        // Placement counts the location layer first, then domain and
        // formation class. Traders never use a friendly stacking slot.
        for id in runtime.units_at(to) {
            let Some(other) = state.units().get(id) else {
                continue;
            };
            let occupant = rules.unit(other.kind);
            if occupant.layer_mask() != self.def.layer_mask()
                || occupant.flags.is_trader
                || occupant.flags.spy
                || occupant.domain == Domain::Air
            {
                continue;
            }
            if other.owner == owner {
                if self.def.domain == occupant.domain && self.def.formation == occupant.formation {
                    return Err(MoveError::BlockedByFriendlyStack);
                }
            } else {
                if observed
                    && !state
                        .players()
                        .get(owner)
                        .is_some_and(|p| visibility::sees_unit(rules, state, p, other))
                {
                    continue;
                }
                if !state.is_at_war(owner, other.owner) || occupant.is_combat() {
                    return Err(MoveError::BlockedByEnemy);
                }
            }
        }
        Ok(Transfer {
            unit: self.unit.id,
            from: self.unit.plot,
            to,
        })
    }
}

pub(crate) fn prepare(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    actor: PlayerId,
    unit: UnitId,
    to: PlotId,
) -> Result<Transfer, MoveError> {
    Origin::new(rules, state, actor, unit)?.check(rules, state, runtime, to, false)
}

pub fn destinations<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    runtime: &'a SimRuntime,
    actor: PlayerId,
    unit: UnitId,
) -> impl Iterator<Item = PlotId> + 'a {
    Origin::new(rules, state, actor, unit)
        .into_iter()
        .flat_map(move |origin| {
            state
                .players()
                .get(actor)
                .into_iter()
                .flat_map(|p| p.cities.iter())
                .filter_map(move |&id| state.cities().get(id))
                .flat_map(|city| city.districts.iter())
                .filter_map(move |&id| {
                    let plot = state.districts().get(id)?.plot;
                    origin
                        .check(rules, state, runtime, plot, true)
                        .ok()
                        .map(|p| p.to)
                })
        })
}

/// Retreat ignores movement, ability and origin but still checks placement.
pub(crate) fn retreat(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit: &Unit,
) -> Option<Transfer> {
    retreat_excluding(rules, state, runtime, unit, None)
}

pub(crate) fn retreat_excluding(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    unit: &Unit,
    exclude: Option<CityId>,
) -> Option<Transfer> {
    let origin = Origin {
        unit,
        def: rules.unit(unit.kind),
    };
    let geometry = state.board().geometry();
    state
        .players()
        .get(unit.owner)?
        .cities
        .iter()
        .filter(|&&id| Some(id) != exclude)
        .filter_map(|&id| state.cities().get(id))
        .flat_map(|city| city.districts.iter())
        .filter_map(|&id| {
            origin
                .check(
                    rules,
                    state,
                    runtime,
                    state.districts().get(id)?.plot,
                    false,
                )
                .ok()
        })
        .min_by_key(|dest| geometry.distance(unit.plot, dest.to))
}
