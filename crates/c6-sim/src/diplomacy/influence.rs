//! XP2 compares influence before and after each change to real or virtual
//! envoy counts, including multipliers. Recall itself remains in levy settlement.
use crate::progression::ages::{Moment, record_with_rules as record};
use c6_core::{CityId, PlayerId};
use c6_rules::{CompiledRules, GovernorKind};
use c6_state::{GameState, MomentKey, PlayerKind, WorldMut};

pub(crate) struct Influence {
    minor: PlayerId,
    previous: Option<PlayerId>,
}
impl Influence {
    pub(crate) fn before(s: &GameState, minor: PlayerId) -> Self {
        Self {
            minor,
            previous: s.suzerain(minor),
        }
    }

    pub(crate) fn posting(s: &GameState, city: CityId) -> Option<Self> {
        let minor = s.cities().get(city)?.owner;
        if s.players().get(minor)?.kind != PlayerKind::CityState {
            return None;
        }
        Some(Self::before(s, minor))
    }

    pub(crate) fn ambassador(s: &GameState, actor: PlayerId) -> Option<Self> {
        let city = s.players().get(actor)?.governor_assignments[GovernorKind::Amani as usize];
        if city.is_none() {
            return None;
        }
        Self::posting(s, city)
    }

    pub(crate) fn resolve(self, r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
        let Self { minor, previous } = self;
        let s = w.state();
        if !s
            .players()
            .get(minor)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::CityState)
            || !s
                .players()
                .get(actor)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        {
            return;
        }
        let current = s.suzerain(minor);
        if current == previous {
            return;
        }
        // Changing suzerain also ends an existing levy, before the normal
        // reconciliation code returns surviving units to their owner.
        let canceled = s
            .diplomacy()
            .levies()
            .iter()
            .any(|l| l.city_state == minor && Some(l.commander) == previous);
        let key = MomentKey::FirstSuzerain(minor);
        if !s.history().iter().any(|&(_, k)| k == key) {
            if previous.is_none() && current == Some(actor) {
                record(r, w, actor, Moment::First(key));
            } else if let Some(first) = previous.or(current) {
                // A prior incumbent or a first gain caused by another
                // player's withdrawal also consumes this city's first change.
                w.remember_moment(first, key);
            }
        }
        if let Some(old) = previous
            && old != actor
        {
            if canceled {
                record(r, w, actor, Moment::LevyCanceled);
            }
            if w.state().is_at_war(actor, old) {
                record(r, w, actor, Moment::EnemySuzerainOusted);
            }
        }
    }
}

pub(crate) fn grant(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    minor: PlayerId,
    count: u16,
) {
    let before = Influence::before(w.state(), minor);
    w.add_envoys(actor, minor, count);
    before.resolve(r, w, actor);
}

pub(super) fn levied(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, minor: PlayerId) {
    let s = w.state();
    let Some(capital) = s
        .players()
        .get(minor)
        .and_then(|p| s.cities().get(p.capital))
    else {
        return;
    };
    let near_enemy = s.cities().iter().any(|(_, c)| {
        s.is_at_war(actor, c.owner)
            && s.players()
                .get(c.owner)
                .is_some_and(|p| p.kind == PlayerKind::Major)
            && s.board().geometry().distance(capital.plot, c.plot) <= 6
    });
    record(r, w, actor, Moment::Levied { near_enemy });
}
