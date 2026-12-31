//! Government changes, restored policy slots and the anarchy interval.
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{Anarchy, GameState, GovernmentReview, Player, PolicyPlacement};
use c6_core::{CivicKind, GovernmentKind, PlayerId, PolicyKind};
use c6_rules::{CompiledRules, PolicySlotKind as Slot};
mod positions;
pub(crate) use positions::{Loadout, prepare};
pub use positions::{placements, validate_policies};

pub fn policy_available(
    p: &crate::state::Player,
    era: c6_rules::Era,
    def: &c6_rules::PolicyDef,
) -> bool {
    use c6_rules::PolicyRestriction::*;
    !p.rejected_policies.contains(def.kind.index())
        && def.prereq_civic.is_none_or(|c| p.has_civic(c))
        && def.obsolete_civic.is_none_or(|c| !p.has_civic(c))
        && def.alternate_obsolete_civic.is_none_or(|c| !p.has_civic(c))
        && match def.restriction {
            None => true,
            Removed => false,
            DarkAge(min, max) => p.ages.age == c6_rules::Age::Dark && (min..=max).contains(&era),
            Government(gov) => p.government == gov,
            Legacy(gov) => p.government != gov && p.government_legacies.contains(gov.index()),
        }
}

pub fn eligible(s: &GameState, p: &Player, def: &c6_rules::PolicyDef) -> bool {
    (!matches!(def.restriction, c6_rules::PolicyRestriction::DarkAge(..))
        || s.world_era() != s.start_era())
        && policy_available(p, s.world_era(), def)
        && def
            .requires_available_person
            .is_none_or(|class| super::great_people::can_earn_class(s, p.id, class))
}

mod projects;
pub(crate) use projects::{
    expire_dedications, pillage_building, remove_building, retract as retract_city_modifiers,
};

/// Unit production, city production and growth accumulate each signed percentage separately.
/// The active modifier is evaluated from the current loadout. Keep only the
/// part of a completed pair that does not cancel in Q8 (30% gives +76, −77).
pub(crate) fn retract_policy_modifiers(w: &mut WorldMut<'_>, actor: PlayerId, card: PolicyKind) {
    let r = w.rules();
    use c6_rules::{Channel, ModifierOp};
    // A restored card still reports a clear, but has no live
    // modifier to retract a second time.
    if !w
        .state()
        .players()
        .get(actor)
        .unwrap()
        .has_policy_effects(card)
    {
        return;
    }
    projects::retract(w, actor, &r.policy(card).modifiers);
    for row in &r.policy(card).modifiers {
        let ModifierOp::AddPercent(percent) = row.op else {
            continue;
        };
        if row.channel != Channel::UnitProductionPercent {
            continue;
        }
        let ticks = percent * 256;
        let delta = ticks.div_euclid(100) + (-ticks).div_euclid(100);
        if delta == 0 {
            continue;
        }
        for unit in &r.units {
            let mut ctx = crate::modifiers::Evaluation::for_player(w.state(), actor);
            ctx.target = Some(unit.kind);
            if ctx.matches(&row.predicate) {
                w.record_unit_production_rounding(actor, unit.kind, delta);
            }
        }
    }
}

/// DoCulture and GrantRandomCivics expire cards after completing their
/// respective batches. Losing a card makes refilling free via the open
/// position alone. It neither grants a government switch nor resets its price history.
pub(crate) fn expire_policies(w: &mut WorldMut<'_>, actor: PlayerId) -> bool {
    let r = w.rules();
    let Some(p) = w.state().players().get(actor) else {
        return false;
    };
    let slots = p.active_policies.len();
    let mut dropped = false;
    // ObsoletePolicies walks physical slots forward. Compaction removes
    // entries from our occupied list, but does not move the next slot.
    let mut i = 0;
    for _ in 0..slots {
        let s = w.state();
        let p = s.players().get(actor).unwrap();
        let def = r.policy(p.active_policies[i]);
        let obsolete = def.obsolete_civic.is_some_and(|c| p.has_civic(c))
            || def.alternate_obsolete_civic.is_some_and(|c| p.has_civic(c))
            || def
                .requires_available_person
                .is_some_and(|class| !super::great_people::can_earn_class(s, actor, class));
        // XP2 tests age loss and the era ceiling independently even
        // after clearing the slot. Only the first signal detaches effects.
        let mut reports = u8::from(obsolete);
        if let c6_rules::PolicyRestriction::DarkAge(_, max) = def.restriction {
            reports += u8::from(p.ages.age != c6_rules::Age::Dark) + u8::from(s.world_era() > max);
        }
        if reports == 0 {
            i += 1;
            continue;
        }
        retract_policy_modifiers(w, actor, def.kind);
        w.remove_policy(actor, i);
        for _ in 0..reports {}
        dropped = true;
    }
    if dropped {
        crate::movement::borders::policies(w, actor);
    }
    dropped
}

