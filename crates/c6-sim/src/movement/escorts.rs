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

pub(crate) fn formation_cursor(
    r: &CompiledRules,
    s: &GameState,
    mut unit: Unit,
) -> Result<Unit, MoveError> {
    if unit.escort.is_none() {
        return Ok(unit);
    }
    let mut remaining = Budget::new();
    let mut start = Budget::new();
    for id in s.escort_group(unit.id).members() {
        let member = s.units().get(id).ok_or(MoveError::InvalidEscort)?;
        if member.escort != unit.escort || member.plot != unit.plot || member.owner != unit.owner {
            return Err(MoveError::InvalidEscort);
        }
        let shares = shares_mobility(r, s, member);
        remaining.add(member.movement, shares);
        start.add(member.movement_start, shares);
        unit.has_moved |= member.has_moved || member.movement != member.movement_start;
        unit.exit_cost = unit.exit_cost.max(member.exit_cost);
    }
    unit.movement = remaining.get();
    unit.movement_start = start.get();
    Ok(unit)
}
