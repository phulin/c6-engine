//! Group movement uses the slowest member unless a unit shares
//! a higher allowance. Individual balances stay on each unit.
use super::{MoveError, shares_mobility};
use crate::state::{GameState, Unit};
use c6_core::{MovementPoints as Mp, PlayerId, UnitId};
use c6_rules::{Domain, FormationClass as Class};

/// FinishMoves spends only this member's points. A nonzero debit
/// synchronizes the formation's moved flag even on a fresh replacement.
pub(crate) fn finish_unit_moves(world: &mut crate::WorldMut<'_>, id: UnitId) {
    finish_member(world, id, true);
}

/// Promote and FormCorps/FormArmy do not mark the issuer processed.
pub(crate) fn finish_preserving_activity(world: &mut crate::WorldMut<'_>, id: UnitId) {
    finish_member(world, id, false);
}

fn finish_member(world: &mut crate::WorldMut<'_>, id: UnitId, processed: bool) {
    let spent = !world.state().units().get(id).unwrap().movement.is_zero();
    world.set_unit_movement(id, Mp::ZERO);
    world.set_unit_acted(id, world.unit(id).acted_this_turn | (processed));
    world.set_unit_has_moved(id, world.unit(id).has_moved | (spent));
    // BuildRoute can start with no movement. FinishMoves then does nothing.
    if spent {
        for other in world.state().escort_group(id).others(id) {
            world.set_unit_has_moved(other, true);
        }
    }
}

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

pub fn can_escort(s: &GameState, actor: PlayerId, guard: UnitId, charge: UnitId) -> bool {
    escort_target(s, actor, guard, charge).is_some()
}

pub(crate) fn escort_target(
    s: &GameState,
    actor: PlayerId,
    guard: UnitId,
    charge: UnitId,
) -> Option<UnitId> {
    if charge.is_some() {
        return compatible(s, actor, guard, charge).then_some(charge);
    }
    let unit = s.units().get(guard)?;
    if unit.owner != actor || unit.plot.is_none() {
        return None;
    }
    let mut first = None;
    for id in s.units_at(unit.plot) {
        let other = s.units().get(id)?;
        if id == guard || other.owner != actor || !s.rules().unit(other.kind).on_primary_layer() {
            continue;
        }
        // Every friendly peer must belong to the same compatible formation.
        if !compatible(s, actor, guard, id)
            || first.is_some_and(|f| s.escort_group(f).first() != s.escort_group(id).first())
        {
            return None;
        }
        first.get_or_insert(id);
    }
    first
}

