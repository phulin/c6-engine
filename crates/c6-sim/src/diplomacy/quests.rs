//! First contact and city-state objectives. Active assignments persist across
//! world eras. Completion and cancellation leave the slot empty until refresh.
mod selection;
use crate::WorldMut;
use crate::state::{
    City, GameState, PlayerKind,
    quests::{Assignment, Quest},
};
use c6_core::{EntityId, PlayerId, PlotId};
use c6_rules::CompiledRules;

fn capital(s: &GameState, minor: PlayerId) -> Option<&City> {
    s.cities().get(s.players().get(minor)?.capital)
}

pub(crate) fn met(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    events: &mut Vec<crate::GameEvent>,
) {
    for (actor, minor) in [(a, b), (b, a)] {
        let s = w.state();
        if !s
            .players()
            .get(actor)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
            || !s
                .players()
                .get(minor)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::CityState)
        {
            continue;
        }
        // The game quest manager subscribes before player influence.
        // The survey can introduce a third player and the free envoy
        // can convert this capital, completing the new assignment.
        selection::assign(r, w, actor, minor);
        if let Some(c) = capital(w.state(), minor) {
            crate::visibility::reveal_capital(r, w, actor, c.plot);
        }
        let s = w.state();
        if !s.is_at_war(actor, minor)
            && s.effective_envoys(actor, minor) == 0
            && !s.players().iter().any(|(other, p)| {
                other != actor && p.kind == PlayerKind::Major && s.diplomacy().has_met(other, minor)
            })
        {
            super::give_free_envoy(r, w, actor, minor);
        }
        super::war::on_minor_contact(r, w, actor, minor, events);
        return;
    }
}

pub(crate) fn refresh(r: &CompiledRules, w: &mut WorldMut<'_>) {
    let slots = w.state().players().slot_count();
    for i in 0..slots {
        let minor = PlayerId::from_index(i);
        if w.state()
            .players()
            .get(minor)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::CityState)
        {
            for j in 0..slots {
                selection::assign(r, w, PlayerId::from_index(j), minor);
            }
        }
    }
}

/// A reward can itself convert the capital. Retire the assignment before
/// dispatching the envoy, and recheck remaining assignments after recursion.
fn resolve(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    evaluate: impl Fn(&GameState, &Assignment) -> Option<bool>,
) {
    while let Some((q, success)) = w
        .state()
        .quests()
        .active()
        .iter()
        .find_map(|q| evaluate(w.state(), q).map(|ok| (*q, ok)))
    {
        w.edit_quests(|log| log.finish(q, success));
        if success {
            super::give_free_envoy(r, w, q.actor, q.minor);
        }
    }
}

pub(crate) fn complete(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, objective: Quest) {
    resolve(r, w, |_, q| {
        (q.actor == actor && q.objective == objective).then_some(true)
    });
}

pub(crate) fn for_minor(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    minor: PlayerId,
    objective: Quest,
) {
    resolve(r, w, |_, q| {
        (q.for_pair(actor, minor) && q.objective == objective).then_some(true)
    });
}

pub(crate) fn researched(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    unboosted: Quest,
) {
    resolve(r, w, |s, q| {
        if q.actor != actor {
            return None;
        }
        (q.objective==unboosted || matches!(q.objective,Quest::TrainUnit(k) if selection::upgrade_available(r,s.players().get(actor)?,k))).then_some(false)
    });
}

pub(crate) fn recruited(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    class: c6_rules::GreatPersonClass,
) {
    resolve(r, w, |s, q| match q.objective {
        Quest::Recruit(k) if k == class && q.actor == actor => Some(true),
        Quest::Recruit(k) if s.great_people().offer(k).is_none() => Some(false),
        _ => None,
    });
}

fn near(s: &GameState, minor: PlayerId, plot: PlotId) -> bool {
    capital(s, minor).is_some_and(|c| s.board().geometry().distance(c.plot, plot) <= 5)
}

fn any_camp(s: &GameState, minor: PlayerId) -> bool {
    s.camps().iter().any(|camp| near(s, minor, camp.plot))
}

pub(crate) fn dispersed(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, plot: PlotId) {
    resolve(r, w, |s, q| {
        if q.objective != Quest::ClearCamp {
            return None;
        }
        if q.actor == actor && near(s, q.minor, plot) {
            Some(true)
        } else {
            (!any_camp(s, q.minor)).then_some(false)
        }
    });
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod duel;
