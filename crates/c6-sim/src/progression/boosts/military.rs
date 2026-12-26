use super::*;
use c6_core::{UnitId, UnitKind};
use c6_rules::{Domain, MilitaryFormation, Unlock};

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
    crate::diplomacy::quests::complete(r, w, owner, c6_state::quests::Quest::TrainUnit(kind));
    let Some(b) = &r.boosts else { return };
    let p = w.state().players().get(owner).unwrap();
    if p.kind == PlayerKind::Barbarian {
        return;
    }
    let leader = r.leader(p.leader);
    for &(base, need, reward) in &b.unit {
        if !matches_base(r, kind, base) {
            continue;
        }
        let actual = leader.map_or(base, |l| l.unit(base));
        let s = w.state();
        if s.players()
            .get(owner)
            .unwrap()
            .units
            .iter()
            .filter_map(|&id| s.units().get(id))
            .filter(|u| u.kind == actual)
            .nth(usize::from(need) - 1)
            .is_some()
        {
            fire(r, w, owner, reward);
        }
    }
    formations(r, w, owner, None);
    steel(r, w, owner);
}

/// New units recheck all counts. Forming a corps or army emits only
/// the corresponding rank event.
pub(crate) fn formations(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    formed: Option<MilitaryFormation>,
) {
    let Some(b) = &r.boosts else { return };
    let s = w.state();
    let p = s.players().get(owner).unwrap();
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
    if formed.is_none() && land >= 8 {
        boost_civic(r, w, owner, b.land_units);
    }
    if formed.is_none_or(|rank| rank == MilitaryFormation::Corps) && corps >= 3 {
        boost_civic(r, w, owner, b.corps);
    }
    if formed.is_none_or(|rank| rank == MilitaryFormation::Army) && armies >= 3 {
        boost_tech(r, w, owner, b.armies);
    }
}

pub(super) fn steel(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId) {
    let Some(b) = &r.boosts else { return };
    let (base, resource, improvement, reward) = b.steel;
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    if p.has_tech(reward) || p.tech_boosts.contains(reward.index()) {
        return;
    }
    let kind = r.leader(p.leader).map_or(base, |l| l.unit(base));
    if p.units
        .iter()
        .filter_map(|&id| s.units().get(id))
        .any(|u| u.kind == kind)
        && territory(s, owner).any(|plot| {
            s.board().improvement(plot) == Some(improvement)
                && s.board().resource(plot) == Some(resource)
        })
    {
        boost_tech(r, w, owner, reward);
    }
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
    if let Some(kind) = winner {
        for &(base, reward) in &b.kill_with {
            if matches_base(r, kind, base) {
                fire(r, w, owner, reward);
            }
        }
        if attacking && victim.is_some_and(|(k, _)| matches_base(r, k, b.kill_target.0)) {
            boost_tech(r, w, owner, b.kill_target.1);
        }
    }
    if victim.is_some_and(|(_, id)| crate::modifiers::is_barbarian_player(w.state(), id)) {
        let mut p = w.player_mut(owner).unwrap();
        p.barbarians_killed = p.barbarians_killed.saturating_add(1);
        let count = p.barbarians_killed;
        drop(p);
        if count >= 3 {
            boost_tech(r, w, owner, b.barbarians);
        }
    }
}