fn compatible(s: &GameState, actor: PlayerId, guard: UnitId, charge: UnitId) -> bool {
    let r = s.rules();
    let (Some(a), Some(b)) = (s.units().get(guard), s.units().get(charge)) else {
        return false;
    };
    if guard == charge
        || a.plot.is_none()
        || a.owner != actor
        || b.owner != actor
        || a.plot != s.units().get(s.escort_group(charge).first()).unwrap().plot
        || b.escort.is_none()
            && b.plot != s.units().get(s.escort_group(guard).first()).unwrap().plot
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

/// SetTech refreshes every formation before research completion events.
/// Compare against the new allowance immediately. The unit keeps its
/// current movement points.
pub(crate) fn technology_updated(w: &mut crate::WorldMut<'_>, actor: PlayerId) {
    let s = w.state();
    let changed: Vec<_> = s
        .players()
        .get(actor)
        .unwrap()
        .units_in_slot_order()
        .filter(|&id| {
            let group = s.escort_group(id);
            group.first() == id
                && group
                    .members()
                    .any(|m| !s.units().get(m).unwrap().has_moved)
                && group.members().any(|m| {
                    let u = s.units().get(m).unwrap();
                    u.has_moved || below_maximum(s, u, super::NavView::Actual)
                })
        })
        .collect();
    for id in changed {
        for member in w.state().escort_group(id).members() {
            w.set_unit_has_moved(member, true);
        }
    }
}

fn below_maximum(s: &GameState, u: &Unit, view: super::NavView) -> bool {
    u.movement < super::allowance_in(s, u, u.plot, u.embarked, view)
}

/// AddUnit and RemoveUnit both run Formation::UpdateAttributes. The
/// existing formation keeps its moved flag. A new formation starts clear.
/// Each then tests the members against their live personal maximum, which
/// can have changed since activation (Logistics, commanders, convoys).
pub(crate) fn change_escort(w: &mut crate::WorldMut<'_>, first: UnitId, second: Option<UnitId>) {
    if second.is_none() && w.state().units().get(first).unwrap().escort.is_none() {
        return;
    }
    let joining = second
        .filter(|&id| w.state().units().get(id).unwrap().escort.is_none())
        .unwrap_or(first);
    let old = w.state().escort_group(joining);
    let previous = old
        .members()
        .any(|id| w.state().units().get(id).unwrap().has_moved);
    if let Some(other) = second {
        w.link_escort(first, other);
    } else {
        w.break_escort(first);
    }

    if let Some(remaining) = old.others(joining).next() {
        refresh(w, remaining, Some(joining), previous);
    }
    refresh(w, joining, Some(joining), false);
}

/// ChangeMovesRemaining debits one member without changing eligibility
/// to heal. A zero delta skips SyncMovesRemaining entirely.
pub(crate) fn spend_unit_moves(w: &mut crate::WorldMut<'_>, id: UnitId, cost: Mp) {
    if cost.is_zero() || w.state().units().get(id).unwrap().movement.is_zero() {
        return;
    }
    w.set_unit_movement(id, w.unit(id).movement.spend(cost));
    refresh(w, id, None, false);
}

fn refresh(w: &mut crate::WorldMut<'_>, member: UnitId, joining: Option<UnitId>, inherited: bool) {
    let group = w.state().escort_group(member);
    let moved = inherited
        || group.members().any(|id| {
            let s = w.state();
            let u = s.units().get(id).unwrap();
            (Some(id) != joining && u.has_moved) || below_maximum(s, u, super::NavView::Actual)
        });
    for id in group.members() {
        w.set_unit_has_moved(id, moved);
        // A fresh formation may have lost an allowance bonus.
        // Its first-step exemption uses the synchronized balance.
        if !moved {
            w.set_unit_movement_start(id, w.unit(id).movement);
        };
    }
}

// XP2 tracks action points separately from the formation's movement.
// After a shot, additional attacks still use the unit's own balance.
fn movement_remaining(s: &GameState, u: &Unit) -> Mp {
    if u.attacks_remaining < crate::combat::attacks_per_turn(s, u)
        && !crate::modifiers::has_ability(s, u, c6_rules::RuleFlag::MoveAfterAttack)
    {
        Mp::ZERO
    } else {
        u.movement
    }
}

pub(crate) fn formation_cursor(s: &GameState, unit: Unit) -> Result<Unit, MoveError> {
    cursor_in(s, unit, super::NavView::Actual)
}

/// A visible ship may have a concealed land escort, or vice versa.
/// Project only members that the observer can identify.
pub(super) fn members<'a>(
    s: &'a GameState,
    u: &Unit,
    view: super::NavView,
) -> impl Iterator<Item = UnitId> + 'a {
    let viewer = view.observer().filter(|&v| v != u.owner);
    let id = u.id;
    s.escort_group(id).members().filter(move |&m| {
        m == id
            || viewer.is_none_or(|v| {
                s.players()
                    .get(v)
                    .zip(s.units().get(m))
                    .is_some_and(|(p, m)| crate::visibility::sees_unit(s, p, m))
            })
    })
}

pub(super) fn cursor_in(
    s: &GameState,
    unit: Unit,
    view: super::NavView,
) -> Result<Unit, MoveError> {
    let mut cursor = balance_in(s, unit, view)?;
    if cursor.moved_into_zoc {
        cursor.movement = Mp::ZERO;
    }
    Ok(cursor)
}

/// Formation::CanMove uses the synchronized balance. HasMovedIntoZOC
/// prevents ordinary movement separately, after MoveTo tests its attack.
pub(super) fn balance_in(
    s: &GameState,
    mut unit: Unit,
    view: super::NavView,
) -> Result<Unit, MoveError> {
    if view.observer().is_none_or(|p| p == unit.owner) {
        unit.plot = s.formation_plot(&unit);
    }
    if unit.escort.is_none() {
        unit.movement = movement_remaining(s, &unit);
        return Ok(unit);
    }
    let mut remaining = Budget::new();
    let mut start = Budget::new();
    for id in members(s, &unit, view) {
        let member = s.units().get(id).ok_or(MoveError::InvalidEscort)?;
        if member.escort != unit.escort || member.owner != unit.owner {
            return Err(MoveError::InvalidEscort);
        }
        let shares = shares_mobility(s, member);
        unit.moved_into_zoc |= member.moved_into_zoc;
        remaining.add(movement_remaining(s, member), shares);
        start.add(member.movement_start, shares);
        unit.has_moved |= member.has_moved || member.movement != member.movement_start;
    }
    unit.movement = remaining.get();
    unit.movement_start = start.get();
    Ok(unit)
}

