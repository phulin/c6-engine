//! Live diplomatic visibility governs combat. Gossip uses the last contact
//! recorded when each observer completed their activation.
use crate::WorldMut;
use crate::modifiers::{self, EvalContext};
use crate::state::{
    GameState, PlayerKind,
    intelligence::{CitizenId, Contact, Source, Visibility},
};
use c6_core::{EntityId, PlayerId};
use c6_rules::{Channel, CompiledRules, Mission, Predicate, TargetKind};
pub(crate) mod gossip;

pub fn visibility(r: &CompiledRules, s: &GameState, observer: PlayerId, target: PlayerId) -> u8 {
    sources(r, s, observer, target).level()
}

pub fn sources(
    r: &CompiledRules,
    s: &GameState,
    observer: PlayerId,
    target: PlayerId,
) -> Visibility {
    let mut active = Visibility::default();
    if observer == target
        || !s
            .players()
            .get(target)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        || !s.players().get(observer).is_some_and(|p| p.alive)
    {
        return active;
    }
    let mut ctx = EvalContext::for_player(observer);
    ctx.foreign_player = Some(target);
    for m in modifiers::matching_modifiers(
        r,
        s,
        TargetKind::Player,
        Channel::DiplomaticVisibility,
        &ctx,
    ) {
        active.insert(match m.def.predicate {
            Predicate::HasTech(_) => Source::Printing,
            Predicate::TradingPostInTarget => Source::TradingPost,
            Predicate::Retired(_) => Source::Journalism,
            _ => Source::Trait,
        });
    }
    let relation = s.diplomacy().get(observer, target);
    if matches!(
        relation.representation,
        crate::state::diplomacy::Representation::Present(_)
    ) {
        active.insert(Source::Mission);
    }
    if relation.alliance {
        active.insert(Source::Alliance);
    }
    if s.trade_routes().iter().any(|(_, route)| {
        route.owner == observer
            && s.cities()
                .get(route.destination)
                .is_some_and(|c| c.owner == target)
    }) {
        active.insert(Source::Trader);
    }
    if let Some(spy) = listener(s, observer, target) {
        active.insert(Source::ListeningPost);
        if spy.rank >= 2 {
            active.insert(Source::SeniorSpy);
        }
    }
    active
}

fn listener(
    s: &GameState,
    observer: PlayerId,
    target: PlayerId,
) -> Option<&crate::state::espionage::Spy> {
    s.players()
        .get(observer)?
        .spies_in_slot_order()
        .map(|(_, spy)| spy)
        .find(|spy| {
            spy.station.is_some_and(|station| {
                station.owner == target
                    && station
                        .assignment
                        .is_some_and(|a| a.mission == Mission::ListeningPost)
                    && s.cities()
                        .get(station.city)
                        .is_some_and(|c| c.owner == target)
            })
        })
}

/// XP2 NameManager shares the usage counters between agents, storms,
/// archaeologists and gossip. CivilizationCitizenNames is ordered by row ID,
/// with ten male rows followed by female rows for each of the two eras.
pub(crate) fn citizen(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: PlayerId,
    female: bool,
) -> CitizenId {
    let count = r
        .leader(w.state().players().get(id).unwrap().leader)
        .map_or(40, |l| l.citizen_names);
    let usage = w.state().intelligence().usage(id);
    let mut candidates = c6_core::BitMask64::EMPTY;
    let mut min = u32::MAX;
    for i in 0..count {
        if female && (i < 10 || (count - 20..count - 10).contains(&i)) {
            continue;
        }
        let used = usage.get(i as usize).copied().unwrap_or(0);
        if used < min {
            min = used;
            candidates = c6_core::BitMask64::EMPTY;
        }
        if used == min {
            candidates.insert(i as usize);
        }
    }
    let index = w
        .gameplay_rng()
        .below(candidates.iter_ones().count() as u32);
    let citizen = CitizenId(candidates.iter_ones().nth(index as usize).unwrap() as u8);
    w.edit_intelligence(|intel| intel.name(id, citizen));
    citizen
}

pub(crate) fn deactivate(r: &CompiledRules, w: &mut WorldMut<'_>, observer: PlayerId) {
    if !w
        .state()
        .players()
        .get(observer)
        .is_some_and(|p| p.kind == PlayerKind::Major && p.alive)
    {
        return;
    }
    for i in 0..w.state().players().slot_count() {
        let target = PlayerId::from_index(i);
        let s = w.state();
        if target == observer
            || !s.diplomacy().has_met(observer, target)
            || !s
                .players()
                .get(target)
                .is_some_and(|p| p.kind == PlayerKind::Major && p.alive)
        {
            continue;
        }
        let active = sources(r, s, observer, target);
        let level = active.level();
        let source = active.sources().next_back();
        if s.intelligence()
            .contact(observer, target)
            .is_some_and(|c| c.level == level && c.source == source)
        {
            continue;
        }
        let since = s.turn();
        let citizen = match source {
            Some(Source::ListeningPost | Source::SeniorSpy) => {
                listener(s, observer, target).and_then(|spy| spy.citizen)
            }
            // Even a drop to zero consumes the name draw.
            _ => {
                let id = citizen(r, w, observer, source == Some(Source::Trait));
                (level > 0).then_some(id)
            }
        };
        w.edit_intelligence(|intel| {
            intel.record(
                observer,
                target,
                Contact {
                    since,
                    level,
                    source,
                    citizen,
                },
            )
        });
    }
}
pub(crate) fn combat_bonus(
    rules: &CompiledRules,
    state: &GameState,
    owner: PlayerId,
    rival: PlayerId,
) -> i32 {
    if ![owner, rival].into_iter().all(|p| {
        state
            .players()
            .get(p)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    }) {
        return 0;
    }
    let difference = visibility(rules, state, owner, rival)
        .saturating_sub(visibility(rules, state, rival, owner));
    if difference == 0 {
        return 0;
    }
    i32::from(difference)
        * modifiers::sum_i32(
            rules,
            state,
            TargetKind::Player,
            Channel::StrengthPerVisibilityLevel,
            &EvalContext::for_player(owner),
        )
}
