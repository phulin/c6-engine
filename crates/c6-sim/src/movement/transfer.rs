//! City transfers use placement rules independently of the movement graph.
use super::{MoveError, infrastructure};
use crate::{SimRuntime, economy, visibility};
use c6_core::{CityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, Domain, UnitDef};
use c6_state::{GameState, Unit, WorldMut};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Transfer {
    pub unit: UnitId,
    pub from: PlotId,
    pub to: PlotId,
}

impl Transfer {
    pub fn apply(self, world: &mut WorldMut<'_>) {
        world.break_escort(self.unit);
        self.apply_retreat(world);
    }

    /// TryCaptureUnit places the individual and clears its operations.
    /// Unlike a voluntary transfer it does not issue a formation split.
    pub(crate) fn apply_retreat(self, world: &mut WorldMut<'_>) {
        world.move_one(self.unit, self.to);
        super::orders::clear(world, self.unit, true);
        world.edit_unit(self.unit, |u| {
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
                .flat_map(|p| p.districts_in_slot_order())
                .filter_map(move |id| {
                    let plot = state.districts().get(id)?.plot;
                    origin
                        .check(rules, state, runtime, plot, true)
                        .ok()
                        .map(|p| p.to)
                })
        })
}

/// GetBestRetreatLocation checks individual placement, including the
/// off-limits city during conquest. Friendly stacks do not block Placement::Set.
pub(crate) fn retreat(
    rules: &CompiledRules,
    state: &GameState,
    unit: &Unit,
    exclude: Option<CityId>,
) -> Option<Transfer> {
    let sea = rules.unit(unit.kind).domain == Domain::Sea;
    let board = state.board();
    state
        .players()
        .get(unit.owner)?
        .districts_in_slot_order()
        .filter_map(|id| state.districts().get(id))
        .filter(|d| {
            Some(d.city) != exclude
                && d.plot != unit.plot
                && board.owner(d.plot) == Some(unit.owner)
                && (sea || state.city_at_plot(d.plot).is_some())
                && super::placement::valid_at(rules, state, unit, d.plot)
        })
        .min_by_key(|d| board.geometry().distance(unit.plot, d.plot))
        .map(|d| Transfer {
            unit: unit.id,
            from: unit.plot,
            to: d.plot,
        })
}
