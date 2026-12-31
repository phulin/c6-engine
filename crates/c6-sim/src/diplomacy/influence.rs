//! XP2 compares influence before and after each change to real or virtual
//! envoy counts, including multipliers. Each change settles before the next.
use crate::WorldMut;
use crate::progression::ages::{Moment, record};
use crate::state::{GameState, MomentKey, PlayerKind};
use c6_core::{CityId, EntityId, PlayerId};
use c6_rules::{CityState, GovernorKind, GovernorPromotion};

pub(crate) struct Influence {
    minor: PlayerId,
    previous: Option<PlayerId>,
    prior_bonus: Option<(c6_rules::CityState, c6_core::BitMask64)>,
    tokens: i32,
    sent: u16,
    affluence: bool,
    power: Option<crate::economy::power::Cardiff>,
}

fn affluence(s: &GameState, actor: PlayerId, minor: PlayerId) -> bool {
    let Some((p, host)) = s.players().get(actor).zip(s.players().get(minor)) else {
        return false;
    };
    crate::economy::luxuries::copies_from(s, p, host, GovernorPromotion::Affluence)
}

impl Influence {
    pub(crate) fn before(s: &GameState, minor: PlayerId, actor: PlayerId) -> Self {
        // The requirement remains attached through UpdateSuzerain's
        // imports. The subsequent token signal updates both recipients.
        let prior_bonus = s
            .players()
            .get(minor)
            .and_then(|p| p.city_state)
            .filter(|&kind| kind == CityState::Muscat || RATE_BONUSES.contains(&kind))
            .map(|kind| (kind, recipients(s, minor)));
        Self {
            prior_bonus,
            minor,
            previous: s.suzerain(minor),
            power: crate::economy::power::Cardiff::before(s, minor),
            affluence: affluence(s, actor, minor),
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

    /// Establishment attaches Messenger before Puppeteer (including on
    /// same-turn returns). Each attachment emits its own token signal.
    /// A tie can end a levy before the second attachment takes the lead.
    pub(crate) fn arrive(self, w: &mut WorldMut<'_>, actor: PlayerId) {
        if w.state()
            .players()
            .get(actor)
            .and_then(|p| p.ambassador())
            .is_some_and(|(_, n)| n == 2)
            && self.tokens == i32::from(self.sent)
        {
            // Only the established effect is staged. Restore the earned
            // title even if a nested declaration forces the governor out.
            let minor = self.minor;
            w.set_governor_promotion(
                actor,
                c6_rules::GovernorKind::Amani,
                GovernorPromotion::Puppeteer,
                false,
            );
            self.resolve(w, actor);
            let before = Self::before(w.state(), minor, actor);
            w.set_governor_promotion(
                actor,
                c6_rules::GovernorKind::Amani,
                GovernorPromotion::Puppeteer,
                true,
            );
            before.resolve(w, actor);
        } else {
            self.resolve(w, actor);
        }
    }

    pub(crate) fn resolve(self, w: &mut WorldMut<'_>, actor: PlayerId) {
        let Self {
            minor,
            previous,
            prior_bonus,
            tokens,
            sent,
            affluence: copied,
            power,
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
        let effective = s.effective_envoys(actor, minor);
        // A promotion or a forced departure can change imports even
        // while another delegation retains the lead.
        if copied != affluence(s, actor, minor) {
            crate::economy::allocate_luxuries(w, actor);
        }
        let s = w.state();
        if !real_change && effective == tokens {
            return;
        }
        let canceled =
            s.diplomacy().levies().iter().any(|l| {
                l.counter_active && l.city_state == minor && Some(l.commander) == previous
            });
        // UpdateSuzerain precedes Papal Primacy and the token signal.
        // Even a short-lived tie ends the old levy and inherited wars.
        // In particular the conversion quest can award the next real
        // token recursively, before the first grant returns.
        let patron = s.suzerain(minor);
        if patron != previous {
            w.align_patronage(minor, previous);
            if let Some(patron) = patron {
                w.change_shared_sight(minor, patron, true);
                crate::visibility::grant_map(w, minor, patron);
                // UpdateSuzerain grants open borders after outgoing
                // visibility. Discoveries may themselves resolve quests.
                crate::movement::borders::minor(w, minor, w.state().suzerain(minor));
            }
            // Only an actual non-accumulating resource transfer calls
            // ChangeResourceAmount. An empty inventory leaves grants alone.
            let host = w.state().players().get(minor).unwrap();
            if crate::economy::luxuries::has_imports_for_patron(w.state(), host) {
                for id in previous.into_iter().chain(patron) {
                    let prior = prior_bonus.map(|(kind, mask)| (kind, mask.contains(id.index())));
                    crate::economy::allocate_with_bonus(w, id, true, prior);
                }
            }
        }
        if let Some(old) = previous
            && patron != previous
        {
            crate::economy::envoys::lost_patronage(w, old, minor);
        }
        if let Some((kind, recipients)) = prior_bonus
            && kind != CityState::Muscat
        {
            retract_lost(w, minor, kind, recipients);
        }
        if real_change {
            crate::progression::religion::benefits::on_envoy(w, actor, minor);
        }
        if effective > tokens {
            crate::economy::borders::influence(w, minor);
        }
        if let Some(old) = previous
            && patron != previous
        {
            let ally = w
                .state()
                .ally_at_level(old, c6_rules::Alliance::Economic, 3);
            for id in [Some(old), ally].into_iter().flatten() {
                crate::economy::detach_lost_bonuses(w, id);
            }
        }
        if let Some(power) = power {
            power.resolve(w);
        }
        super::agendas::minors::changed(w, actor, None);
        // CityStateInfluence listens to each signal, including a virtual
        // delegation or a withdrawal leaving its sender tied for first.
        if w.state().effective_envoys(actor, minor) >= w.state().most_envoys(minor) {
            use super::intelligence::gossip::{Gossip, notify};
            notify(w, Gossip::Influence, actor, Some(minor));
        }
        let s = w.state();
        let current = s.suzerain(minor);
        if current == previous {
            return;
        }
        let key = MomentKey::FirstSuzerain(minor);
        if !s.history().iter().any(|&(_, k)| k == key) {
            if previous.is_none() && current == Some(actor) {
                record(w, actor, Moment::First(key));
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
                record(w, actor, Moment::LevyCanceled);
            }
            if w.state().is_at_war(actor, old) {
                record(w, actor, Moment::EnemySuzerainOusted);
            }
        }
    }
}

const RATE_BONUSES: [CityState; 3] = [CityState::Brussels, CityState::HongKong, CityState::Mitla];

fn recipients(s: &GameState, minor: PlayerId) -> c6_core::BitMask64 {
    let mut recipients = c6_core::BitMask64::EMPTY;
    if let Some(owner) = s.suzerain(minor) {
        for player in [
            Some(owner),
            s.ally_at_level(owner, c6_rules::Alliance::Economic, 3),
        ]
        .into_iter()
        .flatten()
        {
            if s.receives_suzerain_bonus(player, minor) {
                recipients.insert(player.index());
            }
        }
    }
    recipients
}

// Treaty expiry and Sovereignty can end the modifier without changing envoys.
pub(crate) fn rate_bonuses(s: &GameState) -> Vec<(PlayerId, CityState, c6_core::BitMask64)> {
    s.players()
        .iter()
        .filter_map(|(id, p)| {
            let kind = p.city_state?;
            (p.alive && RATE_BONUSES.contains(&kind)).then(|| (id, kind, recipients(s, id)))
        })
        .collect()
}

pub(crate) fn retract_lost(
    w: &mut WorldMut<'_>,
    minor: PlayerId,
    kind: CityState,
    prior: c6_core::BitMask64,
) {
    for i in prior.iter_ones() {
        let owner = PlayerId::from_index(i);
        if !w.state().receives_suzerain_bonus(owner, minor) {
            retract_rates(w, owner, kind);
        }
    }
}

// Each +15% or +20% adjustment and its separately floored negative
// leave one negative Q8 tick on every affected city when patronage ends.
fn retract_rates(w: &mut WorldMut<'_>, owner: PlayerId, kind: CityState) {
    use c6_rules::{Channel, Era, Predicate};
    for id in w.state().players().get(owner).unwrap().cities.clone() {
        match kind {
            CityState::Brussels => w.adjust_wonder_rounding(id, Era::Ancient, Era::Future, -1),
            CityState::HongKong => {
                w.adjust_production_rounding(id, Channel::ProjectProductionPercent, -1)
            }
            CityState::Mitla => {
                let s = w.state();
                let ctx = crate::modifiers::Evaluation::for_city(s, owner, id);
                if ctx.matches(&Predicate::HasDistrict(c6_core::DistrictKind::Campus))
                    || s.players()
                        .get(owner)
                        .unwrap()
                        .retained_district_bonuses()
                        .contains(&(id, kind))
                {
                    w.adjust_production_rounding(id, Channel::GrowthPercent, -1);
                }
            }
            _ => {}
        }
    }
}

/// Shared by live turns and owner projections. Stockpiling precedes
/// establishment. Affluence can still change amenities for production.
pub(crate) fn advance(w: &mut WorldMut<'_>, actor: PlayerId) -> bool {
    let p = w.state().players().get(actor).unwrap();
    if !p.governors.need_tick(&p.governor_assignments) {
        return false;
    }
    let posting = Influence::ambassador(w.state(), actor);
    if w.advance_governors(actor)
        && let Some(before) = posting
    {
        before.arrive(w, actor);
        crate::economy::reconcile_resource_changes(w);
        return true;
    }
    false
}

/// OnPlayerDestroyed clears real tokens in both directions. The historical
/// maximum survives, as does a governor serving in a surviving foreign city.
/// Messenger detaches on removal from that city. Defeat of the sender only
/// excludes them from the living roster used for influence comparisons.
pub(crate) fn destroyed(w: &mut WorldMut<'_>, defeated: PlayerId) {
    for slot in 0..w.state().players().slot_count() {
        let other = PlayerId::from_index(slot);
        for (sender, host) in [(defeated, other), (other, defeated)] {
            if w.state().diplomacy().get(sender, host).envoys_sent != 0 {
                w.debit_envoys(sender, host, u16::MAX);
            }
        }
    }
}

pub(crate) fn grant(w: &mut WorldMut<'_>, actor: PlayerId, minor: PlayerId, count: u16) {
    let before = Influence::before(w.state(), minor, actor);
    w.credit_envoys(actor, minor, count);
    before.resolve(w, actor);
}

pub(super) fn levied(w: &mut WorldMut<'_>, actor: PlayerId, minor: PlayerId) {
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
    record(w, actor, Moment::Levied { near_enemy });
}

/// The permanent Nalanda modifier tests current ownership of an intact
/// Mahavihara. A suzerain can inherit one instead of building it.
pub(crate) fn nalanda(w: &mut crate::WorldMut<'_>) {
    use c6_rules::CityState::Nalanda;
    let s = w.state();

    use crate::state::NalandaReward::*;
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
                            .is_some_and(|k| w.rules().improvement(k).city_state == Some(Nalanda))
                        && !b.is_improvement_pillaged(plot)
                });
            (attach || grant).then_some((actor, attach, grant))
        })
        .collect();
    for (actor, attach, grant) in changes {
        let awarded = w.attach_nalanda_reward(actor, attach, grant);
        if awarded {
            crate::progression::grant_random_technologies(w, actor, 1);
        }
    }
}

/// Perry sets a real delegation against the highest effective total (even
/// his own). Policy bonuses apply to free envoys, not to this assignment.
pub(crate) fn take_suzerainty(w: &mut WorldMut<'_>, actor: PlayerId, minor: PlayerId) {
    super::war::peace_for_suzerainty(w, actor, minor);
    let s = w.state();
    if s.players()
        .iter()
        .any(|(id, _)| super::check_influence(s, actor, id).is_ok())
    {
        let desired = (s.most_envoys(minor) + 1).clamp(3, i32::from(u16::MAX)) as u16;
        grant(
            w,
            actor,
            minor,
            desired.saturating_sub(s.diplomacy().get(actor, minor).envoys_sent),
        );
    }
    let patron = w.state().suzerain(minor);
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        if Some(id) == patron || id == minor {
            continue;
        }
        let before = Influence::before(w.state(), minor, id);
        if before.sent != 0 {
            w.debit_envoys(id, minor, before.sent);
            before.resolve(w, id);
        }
    }
}