pub(crate) fn needs_review(s: &GameState, p: &Player) -> bool {
    p.kind == crate::state::PlayerKind::Major
        && !p.cities.is_empty()
        && p.policy_unlocked_this_turn
        && p.government_review != GovernmentReview::Considered
        && (p.government_review == GovernmentReview::CivicUnlock
            || p.human_difficulty.is_some()
                && s.start_era() >= c6_rules::Era::Medieval
                && s.elapsed_turns() <= 1)
}

pub fn policy_slots(state: &GameState, p: &crate::state::Player) -> [u8; 4] {
    SlotPlan::new(state, p).counts()
}

/// Physical slot order used by XP2 SlotPolicy, including vacant positions.
pub fn policy_positions(s: &GameState, p: &Player) -> Vec<crate::state::PolicyPosition> {
    let plan = SlotPlan::new(s, p);
    plan.positions(&plan.grants(p.additional_policy_slots()))
}

mod slots;
use slots::SlotPlan;

/// Gold in hundredths. XP2 escalates and truncates each speed parameter
/// separately, then rounds the final price down to a multiple of five.
pub fn policy_unlock_cost(state: &GameState, actor: PlayerId) -> i64 {
    let Some(p) = state.players().get(actor) else {
        return 0;
    };
    if p.government.is_none()
        || p.policy_unlocked_this_turn
        || p.active_policies.len()
            < policy_slots(state, p)
                .into_iter()
                .map(usize::from)
                .sum::<usize>()
    {
        return 0;
    }
    let progress = crate::economy::actions::progress_percent(state, actor);
    let [max, drop, min] = state
        .game_speed()
        .policy_costs()
        .map(|base| i64::from(base) * (100 + 9 * progress) / 100);
    let elapsed = i64::from(state.turn()) - 1 - p.last_policy_change.map_or(-1, i64::from);
    (max - elapsed * drop).max(min) / 5 * 500
}

fn capacity(slots: [u8; 4]) -> usize {
    slots.into_iter().map(usize::from).sum()
}

// FillCivicSlot counts unlocked definitions, even if they have since
// expired or are restricted to another government or age. CanPolicyBeSlotted
// and the choice list have additional checks.
fn unlocked(s: &GameState, p: &Player, def: &c6_rules::PolicyDef) -> bool {
    use c6_rules::PolicyRestriction::*;
    match def.restriction {
        Removed => false,
        Legacy(gov) => p.government_legacies.contains(gov.index()),
        DarkAge(..) if s.world_era() == s.start_era() => false,
        _ => def.prereq_civic.is_none_or(|c| p.has_civic(c)),
    }
}

/// Reserve the dedicated slots before assigning wildcards.
pub(crate) fn needs_cards(s: &GameState, p: &Player) -> bool {
    let rules = s.rules();
    let slots = policy_slots(s, p);
    let total = capacity(slots);
    if p.active_policies.len() >= total {
        return false;
    }
    let mut available = [0usize; 4];
    for def in &rules.policies {
        if unlocked(s, p, def) {
            available[(def.slot as usize).min(3)] += 1;
        }
    }
    (0..3).all(|i| available[i] >= usize::from(slots[i]))
        && available.iter().sum::<usize>() >= total
}

pub fn can_adopt_government(
    s: &GameState,
    actor: PlayerId,
    gov: GovernmentKind,
) -> Result<(), &'static str> {
    let rules = s.rules();
    let p = s.players().get(actor).ok_or("unknown player")?;
    let def = rules
        .governments
        .get(gov.index())
        .ok_or("unknown government")?;
    if gov == p.government || p.anarchy.is_some() || p.government_changed_on == Some(s.turn()) {
        return Err("government cannot change now");
    }
    if p.government.is_some() && !p.policy_unlocked_this_turn {
        return Err("government change requires an unlock");
    }
    if def.prereq_civic.is_some_and(|c| !p.has_civic(c)) {
        return Err("government civic not unlocked");
    }
    Ok(())
}

pub fn anarchy_turns(p: &Player, gov: GovernmentKind) -> u32 {
    // XP2 uses a boolean usage count, independent of game speed.
    if p.government.is_some() && p.government != gov && p.governments_used.contains(gov.index()) {
        3
    } else {
        0
    }
}

