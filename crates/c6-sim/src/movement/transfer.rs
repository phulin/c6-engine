//! City transfers use placement rules independently of the movement graph.
use super::{MoveError, infrastructure};
use crate::WorldMut;
use crate::state::{GameState, Unit};
use crate::{economy, visibility};
use c6_core::{CityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, Domain, UnitDef};

/// Capture retreats preserve formations. An ordered transfer splits the escort first.
pub(crate) fn place(world: &mut WorldMut<'_>, unit: UnitId, to: PlotId) {
    world.move_one(unit, to);
    super::orders::clear(world, unit, true);
    world.edit_unit(unit, |u| {
        u.movement = MovementPoints::ZERO;
        u.has_moved = true;
        u.acted_this_turn = true;
        u.fortified_turns = 0;
        u.embarked = false;
    });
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

    fn check(&self, world: crate::World<'_>, to: PlotId, observed: bool) -> Result<(), MoveError> {
        let rules = world.rules;
        let state = world.state;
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
        for id in world.runtime.units_at(to) {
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
                if self.def.shares_stack_slot(occupant) {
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
        Ok(())
    }
}

pub(crate) fn validate(
    world: crate::World<'_>,
    actor: PlayerId,
    unit: UnitId,
    to: PlotId,
) -> Result<(), MoveError> {
    Origin::new(world.rules, world.state, actor, unit)?.check(world, to, false)
}

pub fn destinations<'a>(
    world: crate::World<'a>,
    actor: PlayerId,
    unit: UnitId,
) -> impl Iterator<Item = PlotId> + 'a {
    let state = world.state;
    Origin::new(world.rules, state, actor, unit)
        .into_iter()
        .flat_map(move |origin| {
            state
                .players()
                .get(actor)
                .into_iter()
                .flat_map(|p| p.districts_in_slot_order())
                .filter_map(move |id| {
                    let plot = state.districts().get(id)?.plot;
                    origin.check(world, plot, true).ok()?;
                    Some(plot)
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
) -> Option<PlotId> {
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
        .map(|d| d.plot)
}
