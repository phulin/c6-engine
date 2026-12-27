//! Government changes, restored policy slots and the anarchy interval.
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{GovernmentKind, PlayerId, PolicyKind};
use c6_rules::{CompiledRules, PolicySlotKind as Slot};
use c6_state::{Anarchy, GameState, Player, WorldMut};

pub fn policy_available(
    p: &c6_state::Player,
    era: c6_rules::Era,
    def: &c6_rules::PolicyDef,
) -> bool {
    use c6_rules::PolicyRestriction::*;
    def.prereq_civic.is_none_or(|c| p.has_civic(c))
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

pub(crate) fn expire_policies(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let era = world.state().world_era();
    let Some(mut p) = world.player_mut(actor) else {
        return;
    };
    let mut cards = std::mem::take(p.active_policies_mut());
    let before = cards.len();
    cards.retain(|k| policy_available(&p, era, rules.policy(*k)));
    *p.active_policies_mut() = cards;
    if p.active_policies.len() != before {
        p.set_last_policy_change(None);
        p.set_policy_unlocked_this_turn(true);
        crate::movement::borders::policies(rules, world, actor);
    }
}

pub fn policy_slots(rules: &CompiledRules, state: &GameState, p: &c6_state::Player) -> [u8; 4] {
    let actor = p.id;
    if p.government.is_none() {
        return [0; 4];
    }
    let gov = rules.government(p.government);
    let bonus = |channel| {
        crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::Player,
            channel,
            &crate::modifiers::EvalContext::for_player(actor),
        )
        .clamp(0, 255) as u8
    };
    let military_slots = gov
        .military_slots
        .saturating_add(bonus(c6_rules::Channel::MilitarySlots));
    let converted = military_slots.min(bonus(c6_rules::Channel::MilitaryToWildcard));
    let military_slots = military_slots - converted;
    let wildcard_slots = gov
        .wildcard_slots
        .saturating_add(bonus(c6_rules::Channel::WildcardSlots))
        .saturating_add_signed(
            match state
                .congress()
                .outcome(c6_state::congress::Target::Government(p.government))
            {
                Some(true) => 1,
                Some(false) => -1,
                None => 0,
            },
        )
        .saturating_add(converted);
    let economic_slots = gov
        .economic_slots
        .saturating_add(bonus(c6_rules::Channel::EconomicSlots));
    let diplomatic_slots = gov
        .diplomatic_slots
        .saturating_add(bonus(c6_rules::Channel::DiplomaticSlots));
    [
        military_slots,
        economic_slots,
        diplomatic_slots,
        wildcard_slots,
    ]
}

/// Gold in hundredths. XP2 escalates and truncates each speed parameter
/// separately, then rounds the final price down to a multiple of five.
pub fn policy_unlock_cost(rules: &CompiledRules, state: &GameState, actor: PlayerId) -> i64 {
    let Some(p) = state.players().get(actor) else {
        return 0;
    };
    if p.government.is_none()
        || p.policy_unlocked_this_turn
        || p.active_policies.len()
            < policy_slots(rules, state, p)
                .into_iter()
                .map(usize::from)
                .sum::<usize>()
    {
        return 0;
    }
    let progress = crate::economy::actions::progress_percent(rules, state, actor);
    let [max, drop, min] = state
        .game_speed()
        .policy_costs()
        .map(|base| i64::from(base) * (100 + 9 * progress) / 100);
    let elapsed = i64::from(state.turn()) - 1 - p.last_policy_change.map_or(-1, i64::from);
    (max - elapsed * drop).max(min) / 5 * 500
}

fn allocate(slots: &mut [u8; 4], desired: Slot) -> Option<Slot> {
    let slot = if desired == Slot::GreatPerson || slots[desired as usize] == 0 {
        Slot::Wildcard
    } else {
        desired
    };
    let left = &mut slots[slot as usize];
    *left = left.checked_sub(1)?;
    Some(slot)
}

pub fn validate_policies(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    policies: &[PolicyKind],
) -> Result<(), &'static str> {
    let p = state.players().get(actor).ok_or("unknown player")?;
    if p.government.is_none() {
        return Err("no government");
    }
    let mut slots = policy_slots(rules, state, p);
    // A partial command must not strand a player with a mandatory empty slot.
    // After confirming a full loadout the screen closes for the turn.
    if p.last_policy_change == Some(state.turn())
        && p.active_policies != policies
        && p.active_policies.len() >= capacity(slots)
    {
        return Err("policies already changed this turn");
    }
    for (i, &k) in policies.iter().enumerate() {
        if policies[..i].contains(&k) {
            return Err("duplicate policy card");
        }
        let def = rules.policies.get(k.index()).ok_or("unknown policy")?;
        if !policy_available(p, state.world_era(), def) {
            return Err("policy is unavailable or obsolete");
        }
        allocate(&mut slots, def.slot).ok_or("no matching or wildcard slot available")?;
    }
    Ok(())
}