fn assignments(s: &GameState, p: &Player) -> Vec<(Slot, PolicyKind)> {
    placements(s, p)
        .into_iter()
        .map(|entry| (entry.position.slot, entry.policy))
        .collect()
}

fn clear_card(w: &mut WorldMut<'_>, actor: PlayerId, card: PolicyKind) {
    retract_policy_modifiers(w, actor, card);
}

pub(super) fn review(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    civic: Option<CivicKind>,
) -> Option<CivicKind> {
    let controller = w.runtime().controller.as_ref()?;
    let p = w.players().get(actor)?;
    if p.human_difficulty.is_some() || p.kind == crate::state::PlayerKind::Barbarian {
        return None;
    }
    let choice = controller.review_policies(w.state(), actor, civic);
    if let Some(gov) = choice.government
        && can_adopt_government(w.state(), actor, gov).is_ok()
    {
        adopt(w, actor, gov);
    }
    if !choice.policies.is_empty() {
        let s = w.state();
        let p = s.players().get(actor)?;
        let slots = policy_positions(s, p);
        let cards: Option<Vec<_>> = choice
            .policies
            .into_iter()
            .map(|(index, policy)| {
                Some(PolicyPlacement {
                    policy,
                    position: *slots.get(index)?,
                })
            })
            .collect();
        if let Some(cards) = cards
            && let Ok(Some(change)) = prepare(s, p, Loadout::Edit(&[], &cards))
        {
            change.apply(w, actor);
        }
    }
    choice.next
}

pub(crate) fn adopt(w: &mut WorldMut<'_>, actor: PlayerId, gov: GovernmentKind) {
    let r = w.rules();
    let s = w.state();
    let turn = s.turn();
    let p = s.players().get(actor).unwrap();
    let prior = crate::economy::power::pending_supply(s, actor);
    let turns = anarchy_turns(p, gov);
    let previous = assignments(s, p);
    let former = p.government;
    if former.is_some() {
        projects::retract(w, actor, &r.government(former).modifiers);
    }
    // ClearPolicies uses the original order. Only the later restoration
    // follows the cost-sorted list.
    for &(_, card) in &previous {
        clear_card(w, actor, card);
    }
    if former.is_some() {
        w.remember_government(actor, r.government(former).tier, former);
    }
    w.remember_government(actor, r.government(gov).tier, gov);
    if turns > 0 {
        w.change_government(
            actor,
            GovernmentKind::NONE,
            turn,
            Some(Anarchy {
                government: gov,
                ends: turn + turns,
                previous,
            }),
        );
        gossip::notify(w, Gossip::Anarchy(gov), actor, None);
        crate::movement::borders::policies(w, actor);
        crate::economy::power::government_changed(w, actor, &prior);
    } else {
        enact(w, actor, gov, previous, &prior);
    }
}

pub(crate) fn restore(w: &mut WorldMut<'_>, actor: PlayerId) -> bool {
    let s = w.state();
    let Some(pending) = s
        .players()
        .get(actor)
        .and_then(|p| p.anarchy.as_ref())
        .filter(|a| a.ends <= s.turn())
    else {
        return false;
    };
    let (gov, previous) = (pending.government, pending.previous.clone());
    let prior = crate::economy::power::pending_supply(w.state(), actor);
    enact(w, actor, gov, previous, &prior);
    true
}

fn enact(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    gov: GovernmentKind,
    previous: Vec<(Slot, PolicyKind)>,
    prior: &[(c6_core::CityId, i32)],
) {
    let turn = w.state().turn();
    w.change_government(actor, gov, turn, None);
    Layout {
        actor,
        previous,
        wonder_slots: None,
    }
    .restore_cards(w);
    crate::economy::power::government_changed(w, actor, prior);
    crate::diplomacy::check_envoys(w, actor);
    for i in 0..w.state().players().slot_count() {
        crate::diplomacy::opinion::governments(w, actor, PlayerId::new(i as u32));
    }
    gossip::notify(w, Gossip::Government(gov), actor, None);
    let tier = w.rules().government(gov).tier;
    super::ages::record(w, actor, super::ages::Moment::GovernmentTier(tier));
    super::boosts::government(w, actor, tier);
}

