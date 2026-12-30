//! BuildSlots uses physical order when deciding which position stays open.
use super::*;
use Slot::{Diplomatic, Economic, Military, Wildcard};
use c6_rules::Channel::*;
use crate::state::PolicyPosition;

const CLASSES: [Slot; 4] = [Military, Economic, Diplomatic, Wildcard];

pub(super) struct SlotPlan {
    base: Option<[u8; 4]>,
    added: [u8; 4],
    congress: i8,
    military: u8,
    diplomatic: bool,
}

impl SlotPlan {
    pub(super) fn new(r: &CompiledRules, s: &GameState, p: &Player) -> Self {
        let bonus = |channel| {
            crate::modifiers::sum_i32(
                r,
                s,
                c6_rules::TargetKind::Player,
                channel,
                &crate::modifiers::EvalContext::for_player(p.id),
            )
            .clamp(0, 255) as u8
        };
        let base = p.government.is_some().then(|| {
            let g = r.government(p.government);
            [
                g.military_slots,
                g.economic_slots,
                g.diplomatic_slots,
                g.wildcard_slots,
            ]
        });
        let congress = match crate::diplomacy::congress::major_effects(s, p.id)
            .and_then(|c| c.outcome(crate::state::congress::Target::Government(p.government)))
        {
            Some(true) => 1,
            Some(false) => -1,
            None => 0,
        };
        Self {
            base,
            added: [MilitarySlots, EconomicSlots, DiplomaticSlots, WildcardSlots].map(bonus),
            congress,
            military: bonus(MilitaryToWildcard),
            diplomatic: bonus(AllDiplomaticToWildcard) > 0,
        }
    }

    pub(super) fn counts(&self) -> [u8; 4] {
        let Some(base) = self.base else { return [0; 4] };
        let [m, e, d, w] = std::array::from_fn(|i| base[i].saturating_add(self.added[i]));
        let military = m.min(self.military);
        let diplomatic = if self.diplomatic { d } else { 0 };
        [
            m - military,
            e,
            d - diplomatic,
            w.saturating_add_signed(self.congress)
                .saturating_add(military)
                .saturating_add(diplomatic),
        ]
    }

    // XP2 removes the first matching grant even when a leader and a wonder
    // both supplied the same class. A restored grant goes to the back.
    pub(super) fn grants(&self, old: &[Slot]) -> Vec<Slot> {
        let mut grants = old.to_vec();
        for slot in CLASSES {
            let have = grants.iter().filter(|&&k| k == slot).count();
            let need = usize::from(self.added[slot as usize]);
            for _ in need..have {
                grants.remove(grants.iter().position(|&k| k == slot).unwrap());
            }
            grants.extend(std::iter::repeat_n(slot, need.saturating_sub(have)));
        }
        grants
    }

    // On transfer multiple operating wonders may arrive together. City
    // buildings are restored in collection order, independently of class.
    pub(super) fn after_transfer(&self, r: &CompiledRules, old: &[Slot]) -> Vec<Slot> {
        let mut grants = self.grants(old);
        if grants.len() > old.len() + 1 {
            grants[old.len()..].sort_by_key(|&slot| {
                let channel =
                    [MilitarySlots, EconomicSlots, DiplomaticSlots, WildcardSlots][slot as usize];
                r.wonders
                    .iter()
                    .find(|w| w.modifiers.iter().any(|m| m.channel == channel))
                    .map(|w| w.collection_index)
            });
        }
        grants
    }

    pub(super) fn positions(&self, grants: &[Slot]) -> Vec<PolicyPosition> {
        let Some(base) = self.base else {
            return Vec::new();
        };
        let mut slots: Vec<_> = CLASSES
            .into_iter()
            .zip(base)
            .flat_map(|(k, n)| std::iter::repeat_n(k, n as usize))
            .collect();
        slots.extend_from_slice(grants);
        if self.congress > 0 {
            slots.push(Wildcard);
        } else if self.congress < 0
            && let Some(i) = slots.iter().position(|&k| k == Wildcard)
        {
            slots.remove(i);
        }
        for (slot, n) in [
            (Military, self.military),
            (Diplomatic, if self.diplomatic { u8::MAX } else { 0 }),
        ] {
            for _ in 0..n {
                let Some(i) = slots.iter().rposition(|&k| k == slot) else {
                    break;
                };
                slots.remove(i);
                slots.push(Wildcard);
            }
        }
        let mut counts = [0; 4];
        slots
            .into_iter()
            .map(|slot| {
                let index = counts[slot as usize];
                counts[slot as usize] += 1;
                PolicyPosition { slot, index }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_duplicate_is_removed_and_recapture_appends_before_congress() {
        let mut plan = SlotPlan {
            base: Some([1, 1, 0, 0]),
            added: [1, 0, 0, 1],
            congress: 1,
            military: 0,
            diplomatic: false,
        };
        let kept = plan.grants(&[Military, Wildcard, Military]);
        assert_eq!(kept, [Wildcard, Military]);
        plan.added[0] += 1;
        let regained = plan.grants(&kept);
        assert_eq!(regained, [Wildcard, Military, Military]);
        let classes = |p: &SlotPlan| {
            p.positions(&regained)
                .into_iter()
                .map(|a| a.slot)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            classes(&plan),
            [Military, Economic, Wildcard, Military, Military, Wildcard]
        );
        plan.congress = -1;
        plan.military = 1;
        assert_eq!(classes(&plan), [Military, Economic, Military, Wildcard]);
        assert_eq!(plan.counts(), [2, 1, 0, 1]);
    }
}
