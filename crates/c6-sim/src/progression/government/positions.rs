//! A card can occupy its own class or a wildcard. Rebuilding a government
//! consults the occupied class, so a wildcard assignment must survive expiry.
use super::*;
use c6_state::{PolicyPlacement, PolicyPosition};

fn automatic(
    r: &CompiledRules,
    limits: [u8; 4],
    cards: &[PolicyKind],
) -> Result<Vec<PolicyPlacement>, &'static str> {
    let mut counts = [0u8; 4];
    let mut result = Vec::with_capacity(cards.len());
    for &policy in cards {
        let native = r.policies.get(policy.index()).ok_or("unknown policy")?.slot;
        let slot =
            if native == Slot::GreatPerson || counts[native as usize] >= limits[native as usize] {
                Slot::Wildcard
            } else {
                native
            };
        let i = slot as usize;
        if counts[i] >= limits[i] {
            return Err("no matching or wildcard slot available");
        }
        result.push(PolicyPlacement {
            position: PolicyPosition {
                slot,
                index: counts[i],
            },
            policy,
        });
        counts[i] += 1;
    }
    Ok(result)
}

pub fn placements(r: &CompiledRules, s: &GameState, p: &Player) -> Vec<PolicyPlacement> {
    if p.policy_positions().len() != p.active_policies.len() {
        // Scenario writers can supply a legacy card list without positions.
        return automatic(r, policy_slots(r, s, p), &p.active_policies).unwrap_or_default();
    }
    p.active_policies
        .iter()
        .zip(p.policy_positions())
        .map(|(&policy, &position)| PolicyPlacement { position, policy })
        .collect()
}

pub(crate) enum Loadout<'a> {
    Auto(&'a [PolicyKind]),
    Explicit(&'a [PolicyPlacement]),
}

pub(crate) fn prepare(
    r: &CompiledRules,
    s: &GameState,
    p: &Player,
    loadout: Loadout<'_>,
) -> Result<Option<(Vec<PolicyPlacement>, i64)>, &'static str> {
    if p.government.is_none() {
        return Err("no government");
    }
    let plan = SlotPlan::new(r, s, p);
    let limits = plan.counts();
    let size = match loadout {
        Loadout::Auto(a) => a.len(),
        Loadout::Explicit(a) => a.len(),
    };
    if size > capacity(limits) {
        return Err("too many policy cards");
    }
    let mut next = match loadout {
        Loadout::Auto(cards) => automatic(r, limits, cards)?,
        Loadout::Explicit(cards) => cards.to_vec(),
    };
    let order = plan.positions(&plan.grants(p.additional_policy_slots()));
    next.sort_unstable_by_key(|p| order.iter().position(|&pos| pos == p.position));
    for (i, &PolicyPlacement { policy, position }) in next.iter().enumerate() {
        let def = r.policies.get(policy.index()).ok_or("unknown policy")?;
        if !eligible(r, s, p, def) {
            return Err("policy is unavailable or obsolete");
        }
        if position.slot == Slot::GreatPerson
            || position.index >= limits[position.slot as usize]
            || position.slot != Slot::Wildcard && position.slot != def.slot
        {
            return Err("invalid policy position");
        }
        if next[..i]
            .iter()
            .any(|prev| prev.position == position || prev.policy == policy)
        {
            return Err("duplicate policy card or position");
        }
    }
    let previous = placements(r, s, p);
    if previous.len() == p.active_policies.len() && previous == next {
        return Ok(None);
    }
    // A partial list can be completed later without stranding an open slot.
    if p.last_policy_change == Some(s.turn()) && p.active_policies.len() >= capacity(limits) {
        return Err("policies already changed this turn");
    }
    let price = policy_unlock_cost(r, s, p.id);
    if price > 0 && p.gold < price {
        return Err("insufficient gold to unlock policies");
    }
    Ok(Some((next, price)))
}

pub fn validate_policies(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    cards: &[PolicyKind],
) -> Result<(), &'static str> {
    let p = s.players().get(actor).ok_or("unknown player")?;
    prepare(r, s, p, Loadout::Auto(cards)).map(|_| ())
}