fn capacity(slots: [u8; 4]) -> usize {
    slots.into_iter().map(usize::from).sum()
}

/// FillCivicSlot only blocks when every slot can be filled. Reserve the
/// dedicated slots first so flexible cards never displace required ones.
pub(crate) fn needs_cards(rules: &CompiledRules, s: &GameState, p: &Player) -> bool {
    let slots = policy_slots(rules, s, p);
    let total = capacity(slots);
    if p.active_policies.len() >= total {
        return false;
    }
    let mut available = [0usize; 4];
    for def in &rules.policies {
        if policy_available(p, s.world_era(), def) {
            available[(def.slot as usize).min(3)] += 1;
        }
    }
    (0..3).all(|i| available[i] >= usize::from(slots[i]))
        && available.iter().sum::<usize>() >= total
}

pub fn can_adopt_government(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    gov: GovernmentKind,
) -> Result<(), &'static str> {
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

fn assignments(r: &CompiledRules, s: &GameState, p: &Player) -> Vec<(Slot, PolicyKind)> {
    let mut slots = policy_slots(r, s, p);
    let mut previous: Vec<_> = p
        .active_policies
        .iter()
        .filter_map(|&card| Some((allocate(&mut slots, r.policy(card).slot)?, card)))
        .collect();
    previous.sort_by_key(|&(_, card)| {
        std::cmp::Reverse(r.policy(card).prereq_civic.map(|k| r.civic(k).cost))
    });
    previous
}
pub(crate) fn adopt(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, gov: GovernmentKind) {
    let s = w.state();
    let turn = s.turn();
    let p = s.players().get(actor).unwrap();
    let turns = anarchy_turns(p, gov);
    let previous = assignments(r, s, p);
    if turns > 0 {
        w.player_mut(actor).unwrap().change_government(
            GovernmentKind::NONE,
            turn,
            Some(Anarchy {
                government: gov,
                ends: turn + turns,
                previous,
            }),
        );
        gossip::notify(w, Gossip::Anarchy(gov), actor, None);
        crate::movement::borders::policies(r, w, actor);
    } else {
        enact(r, w, actor, gov, previous);
    }
}

pub(crate) fn restore(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) -> bool {
    let s = w.state();
    let Some(pending) = s
        .players()
        .get(actor)
        .and_then(|p| p.anarchy.as_ref())
        .filter(|a| a.ends <= s.turn())
    else {
        return false;
    };
    enact(r, w, actor, pending.government, pending.previous.clone());
    true
}

fn enact(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    gov: GovernmentKind,
    previous: Vec<(Slot, PolicyKind)>,
) {
    let turn = w.state().turn();
    w.player_mut(actor)
        .unwrap()
        .change_government(gov, turn, None);
    Layout { actor, previous }.rebuild(r, w);
    crate::diplomacy::check_envoys(r, w, actor);
    gossip::notify(w, Gossip::Government(gov), actor, None);
    let tier = r.government(gov).tier;
    super::ages::record_with_rules(r, w, actor, super::ages::Moment::GovernmentTier(tier));
    super::boosts::government(r, w, actor, tier);
}

pub(crate) struct Layout {
    actor: PlayerId,
    previous: Vec<(Slot, PolicyKind)>,
}
impl Layout {
    pub(crate) fn before(r: &CompiledRules, s: &GameState, actor: PlayerId) -> Self {
        Self {
            actor,
            previous: assignments(r, s, s.players().get(actor).unwrap()),
        }
    }
    pub(crate) fn rebuild(self, r: &CompiledRules, w: &mut WorldMut<'_>) {
        let Self { actor, previous } = self;
        // BuildSlots restores cards in their former slot class, leaving at
        // least one opening even when every previous card would still fit.
        let s = w.state();
        let p = s.players().get(actor).unwrap();
        let slots = policy_slots(r, s, p);
        let total = capacity(slots);
        let mut cards = Vec::new();
        for (slot, n) in slots.into_iter().enumerate() {
            for &(_, card) in previous
                .iter()
                .filter(|(kind, _)| *kind as usize == slot)
                .take(n as usize)
            {
                if total - cards.len() < 2 {
                    break;
                }
                if policy_available(p, s.world_era(), r.policy(card)) {
                    cards.push(card);
                }
            }
        }
        {
            let mut p = w.player_mut(actor).unwrap();
            *p.active_policies_mut() = cards;
            p.set_last_policy_change(None);
            p.set_policy_unlocked_this_turn(true);
        }
        crate::movement::borders::policies(r, w, actor);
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
pub(crate) fn city_slots(r: &CompiledRules, s: &GameState, city: c6_core::CityId) -> bool {
    r.wonders
        .iter()
        .any(|def| s.wonder_city(def.kind) == Some(city) && changes_slots(def))
}
