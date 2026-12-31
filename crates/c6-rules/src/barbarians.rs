//! Gathering Storm tribes and optional Barbarian Clans.
mod clans;
use crate::Ruleset;
use c6_core::BitMask128;
pub use clans::{ClanDeal, ClanKind, ClanRules};

/// Stock GlobalParameters, Technologies and Civics. The XP2 gameplay
/// updates leave these free research entries and the 50% share unchanged.
#[derive(Clone, Copy, Debug)]
pub struct ResearchSharing {
    pub free_techs: BitMask128,
    pub free_civics: BitMask128,
}

impl ResearchSharing {
    pub(crate) fn compile(rules: &Ruleset) -> Self {
        let mut free_techs = BitMask128::EMPTY;
        let mut free_civics = BitMask128::EMPTY;
        for t in &rules.techs {
            if t.barbarian_free {
                free_techs.insert(t.kind.index());
            }
        }
        for c in &rules.civics {
            if c.barbarian_free {
                free_civics.insert(c.kind.index());
            }
        }
        Self {
            free_techs,
            free_civics,
        }
    }

    pub fn threshold(living_majors: usize) -> usize {
        const BARBARIAN_TECH_PERCENT: usize = 50;
        ((living_majors * BARBARIAN_TECH_PERCENT + 50) / 100).max(1)
    }
}

/// Standard speed. Improvements.DispersalGold plus the human major
/// leader modifier BARBARIAN_CAMP_GOLD_SCALING.
pub fn dispersal_gold(human: Option<crate::Difficulty>) -> i64 {
    let steps = human.unwrap_or_default() as i64 - crate::Difficulty::Prince as i64;
    50 - 5 * steps
}

use crate::{Difficulty, UnitDef};
use c6_core::UnitKind;
use serde::{Deserialize, Serialize};

/// Stock tribes and their alternate definitions in Clans mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TribeKind {
    Naval,
    Cavalry,
    Melee,
    Clan(ClanKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TribeName {
    pub kind: TribeKind,
    /// One-based position within this tribe type's name list.
    pub number: u8,
}

/// Expansion2_GlobalParameters. The cooldown belongs to the spotted player
/// and is shared by every camp.
pub fn raid_delay(difficulty: Difficulty) -> u32 {
    18u32.saturating_sub(3 * difficulty as u32)
}

impl TribeName {
    pub const NAMES_PER_KIND: u8 = 10;

    pub fn ranged_percent(self) -> u32 {
        if let TribeKind::Clan(k) = self.kind {
            k.stats().0
        } else if self.kind == TribeKind::Naval && self.number == 2 {
            100
        } else {
            25
        }
    }

    pub fn attack_boldness(self) -> i32 {
        if let TribeKind::Clan(k) = self.kind {
            k.stats().3
        } else {
            25
        }
    }

    pub fn raid_boldness(self) -> i32 {
        if let TribeKind::Clan(k) = self.kind {
            k.stats().2
        } else if self.kind == TribeKind::Naval && self.number == 3 {
            100
        } else {
            10
        }
    }
}

/// Stock unit tags overlap. For example a Ranger can be recruited as
/// recon, ranged or mobile ranged. A promotion class cannot express this.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecruitTag {
    AntiCavalry,
    Recon,
    Melee,
    Ranged,
    MobileRanged,
    LightCavalry,
    HeavyCavalry,
    Siege,
    BatteringRam,
    NavalMelee,
    NavalRanged,
    HeavyChariot,
}

const TAGS: usize = RecruitTag::HeavyChariot as usize + 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecruitTags(u16);

impl RecruitTags {
    /// Intersection of TypeTags with the tribe build map and XP2 MajorCivOnly.
    pub(crate) fn stock(key: &str) -> Self {
        use RecruitTag::*;
        let tags: &[RecruitTag] = match key {
            "spearman" | "pikeman" | "pike_and_shot" | "at_crew" | "modern_at" => &[AntiCavalry],
            "scout" | "spec_ops" => &[Recon],
            "skirmisher" => &[Recon, MobileRanged],
            "ranger" => &[Recon, MobileRanged, Ranged],
            "warrior"
            | "swordsman"
            | "man_at_arms"
            | "musketman"
            | "line_infantry"
            | "infantry"
            | "mechanized_infantry" => &[Melee],
            "slinger" | "archer" | "crossbowman" | "field_cannon" | "machine_gun" => &[Ranged],
            "barbarian_horse_archer" => &[MobileRanged],
            "barbarian_horseman" | "horseman" | "courser" | "cavalry" | "helicopter" => {
                &[LightCavalry]
            }
            "heavy_chariot" | "tank" | "modern_armor" => &[HeavyCavalry, HeavyChariot],
            "knight" | "cuirassier" => &[HeavyCavalry],
            "catapult" | "trebuchet" | "bombard" | "artillery" | "rocket_artillery" => &[Siege],
            "battering_ram" => &[BatteringRam],
            "galley" | "caravel" | "ironclad" | "destroyer" => &[NavalMelee],
            "quadrireme" | "frigate" | "privateer" | "battleship" | "submarine"
            | "missile_cruiser" | "nuclear_submarine" => &[NavalRanged],
            _ => &[],
        };
        Self(tags.iter().fold(0, |mask, &tag| mask | 1 << tag as u8))
    }

