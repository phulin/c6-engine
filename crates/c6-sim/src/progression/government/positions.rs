//! A card can occupy its own class or a wildcard. Rebuilding a government
//! consults the occupied class, so a wildcard assignment must survive expiry.
use super::*;
use crate::state::{PolicyPlacement, PolicyPosition};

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

pub fn placements(s: &GameState, p: &Player) -> Vec<PolicyPlacement> {
    let r = s.rules();
    if p.policy_positions().len() != p.active_policies.len() {
        // Scenario writers can supply a legacy card list without positions.
        return automatic(r, policy_slots(s, p), &p.active_policies).unwrap_or_default();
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
    Edit(&'a [PolicyPosition], &'a [PolicyPlacement]),
}

pub(crate) struct PolicyChange {
    slots: Vec<PolicyPlacement>,
    clear: Vec<PolicyKind>,
    enact: Vec<PolicyPlacement>,
    price: i64,
}

pub(crate) fn prepare(
    s: &GameState,
    p: &Player,
    loadout: Loadout<'_>,
) -> Result<Option<PolicyChange>, &'static str> {
    let r = s.rules();
    if p.government.is_none() {
        return Err("no government");
    }
    let plan = SlotPlan::new(s, p);
    let limits = plan.counts();
    let validate = |entry: PolicyPlacement| {
        let PolicyPlacement { policy, position } = entry;
        let def = r.policies.get(policy.index()).ok_or("unknown policy")?;
        if !eligible(s, p, def) {
            return Err("policy is unavailable");
        }
        if position.slot == Slot::GreatPerson
            || position.index >= limits[position.slot as usize]
            || position.slot != Slot::Wildcard && position.slot != def.slot
        {
            return Err("invalid policy position");
        }
        Ok(())
    };
    let previous = placements(s, p);
    let order = plan.positions(&plan.grants(p.additional_policy_slots()));
    let (mut next, clear, enact) = match loadout {
        Loadout::Edit(clear, add) => {
            let mut next = previous;
            let mut removed = Vec::new();
            for position in clear {
                if let Some(index) = next.iter().position(|a| a.position == *position) {
                    removed.push(next.remove(index).policy);
                }
            }
            let mut accepted = Vec::new();
            // SlotPolicy checks the incoming card before retracting the
            // occupant. A later addition can reuse the displaced card.
            for &entry in add {
                if validate(entry).is_err() || next.iter().any(|a| a.policy == entry.policy) {
                    continue;
                }
                accepted.push(entry);
                next.retain(|a| a.position != entry.position);
                next.push(entry);
            }
            // MULTI_POLICY_CHANGE marks the change on every clear request,
            // even for an empty slot. Only successful additions count. Unlock
            // purchases are separate commands on this path.
            if clear.is_empty() && accepted.is_empty() {
                return Ok(None);
            }
            next.sort_unstable_by_key(|p| order.iter().position(|&pos| pos == p.position));
            return Ok(Some(PolicyChange {
                slots: next,
                clear: removed,
                enact: accepted,
                price: 0,
            }));
        }
        full => {
            let next = match full {
                Loadout::Auto(cards) => automatic(r, limits, cards)?,
                Loadout::Explicit(cards) => cards.to_vec(),
                Loadout::Edit(..) => unreachable!(),
            };
            let clear: Vec<_> = previous
                .iter()
                .filter(|a| !next.contains(a))
                .map(|a| a.policy)
                .collect();
            let enact: Vec<_> = next
                .iter()
                .filter(|a| !previous.contains(a))
                .copied()
                .collect();
            (next, clear, enact)
        }
    };
    if next.len() > capacity(limits) {
        return Err("too many policy cards");
    }
    // Store the physical layout separately. CivicsCommand processes
    // the two lists in request order, even for a same-slot re-enactment.
    next.sort_unstable_by_key(|p| order.iter().position(|&pos| pos == p.position));
    for (i, &PolicyPlacement { policy, position }) in next.iter().enumerate() {
        if enact.contains(&next[i]) {
            validate(next[i])?;
        }
        if next[..i]
            .iter()
            .any(|prev| prev.position == position || prev.policy == policy)
        {
            return Err("duplicate policy card or position");
        }
    }
    if clear.is_empty() && enact.is_empty() {
        return Ok(None);
    }
    // A partial list can be completed later without stranding an open slot.
    if p.last_policy_change == Some(s.turn()) && p.active_policies.len() >= capacity(limits) {
        return Err("policies already changed this turn");
    }
    let price = policy_unlock_cost(s, p.id);
    if price > 0 && p.gold < price {
        return Err("insufficient gold to unlock policies");
    }
    Ok(Some(PolicyChange {
        slots: next,
        clear,
        enact,
        price,
    }))
}

pub fn validate_policies(
    s: &GameState,
    actor: PlayerId,
    cards: &[PolicyKind],
) -> Result<(), &'static str> {
    let p = s.players().get(actor).ok_or("unknown player")?;
    prepare(s, p, Loadout::Auto(cards)).map(|_| ())
}

impl PolicyChange {
    pub(crate) fn apply(self, w: &mut WorldMut<'_>, actor: PlayerId) {
        let r = w.rules();
        let turn = w.state().turn();
        let prior = crate::economy::power::pending_supply(w.state(), actor);
        let mut active = placements(w.state(), w.state().players().get(actor).unwrap());
        let retract = |w: &mut WorldMut<'_>, k| {
            retract_policy_modifiers(w, actor, k);
            w.remove_active_policy(actor, k);
        };
        for k in self.clear {
            retract(w, k);
            active.retain(|a| a.policy != k);
        }
        for entry in self.enact {
            let kind = entry.policy;
            w.enact_policy(actor, kind);
            if let Some(i) = active.iter().position(|a| a.position == entry.position) {
                retract(w, active.remove(i).policy);
            }
            active.push(entry);
            w.set_policy_slots(actor, &active);
            crate::economy::building_policies::attach(w, actor, kind);
            if kind == PolicyKind::MusicCensorship {
                crate::movement::borders::block_rock_bands(w, actor);
            }
            if gossip::current(w.state(), actor, None, r.policy(kind).prereq_civic) {
                gossip::notify(w, Gossip::Policy(kind), actor, None);
            }
        }
        w.apply_policy_change(actor, self.price, turn, &self.slots);
        crate::movement::borders::refresh_minor_access(w);
        crate::economy::power::government_changed(w, actor, &prior);
    }
}