pub(crate) struct Layout {
    actor: PlayerId,
    previous: Vec<(Slot, PolicyKind)>,
    wonder_slots: Option<Vec<Slot>>,
}
impl Layout {
    pub(crate) fn before(s: &GameState, actor: PlayerId) -> Self {
        let mut layout = Self::before_resolution(s, actor);
        let p = s.players().get(actor).unwrap();
        layout.wonder_slots = Some(SlotPlan::new(s, p).grants(p.additional_policy_slots()));
        layout
    }
    pub(crate) fn before_resolution(s: &GameState, actor: PlayerId) -> Self {
        Self {
            actor,
            previous: assignments(s, s.players().get(actor).unwrap()),
            wonder_slots: None,
        }
    }
    pub(crate) fn rebuild(self, w: &mut WorldMut<'_>) {
        let actor = self.actor;
        self.restore_cards(w);
        review(w, actor, None);
    }
    // A government change within a review also rebuilds slots. Finish
    // that review against the new layout without requesting a second one.
    fn restore_cards(self, w: &mut WorldMut<'_>) {
        let r = w.rules();
        let Self {
            actor,
            mut previous,
            wonder_slots,
        } = self;
        // BuildSlots restores cards in their former slot class, leaving at
        // least one opening even when every previous card would still fit.
        let s = w.state();
        let p = s.players().get(actor).unwrap();
        let plan = SlotPlan::new(s, p);
        let previous_grants = wonder_slots
            .as_deref()
            .unwrap_or(p.additional_policy_slots());
        let grants = plan.after_transfer(r, previous_grants);
        let positions = plan.positions(&grants);
        let mut cards = Vec::new();
        let mut rejected = p.rejected_policies;
        let mut lost = [false; 4];
        if let Some(before) = &wonder_slots {
            // RemoveModifiedPolicySlot retracts the entire original class.
            for &slot in before {
                lost[slot as usize] = before.iter().filter(|&&k| k == slot).count()
                    > grants.iter().filter(|&&k| k == slot).count();
            }
        }
        let lost_slot = lost.contains(&true);
        // Adoption cleared the old cards before changing government. A
        // changed slot count instead needs the pre-change assignments,
        // since they may no longer fit in the new layout.
        if !p.active_policies.is_empty() {
            for &(_, card) in previous.iter().filter(|(kind, _)| lost[*kind as usize]) {
                clear_card(w, actor, card);
            }
            for &(_, card) in previous.iter().filter(|(kind, _)| !lost[*kind as usize]) {
                clear_card(w, actor, card);
            }
        }
        previous.sort_by_key(|&(_, card)| {
            std::cmp::Reverse(r.policy(card).prereq_civic.map(|k| r.civic(k).cost))
        });
        let s = w.state();
        let p = s.players().get(actor).unwrap();
        for position in positions.iter().copied() {
            if positions.len() - cards.len() < 2 {
                break;
            }
            if lost[position.slot as usize] {
                continue;
            }
            if let Some(&(_, card)) = previous
                .iter()
                .filter(|(kind, _)| *kind == position.slot)
                .nth(position.index as usize)
            {
                if !eligible(s, p, r.policy(card)) {
                    if matches!(r.policy(card).restriction, c6_rules::PolicyRestriction::Government(g) if p.government != g)
                    {
                        rejected.insert(card.index());
                    }
                    continue;
                }
                cards.push(PolicyPlacement {
                    position,
                    policy: card,
                });
            }
        }
        w.restore_policy_loadout(actor, grants, &cards, lost_slot, rejected);
        crate::movement::borders::policies(w, actor);
    }
}

pub(crate) fn changes_slots(def: &c6_rules::WonderDef) -> bool {
    use c6_rules::Channel::*;
    def.modifiers.iter().any(|m| {
        matches!(
            m.channel,
            MilitarySlots | EconomicSlots | DiplomaticSlots | WildcardSlots | MilitaryToWildcard
        )
    })
}
pub(crate) fn city_slots(s: &GameState, city: c6_core::CityId) -> bool {
    let r = s.rules();
    r.wonders
        .iter()
        .any(|def| s.operating_wonder_city(def.kind) == Some(city) && changes_slots(def))
}

/// A Plaza building unlocks the government most recently selected in its
/// tier. A player who skipped that tier uses the current government.
pub(crate) fn unlock_legacy(r: &CompiledRules, p: &mut crate::state::Player, tier: u8) {
    let last = p.last_governments[usize::from(tier - 1)];
    let gov = if last.is_some() { last } else { p.government };
    if gov.is_some()
        && r.policies
            .iter()
            .any(|d| d.restriction == c6_rules::PolicyRestriction::Legacy(gov))
        && p.government_legacies.insert(gov.index())
    {
        p.last_policy_change = None;
        p.policy_unlocked_this_turn = true;
    }
}

/// Destruction retracts unlocked cards of the building's tier. Losing an
/// active legacy opens its slot without granting a government change.
pub(crate) fn lose_legacy(w: &mut WorldMut<'_>, owner: PlayerId, tier: u8) {
    if w.lose_government_legacy(owner, tier) {
        crate::movement::borders::policies(w, owner);
    }
}
