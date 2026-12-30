use super::*;
use c6_core::{UnitId, UnitKind};
use c6_rules::{
    Domain, MilitaryFormation, Unlock,
    boosts::{KillTrigger as K, UnitTrigger as U},
};

fn matches_base(r: &CompiledRules, kind: UnitKind, base: UnitKind) -> bool {
    kind == base
        || (r.unit(kind).flags.unique
            && r.leaders
                .iter()
                .any(|l| l.unlocks.contains(&Unlock::Unit(kind, Some(base)))))
}

pub(crate) fn unit_created(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: UnitKind,
) {
    crate::diplomacy::quests::complete(r, w, owner, crate::state::quests::Quest::TrainUnit(kind));
    check_units(r, w, owner, Some(kind), None);
}

/// Forming a corps or army emits only the corresponding rank event.
pub(crate) fn formations(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    formed: MilitaryFormation,
) {
    check_units(r, w, owner, None, Some(formed));
}

// Boost::Manager uses Units::GetNumUnitsOfType for individual types.
// Stats::GetNumLandUnits and the formation counters skip delayed deaths.
fn has_copies(s: &GameState, owner: PlayerId, kind: UnitKind, need: u8) -> bool {
    let p = s.players().get(owner).unwrap();
    p.units
        .iter()
        .filter_map(|&id| s.units().get(id).map(|u| u.kind))
        .chain(p.delayed_unit_types())
        .filter(|&k| k == kind)
        .nth(usize::from(need) - 1)
        .is_some()
}

fn check_units(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    created: Option<UnitKind>,
    formed: Option<MilitaryFormation>,
) {
    let Some(b) = &r.boosts else { return };
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    if p.kind == PlayerKind::Barbarian {
        return;
    }
    let leader = r.leader(p.leader);
    let mut land = 0;
    let mut corps = 0;
    let mut armies = 0;
    for u in p.units.iter().filter_map(|&id| s.units().get(id)) {
        let d = r.unit(u.kind);
        if !d.is_combat() || u.hp <= 0 {
            continue;
        }
        if d.domain == Domain::Land {
            land += 1;
            if u.formation == MilitaryFormation::Corps {
                corps += 1;
            }
        }
        if matches!(d.domain, Domain::Land | Domain::Sea) && u.formation == MilitaryFormation::Army
        {
            armies += 1;
        }
    }
    for &(trigger, reward) in &b.unit {
        let earned = match trigger {
            U::Land(need) => created.is_some() && land >= i32::from(need),
            U::Corps(need) => {
                formed.is_none_or(|rank| rank == MilitaryFormation::Corps)
                    && corps >= i32::from(need)
            }
            U::Armies(need) => {
                formed.is_none_or(|rank| rank == MilitaryFormation::Army)
                    && armies >= i32::from(need)
            }
            U::Copies(base, need) => {
                if !created.is_some_and(|kind| matches_base(r, kind, base)) {
                    continue;
                }
                let actual = leader.map_or(base, |l| l.unit(base));
                has_copies(w.state(), owner, actual, need)
            }
            U::UnitAndImprovement(..) => {
                created.is_some() && combined(r, w.state(), owner, trigger, reward)
            }
        };
        if earned {
            fire(r, w, owner, reward);
        }
    }
}

pub(super) fn steel(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId) {
    let Some(b) = &r.boosts else { return };
    for &(trigger, reward) in &b.unit {
        if combined(r, w.state(), owner, trigger, reward) {
            fire(r, w, owner, reward);
        }
    }
}

fn combined(r: &CompiledRules, s: &GameState, owner: PlayerId, trigger: U, reward: Reward) -> bool {
    let U::UnitAndImprovement(base, resource, improvement) = trigger else {
        return false;
    };
    let p = s.players().get(owner).unwrap();
    if let Reward::Eureka(t) = reward
        && (p.has_tech(t) || p.tech_boosts.contains(t.index()))
    {
        return false;
    }
    let kind = r.leader(p.leader).map_or(base, |l| l.unit(base));
    has_copies(s, owner, kind, 1)
        && territory(s, owner).any(|plot| {
            s.board().improvement(plot) == Some(improvement)
                && s.board().resource(plot) == Some(resource)
        })
}

pub(crate) fn recruited(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId) {
    if let Some(b) = &r.boosts
        && w.state()
            .great_people()
            .past
            .iter()
            .filter(|p| p.recipient.is_some_and(|(id, _)| id == owner))
            .nth(2)
            .is_some()
    {
        boost_civic(r, w, owner, b.recruitment);
    }
}

/// An attacker can earn a kill against a district at maximum damage.
/// A defending unit can earn kill-with, but never kill-specific-target.
pub(crate) fn kill(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    winner: Option<UnitId>,
    victim: Option<UnitId>,
    attacking: bool,
) {
    let Some(b) = &r.boosts else { return };
    let s = w.state();
    let winner = winner.and_then(|id| s.units().get(id)).map(|u| u.kind);
    let victim = victim
        .and_then(|id| s.units().get(id))
        .map(|u| (u.kind, u.owner));
    for &(trigger, reward) in &b.kill {
        let earned = match trigger {
            K::With(base) => winner.is_some_and(|kind| matches_base(r, kind, base)),
            K::Against(base) => {
                attacking
                    && winner.is_some()
                    && victim.is_some_and(|(k, _)| matches_base(r, k, base))
            }
            K::Barbarians(need) => {
                if !victim
                    .is_some_and(|(_, id)| crate::modifiers::is_barbarian_player(w.state(), id))
                {
                    continue;
                }
                let mut p = w.player_mut(owner).unwrap();
                p.set_barbarians_killed(p.barbarians_killed.saturating_add(1));
                p.barbarians_killed >= need
            }
        };
        if earned {
            fire(r, w, owner, reward);
        }
    }
}
