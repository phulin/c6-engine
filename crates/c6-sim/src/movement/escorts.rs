//! Group movement uses the slowest member unless a unit shares
//! a higher allowance. Individual balances stay on each unit.
use super::{MoveError, shares_mobility};
use c6_core::{MovementPoints as Mp, PlayerId, UnitId};
use c6_rules::{CompiledRules, Domain, FormationClass as Class};
use c6_state::{GameState, Unit};

#[derive(Clone, Copy)]
pub(super) struct Budget {
    lowest: Mp,
    shared: Mp,
}
impl Budget {
    pub fn new() -> Self {
        Self {
            lowest: Mp::MAX,
            shared: Mp::ZERO,
        }
    }
    #[inline]
    pub fn add(&mut self, mp: Mp, shares: bool) {
        self.lowest = self.lowest.min(mp);
        if shares {
            self.shared = self.shared.max(mp);
        }
    }
    pub fn get(self) -> Mp {
        self.lowest.max(self.shared)
    }
}

pub fn can_escort(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    guard: UnitId,
    charge: UnitId,
) -> bool {
    let (Some(a), Some(b)) = (s.units().get(guard), s.units().get(charge)) else {
        return false;
    };
    if guard == charge
        || a.owner != actor
        || b.owner != actor
        || a.plot != b.plot
        || (a.escort.is_some() && a.escort == b.escort)
    {
        return false;
    }
    let eligible = |u: &Unit| {
        let def = r.unit(u.kind);
        u.hp > 0
            && def.domain != Domain::Air
            && def.on_primary_layer()
            && !def.flags.spy
            && !def.flags.is_trader
    };
    if !eligible(a) || !eligible(b) {
        return false;
    }
    let class = |id| r.unit(s.units().get(id).unwrap().kind).formation;
    let ga = s.escort_group(guard);
    let gb = s.escort_group(charge);
    // A support and a civilian cannot start a formation by themselves.
    if b.escort.is_none()
        && matches!(
            (class(guard), class(charge)),
            (Class::Support, Class::Civilian) | (Class::Civilian, Class::Support)
        )
    {
        return false;
    }
    !ga.members()
        .any(|x| gb.members().any(|y| class(x) == class(y)))
}

// XP2 tracks action points separately from the formation's movement.
// After a shot, additional attacks still use the unit's own balance.
fn movement_remaining(r: &CompiledRules, s: &GameState, u: &Unit) -> Mp {
    if u.acted_this_turn
        && u.attacks_remaining < crate::combat::attacks_per_turn(r, s, u)
        && !crate::modifiers::has_ability(r, s, u, c6_rules::RuleFlag::MoveAfterAttack)
    {
        Mp::ZERO
    } else {
        u.movement
    }
}

pub(crate) fn formation_cursor(
    r: &CompiledRules,
    s: &GameState,
    mut unit: Unit,
) -> Result<Unit, MoveError> {
    if unit.escort.is_none() {
        unit.movement = movement_remaining(r, s, &unit);
        return Ok(unit);
    }
    unit.plot = s.formation_plot(&unit);
    let mut remaining = Budget::new();
    let mut start = Budget::new();
    for id in s.escort_group(unit.id).members() {
        let member = s.units().get(id).ok_or(MoveError::InvalidEscort)?;
        if member.escort != unit.escort || member.owner != unit.owner {
            return Err(MoveError::InvalidEscort);
        }
        let shares = shares_mobility(r, s, member);
        remaining.add(movement_remaining(r, s, member), shares);
        start.add(member.movement_start, shares);
        unit.has_moved |= member.has_moved || member.movement != member.movement_start;
        unit.exit_cost = unit.exit_cost.max(member.exit_cost);
    }
    unit.movement = remaining.get();
    unit.movement_start = start.get();
    Ok(unit)
}

/// Prepare a detached land cursor without editing the live formation.
pub(crate) fn landing(r: &CompiledRules, s: &GameState, unit: &Unit) -> Option<Unit> {
    unit.escort?;
    let mut ship = false;
    let mut leader = None;
    let mut remaining = Budget::new();
    let mut start = Budget::new();
    let mut exit = Mp::ZERO;
    let mut moved = false;
    for id in s.escort_group(unit.id).members() {
        let m = s.units().get(id)?;
        if r.unit(m.kind).domain == Domain::Sea {
            ship = true;
            continue;
        }
        if leader.is_none() || id == unit.id {
            leader = Some(*m);
        }
        let shares = shares_mobility(r, s, m);
        remaining.add(movement_remaining(r, s, m), shares);
        start.add(m.movement_start, shares);
        moved |= m.has_moved || m.movement != m.movement_start;
        exit = exit.max(m.exit_cost);
    }
    let mut land = leader?;
    land.plot = s.formation_plot(&land);
    land.movement = remaining.get();
    land.movement_start = start.get();
    land.has_moved = moved;
    land.exit_cost = exit;
    ship.then_some(land)
}

/// Advance both movement budgets while validating a waypoint sequence.
/// A parked ship no longer participates in later transit edges.
pub(crate) struct Cursor {
    pub current: Unit,
    landing: Option<Unit>,
    pub mooring: Option<c6_core::PlotId>,
}
impl Cursor {
    pub fn new(r: &CompiledRules, s: &GameState, unit: Unit) -> Result<Self, MoveError> {
        Ok(Self {
            current: formation_cursor(r, s, unit)?,
            landing: landing(r, s, &unit),
            mooring: None,
        })
    }
    pub fn select(
        &mut self,
        r: &CompiledRules,
        s: &GameState,
        to: c6_core::PlotId,
    ) -> Result<(), MoveError> {
        if self.current.movement.is_zero() {
            return Err(MoveError::NoMovement);
        }
        if to.index() >= s.board().plot_count() {
            return Err(MoveError::NotAdjacent);
        }
        if let Some(land) = self.landing {
            let tile = super::profile::TileNav::live(r, s, to);
            if tile.land() && !tile.sea() {
                self.current = land;
                self.mooring = Some(land.plot);
                self.landing = None;
            }
        }
        Ok(())
    }
    pub fn transit(&mut self, r: &CompiledRules, s: &GameState, step: super::StepPlan) {
        let advance = |u: &mut Unit, embarked: bool| {
            u.movement = u.movement - step.cost;
            u.plot = step.to;
            u.exit_cost = step.exit_cost;
            u.embarked = embarked;
            u.has_moved = true;
        };
        advance(&mut self.current, step.next_embarked);
        if let Some(land) = &mut self.landing {
            advance(land, !super::profile::TileNav::live(r, s, step.to).land());
        }
    }
}
