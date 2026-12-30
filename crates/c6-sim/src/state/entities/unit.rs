//! Authoritative field unit state and promotion thresholds.
use super::{PlayerId, PlotId, ReligionId, StandingOrder, UnitId, UnitKind};
use c6_core::MovementPoints;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    #[serde(default)]
    pub tribe: Option<c6_core::TribeId>,
    pub id: UnitId,
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub plot: PlotId,
    pub hp: i16,
    pub movement: MovementPoints,
    pub movement_start: MovementPoints,
    #[serde(default)]
    pub escort: Option<c6_core::EscortId>,
    pub has_moved: bool,
    /// The formation may still attack but cannot take another movement step.
    pub moved_into_zoc: bool,
    pub attacks_remaining: u8,
    /// Great Person actions or works, otherwise the unit’s ordinary charges.
    pub charges: u8,
    pub xp: u16,
    pub level: u8,
    pub promotions: c6_core::BitMask192,
    #[serde(default)]
    pub promotion_choices: Option<[c6_core::PromotionKind; 3]>,
    #[serde(default)]
    pub formation: c6_rules::MilitaryFormation,
    pub fortified_turns: u8,
    pub embarked: bool,
    /// Combat strength lost to this unit's fuel deficit at activation.
    pub fuel_penalty: i32,
    pub standing_order: StandingOrder,
    /// The pending move must avoid tiles where an enemy can capture the unit.
    #[serde(default)]
    pub avoid_capture: bool,
    pub acted_this_turn: bool,
    /// Set on activation and sampled again on movement or combat. FinishMoves
    /// and subsequent promotion changes leave this turn's eligibility alone.
    pub eligible_to_heal: bool,
    /// Religion carried by religious units (Missionary/Apostle).
    pub religion: Option<ReligionId>,
}

impl Unit {
    pub const MAX_HP: i16 = 100;

    pub fn restore_movement(&mut self, allowance: MovementPoints) {
        self.movement = allowance;
        self.movement_start = allowance;
        self.has_moved = false;
        self.moved_into_zoc = false;
        self.acted_this_turn = false;
    }

    /// Negative damage heals. The caller resolves a lethal hit and removal.
    pub fn change_damage(&mut self, amount: i16) {
        self.hp = self.hp.saturating_sub(amount).min(Self::MAX_HP);
    }

    /// A Great Person has a separate build allowance. Repair preserves it
    /// and spending it retires the individual, so it stays at its initial
    /// value for the entire lifetime of the unit.
    pub fn build_charges(&self, rules: &c6_rules::CompiledRules) -> u8 {
        let def = rules.unit(self.kind);
        if !def.build_charges {
            0
        } else if def.great_person {
            def.charges
        } else {
            self.charges
        }
    }

    #[inline]
    pub fn has_promotion(&self, kind: c6_core::PromotionKind) -> bool {
        self.promotions.contains(kind.index())
    }

    #[inline]
    pub fn xp_for_next_level(&self) -> u16 {
        // Civ VI standard promotion thresholds: 15, 45, 90, 150, ... (15 * n*(n+1)/2)
        let next = self.level as u16 + 1;
        15u16.saturating_mul(next).saturating_mul(next + 1) / 2
    }

    #[inline]
    pub fn can_promote(&self) -> bool {
        self.xp >= self.xp_for_next_level()
    }
}

impl super::Player {
    /// Imported civilization unlocks can exist without a playable leader definition.
    pub fn unit_replacement(&self, r: &c6_rules::CompiledRules, base: UnitKind) -> UnitKind {
        if let Some(leader) = r.leader(self.leader) {
            return leader.unit(base);
        }
        self.unique_units
            .iter_ones()
            .filter_map(|i| r.units.get(i))
            .find(|d| d.civilization_replacement.is_some_and(|(_, k)| k == base))
            .map_or(base, |d| d.kind)
    }

    #[inline]
    pub fn unit_built_count(&self, kind: c6_core::UnitKind) -> u16 {
        self.unit_counts.get(kind.index()).copied().unwrap_or(0)
    }
}