    pub fn contains(self, tag: RecruitTag) -> bool {
        self.0 & (1 << tag as u8) != 0
    }
}

#[derive(Clone, Debug)]
pub struct TribeRoster([Vec<UnitKind>; TAGS]);

impl TribeRoster {
    pub(crate) fn compile(rules: &Ruleset) -> Self {
        Self(std::array::from_fn(|i| {
            let mut kinds: Vec<_> = rules
                .units
                .iter()
                .filter(|u| u.recruit_tags.0 & (1 << i) != 0)
                .map(|u| u.kind)
                .collect();
            // FindBestAvailableUnit retains the first definition on a tie.
            kinds.sort_by_key(|&k| std::cmp::Reverse(rules.unit(k).melee));
            kinds
        }))
    }

    /// Only research gates apply after tribe eligibility. In particular,
    /// strategic stockpiles and the city production filters do not apply.
    pub fn best<'a>(
        &self,
        rules: &'a Ruleset,
        tag: RecruitTag,
        techs: BitMask128,
        civics: BitMask128,
    ) -> Option<&'a UnitDef> {
        self.0[tag as usize]
            .iter()
            .map(|&k| rules.unit(k))
            .find(|u| {
                u.prereq_tech.is_none_or(|t| techs.contains(t.index()))
                    && u.prereq_civic.is_none_or(|c| civics.contains(c.index()))
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttackForce {
    pub interval: u16,
    /// Melee, ranged, siege and support, in recruitment order.
    pub slots: [(RecruitTag, u8); 4],
}

impl AttackForce {
    /// XP2 AdjustForceNeeded drops slots with no trainable unit. Unit
    /// assignment still tests tags in melee, ranged, support, siege order.
    pub fn available(
        mut self,
        r: &crate::CompiledRules,
        techs: BitMask128,
        civics: BitMask128,
    ) -> Self {
        for (tag, count) in &mut self.slots {
            if *count != 0 && r.tribe_roster.best(r, *tag, techs, civics).is_none() {
                *count = 0;
            }
        }
        self
    }
    pub fn slot(&self, unit: &crate::UnitDef) -> Option<usize> {
        // A clan can already own a unit outside the generic tribe build map.
        let tags = if unit.recruit_tags.0 == 0 {
            clans::claim_tags(&unit.key)
        } else {
            unit.recruit_tags
        };
        [0, 1, 3, 2]
            .into_iter()
            .find(|&i| tags.contains(self.slots[i].0))
    }
}

impl TribeKind {
    pub fn interval(self) -> u16 {
        match self {
            Self::Clan(k) => k.stats().1,
            Self::Naval => 10,
            Self::Cavalry => 25,
            Self::Melee => 15,
        }
    }

    pub fn scout(self) -> RecruitTag {
        if matches!(self, Self::Naval | Self::Clan(ClanKind::Naval)) {
            RecruitTag::NavalMelee
        } else {
            RecruitTag::Recon
        }
    }

    pub fn military(self, ranged: bool) -> RecruitTag {
        use RecruitTag::*;
        match (self, ranged) {
            (Self::Clan(k), ranged) => k.roles()[usize::from(ranged)].unwrap(),
            (Self::Naval, false) => NavalMelee,
            (Self::Naval, true) => NavalRanged,
            (Self::Cavalry, false) => LightCavalry,
            (Self::Cavalry, true) => MobileRanged,
            (Self::Melee, false) => Melee,
            (Self::Melee, true) => Ranged,
        }
    }

    /// BarbarianAttackForces before checking available research and existing recruits.
    pub fn force(self, difficulty: Difficulty, raid: bool) -> AttackForce {
        use Difficulty::*;
        use RecruitTag::*;
        let tier = match difficulty {
            Settler | Chieftain => 0,
            Warlord | Prince | King | Emperor => 1,
            Immortal | Deity => 2,
        };
        let ranged = tier + u8::from(!raid);
        let siege = match self {
            Self::Clan(k) => return k.force_family().force(difficulty, raid),
            Self::Melee => Siege,
            Self::Cavalry => HeavyCavalry,
            Self::Naval => NavalRanged,
        };
        // HighDifficultyCavalryAttack requests CLASS_HORSE_ARCHER.
        // No stock unit has that tag, so AdjustForceNeeded clears that slot.
        let siege_count = if raid || (self == Self::Cavalry && tier == 2) {
            0
        } else {
            1 + u8::from(tier == 2)
        };
        let support = !raid && self == Self::Melee && tier > 0;
        AttackForce {
            interval: if tier == 2 { 1 } else { 2 },
            slots: [
                (self.military(false), ranged + 1),
                (self.military(true), ranged),
                (siege, siege_count),
                (BatteringRam, u8::from(support)),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tribal_build_map_rejects_domrey_and_other_civilization_units() {
        let r = crate::stock_rules();
        for leader in &r.leaders {
            for unlock in &leader.unlocks {
                if let crate::Unlock::Unit(kind, _) = unlock {
                    assert!(
                        r.tribe_roster.0.iter().all(|units| !units.contains(kind)),
                        "tribal recruitment includes {}",
                        r.unit(*kind).key
                    );
                }
            }
        }
        let siege = r.units.iter().find(|d| d.key == "khmer_domrey").unwrap();
        let mut techs = BitMask128::EMPTY;
        techs.insert(siege.prereq_tech.unwrap().index());
        let best = r
            .tribe_roster
            .best(r, RecruitTag::Siege, techs, BitMask128::EMPTY)
            .unwrap();
        assert_eq!(best.key, "trebuchet");
    }

    #[test]
    fn eligibility_and_strength_follow_the_tribe_build_map() {
        use RecruitTag::*;
        let r = crate::stock_rules();
        assert_eq!(
            r.tribe_roster.0.each_ref().map(Vec::len),
            [5, 4, 7, 6, 3, 5, 5, 5, 1, 4, 7, 3]
        );
        let best = |tag, techs, civics| {
            r.tribe_roster
                .best(r, tag, techs, civics)
                .map(|u| u.key.as_str())
        };
        let none = BitMask128::EMPTY;
        let start = r.barbarian_research.free_techs;
        assert_eq!(best(AntiCavalry, none, none), None);
        for (tag, name) in [
            (AntiCavalry, "spearman"),
            (Recon, "scout"),
            (LightCavalry, "barbarian_horseman"),
            (MobileRanged, "barbarian_horse_archer"),
            (Ranged, "slinger"),
            (NavalRanged, "quadrireme"),
        ] {
            assert_eq!(best(tag, start, none), Some(name));
        }
        let mut techs = start;
        techs.insert(c6_core::TechKind::Rifling.index());
        for tag in [Ranged, MobileRanged, Recon] {
            assert_eq!(best(tag, techs, none), Some("ranger"));
        }
        let all = BitMask128(u128::MAX);
        assert_eq!(best(NavalRanged, start, all), Some("privateer"));
        assert_eq!(best(NavalRanged, all, all), Some("nuclear_submarine"));
        assert_eq!(best(Melee, all, all), Some("mechanized_infantry"));
    }

    #[test]
    fn raid_and_attack_difficulty_boundaries_and_tag_exceptions() {
        use Difficulty::*;
        let counts =
            |kind: TribeKind, difficulty, raid| kind.force(difficulty, raid).slots.map(|(_, n)| n);
        for kind in [TribeKind::Melee, TribeKind::Naval, TribeKind::Cavalry] {
            assert_eq!(counts(kind, Chieftain, true), [1, 0, 0, 0]);
            assert_eq!(counts(kind, Warlord, true), [2, 1, 0, 0]);
            assert_eq!(counts(kind, Emperor, true), [2, 1, 0, 0]);
            assert_eq!(counts(kind, Immortal, true), [3, 2, 0, 0]);
        }
        assert_eq!(counts(TribeKind::Melee, Deity, false), [4, 3, 2, 1]);
        assert_eq!(counts(TribeKind::Cavalry, Deity, false), [4, 3, 0, 0]);
        assert_eq!(counts(TribeKind::Naval, Prince, false), [3, 2, 1, 0]);
    }
}
