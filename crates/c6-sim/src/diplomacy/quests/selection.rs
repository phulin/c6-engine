//! XP2 picks a uniform quest type, then uniformly draws one eligible target
//! in database collection order. Each draw advances even for a singleton.
use super::*;
use c6_core::{CivicKind, TechKind, UnitKind};
use c6_rules::{DistrictRole, Era, GreatPersonClass as Class, UnitDef};
use c6_state::Player;
use std::mem::discriminant;

fn prereq(r: &CompiledRules, tech: Option<TechKind>, civic: Option<CivicKind>) -> Option<Era> {
    tech.map(|k| r.tech(k).era)
        .max(civic.map(|k| r.civic(k).era))
}

fn unit_for(r: &CompiledRules, p: &Player, d: &UnitDef) -> bool {
    (!d.flags.unique || p.unique_units.contains(d.kind.index()))
        && r.leader(p.leader)
            .is_none_or(|leader| leader.unit(d.kind) == d.kind)
}

pub(super) fn upgrade_available(r: &CompiledRules, p: &Player, kind: UnitKind) -> bool {
    let Some(next) = r.unit(kind).upgrade_to else {
        return false;
    };
    let d = r.unit(next);
    unit_for(r, p, d)
        && d.prereq_tech.is_none_or(|t| p.has_tech(t))
        && d.prereq_civic.is_none_or(|c| p.has_civic(c))
}

pub(super) fn candidates(
    r: &CompiledRules,
    s: &GameState,
    p: &Player,
    minor: PlayerId,
) -> [Vec<Quest>; 8] {
    let mut choices: [Vec<Quest>; 8] = Default::default();
    if let Some(religion) = p.religion
        && capital(s, minor).is_some_and(|c| c.majority_religion() != Some(religion))
    {
        choices[0].push(Quest::ConvertCapital(religion));
    }
    if !s.trade_routes().iter().any(|(_, route)| {
        route.owner == p.id
            && s.cities()
                .get(route.destination)
                .is_some_and(|c| c.owner == minor)
    }) {
        choices[1].push(Quest::SendTradeRoute);
    }
    if any_camp(s, minor) {
        choices[2].push(Quest::ClearCamp);
    }
    for d in &r.units {
        if d.trainable()
            && d.is_combat()
            && unit_for(r, p, d)
            && prereq(r, d.prereq_tech, d.prereq_civic) == Some(p.era)
            && !upgrade_available(r, p, d.kind)
        {
            choices[3].push(Quest::TrainUnit(d.kind));
        }
    }
    for d in &r.districts {
        if !d.specialty
            || (d.unique && !p.unique_districts.contains(d.kind.index()))
            || r.leader(p.leader)
                .is_some_and(|l| l.district(d.kind) != d.kind)
            || prereq(r, d.prereq_tech, d.prereq_civic).is_none_or(|era| era > p.era)
        {
            continue;
        }
        if matches!(
            d.role,
            DistrictRole::Government | DistrictRole::DiplomaticQuarter
        ) && p
            .cities
            .iter()
            .filter_map(|&id| s.cities().get(id))
            .flat_map(|c| &c.districts)
            .any(|&id| {
                s.districts()
                    .get(id)
                    .is_some_and(|placed| placed.kind == d.kind)
            })
        {
            continue;
        }
        choices[4].push(Quest::ZoneDistrict(d.kind));
    }
    for d in &r.techs {
        if d.has_boost
            && d.era == p.era
            && !p.has_tech(d.kind)
            && !p.tech_boosts.contains(d.kind.index())
        {
            choices[5].push(Quest::Eureka(d.kind));
        }
    }
    for d in &r.civics {
        if d.has_boost
            && d.era == p.era
            && !p.has_civic(d.kind)
            && !p.civic_boosts.contains(d.kind.index())
        {
            choices[6].push(Quest::Inspiration(d.kind));
        }
    }
    // Quests check for a valid spawn location, even before the actor
    // has enough points. Passing on the current individual is immaterial.
    for class in Class::TIMELINE {
        if crate::progression::great_people::can_earn_here(r, s, p.id, class)
            && let Some(person) = s
                .great_people()
                .offer(class)
                .and_then(|o| o.person.definition())
            && person.era as u8 <= p.era as u8 + 1
        {
            choices[7].push(Quest::Recruit(class));
        }
    }
    choices
}

pub(super) fn assign(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, minor: PlayerId) {
    let s = w.state();
    let Some(p) = s.players().get(actor) else {
        return;
    };
    if !p.alive
        || p.kind != PlayerKind::Major
        || s.players()
            .get(minor)
            .is_none_or(|m| !m.alive || m.kind != PlayerKind::CityState)
        || !s.diplomacy().has_met(actor, minor)
        || s.is_at_war(actor, minor)
        || s.quest(actor, minor).is_some()
    {
        return;
    }
    let previous = s.quests().previous(actor, minor).as_ref().map(discriminant);
    let mut options = candidates(r, s, p, minor);
    let valid = |group: &[Quest]| {
        group
            .first()
            .is_some_and(|q| Some(discriminant(q)) != previous)
    };
    let count = options.iter().filter(|group| valid(group)).count();
    if count == 0 {
        return;
    }
    let draw = w.gameplay_rng().draw_index(count);
    let group = options
        .iter_mut()
        .filter(|group| valid(group))
        .nth(draw)
        .unwrap();
    order_targets(r, group);
    let objective = match group[0] {
        q @ (Quest::ConvertCapital(_) | Quest::SendTradeRoute | Quest::ClearCamp) => q,
        _ => group[w.gameplay_rng().draw_index(group.len())],
    };
    w.edit_quests(|quests| {
        quests.assign(Assignment {
            actor,
            minor,
            objective,
        })
    });
}

pub(super) fn order_targets(r: &CompiledRules, group: &mut [Quest]) {
    group.sort_by_key(|q| match *q {
        Quest::TrainUnit(k) => u16::from(r.unit(k).collection_index),
        Quest::ZoneDistrict(k) => u16::from(r.district(k).collection_index),
        Quest::Eureka(k) => r.tech(k).collection_index,
        Quest::Inspiration(k) => r.civic(k).collection_index,
        _ => 0,
    });
}