/// Prepare a detached land cursor without editing the live formation.
pub(crate) fn landing(s: &GameState, unit: &Unit) -> Option<Unit> {
    landing_in(s, unit, super::NavView::Actual)
}
pub(super) fn landing_in(s: &GameState, unit: &Unit, view: super::NavView) -> Option<Unit> {
    let r = s.rules();
    unit.escort?;
    let mut ship = false;
    let mut leader = None;
    let mut remaining = Budget::new();
    let mut start = Budget::new();
    let mut moved = false;
    for id in members(s, &unit, view) {
        let m = s.units().get(id)?;
        if r.unit(m.kind).domain == Domain::Sea {
            ship = true;
            continue;
        }
        if leader.is_none() || id == unit.id {
            leader = Some(*m);
        }
        let shares = shares_mobility(s, m);
        remaining.add(movement_remaining(s, m), shares);
        start.add(m.movement_start, shares);
        // MoveTo removes the ships before calculating the landing cost.
        // RemoveUnit samples the land members again at the origin.
        moved |= m.has_moved || below_maximum(s, m, view);
    }
    let mut land = leader?;
    if view.observer().is_none_or(|p| p == unit.owner) {
        land.plot = s.formation_plot(&land);
    } else {
        land.plot = unit.plot;
    }
    land.movement = remaining.get();
    land.movement_start = if moved { start.get() } else { land.movement };
    land.has_moved = moved;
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
    pub fn new(s: &GameState, unit: Unit) -> Result<Self, MoveError> {
        Ok(Self {
            current: formation_cursor(s, unit)?,
            landing: landing(s, &unit),
            mooring: None,
        })
    }
    pub fn select(&mut self, s: &GameState, to: c6_core::PlotId) -> Result<(), MoveError> {
        if self.current.movement.is_zero() {
            return Err(MoveError::NoMovement);
        }
        if to.index() >= s.board().plot_count() {
            return Err(MoveError::NotAdjacent);
        }
        if let Some(land) = self.landing {
            let tile = super::profile::TileNav::live(s, to);
            if tile.land() && !tile.sea() {
                self.current = land;
                self.mooring = Some(land.plot);
                self.landing = None;
            }
        }
        Ok(())
    }
    pub fn transit(&mut self, s: &GameState, step: super::StepPlan) {
        let advance = |u: &mut Unit, embarked: bool| {
            if u.embarked != embarked {
                u.plot = step.to;
                let cap = if u.escort.is_none() {
                    super::profile::Allowance::placement(s, u, step.from, embarked)
                } else {
                    super::profile::UnitMoveProfile::new(s, u).unwrap().initial(
                        s,
                        u,
                        super::NavView::Actual,
                        embarked,
                        self.mooring.is_some(),
                    )
                };
                u.movement = u.movement.min(cap);
            }
            u.movement = u.movement - step.cost;
            u.plot = step.to;
            u.embarked = embarked;
            u.has_moved = true;
        };
        advance(&mut self.current, step.next_embarked);
        if let Some(land) = &mut self.landing {
            advance(land, !super::profile::TileNav::live(s, step.to).land());
        }
    }
}

// PathInitialize derives its unknown-terrain domain from the entire
// formation, even when the operation belongs to the land member.
pub(crate) fn exploration_view(s: &GameState, u: &Unit) -> super::NavView {
    let r = s.rules();
    let naval = s.escort_group(u.id).members().any(|id| {
        let m = s.units().get(id).unwrap();
        m.embarked || r.unit(m.kind).domain == Domain::Sea
    });
    super::NavView::Explore(
        u.owner,
        if naval {
            Domain::Sea
        } else {
            r.unit(u.kind).domain
        },
    )
}
