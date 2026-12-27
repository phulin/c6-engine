//! XP2 compares influence before and after each change to real or virtual
//! envoy counts, including multipliers. Recall itself remains in levy settlement.
use crate::progression::ages::{Moment, record_with_rules as record};
use c6_core::{CityId, EntityId, PlayerId};
use c6_rules::{CompiledRules, GovernorKind};
use c6_state::{GameState, MomentKey, PlayerKind, WorldMut};

pub(crate) struct Influence {
    minor: PlayerId,
    previous: Option<PlayerId>,
    tokens: i32,
    sent: u16,
}
impl Influence {
    pub(crate) fn before(s: &GameState, minor: PlayerId, actor: PlayerId) -> Self {
        Self {
            minor,
            previous: s.suzerain(minor),
            tokens: s.effective_envoys(actor, minor),
            sent: s.diplomacy().get(actor, minor).envoys_sent,
        }
    }

    pub(crate) fn posting(s: &GameState, city: CityId, actor: PlayerId) -> Option<Self> {
        let minor = s.cities().get(city)?.owner;
        if s.players().get(minor)?.kind != PlayerKind::CityState {
            return None;
        }
        Some(Self::before(s, minor, actor))
    }

    pub(crate) fn ambassador(s: &GameState, actor: PlayerId) -> Option<Self> {
        let city = s.players().get(actor)?.governor_assignments[GovernorKind::Amani as usize];
        if city.is_none() {
            return None;
        }
        Self::posting(s, city, actor)
    }

    pub(crate) fn resolve(self, r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
        let Self {
            minor,
            previous,
            tokens,
            sent,
        } = self;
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
        // SetTokensReceived applies the founder's pressure once per real
        // count change, even on token loss. Virtual postings and changes
        // to the Puppeteer multiplier dispatch no religious pressure.
        let real_change = s.diplomacy().get(actor, minor).envoys_sent != sent;
        let gained = s.effective_envoys(actor, minor) > tokens;
        // UpdateSuzerain shares sight before applying the sender's
        // religious pressure. A nested conversion quest can change the
        // lead again and dispatches its own sight update.
        if let Some(patron) = s.suzerain(minor).filter(|&p| Some(p) != previous) {
            crate::visibility::grant_map(r, w, minor, patron);
        }
        if real_change {
            crate::progression::religion::benefits::on_envoy(r, w, actor, minor);
        }
        if gained {
            crate::economy::borders::influence(r, w, minor);
        }
        let s = w.state();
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

/// XP2 clears current tokens in both directions on defeat. The historical
/// maximum remains available to city-state emergency eligibility checks.
pub(crate) fn destroyed(w: &mut WorldMut<'_>, defeated: PlayerId) {
    let post = w
        .state()
        .players()
        .get(defeated)
        .unwrap()
        .governor_assignments[GovernorKind::Amani as usize];
    if post.is_some() {
        w.unassign_governor(defeated, post);
    }
    for slot in 0..w.state().players().slot_count() {
        let other = PlayerId::from_index(slot);
        for (sender, host) in [(defeated, other), (other, defeated)] {
            if w.state().diplomacy().get(sender, host).envoys_sent != 0 {
                w.remove_envoys(sender, host, u16::MAX);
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
    let before = Influence::before(w.state(), minor, actor);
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

/// The permanent Nalanda modifier tests current ownership of an intact
/// Mahavihara. A suzerain can inherit one instead of building it.
pub(crate) fn nalanda(r: &c6_rules::CompiledRules, w: &mut c6_state::WorldMut<'_>) {
    use c6_rules::CityState::Nalanda;
    let s = w.state();

    use c6_state::NalandaReward::*;
    let minor = s
        .players()
        .iter()
        .find(|(_, p)| p.alive && p.city_state == Some(Nalanda))
        .map(|(minor, _)| minor);
    let b = s.board();
    let changes: Vec<_> = s
        .players()
        .iter()
        .filter_map(|(actor, p)| {
            if !p.alive || p.nalanda_reward == Granted {
                return None;
            }
            let attach = p.nalanda_reward == Unavailable;
            if attach && !minor.is_some_and(|id| s.receives_suzerain_bonus(actor, id)) {
                return None;
            }
            let grant = p
                .cities
                .iter()
                .filter_map(|&id| s.cities().get(id))
                .flat_map(|city| &city.territory)
                .any(|&plot| {
                    b.owner(plot) == Some(actor)
                        && b.improvement(plot)
                            .is_some_and(|k| r.improvement(k).city_state == Some(Nalanda))
                        && !b.is_improvement_pillaged(plot)
                });
            (attach || grant).then_some((actor, attach, grant))
        })
        .collect();
    for (actor, attach, grant) in changes {
        let mut p = w.player_mut(actor).unwrap();
        if attach {
            p.attach_nalanda_reward();
        }
        if grant && p.claim_nalanda_technology() {
            crate::progression::grant_random_technologies(r, w, actor, 1);
        }
    }
}
