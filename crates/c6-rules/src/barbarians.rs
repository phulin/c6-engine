//! Gathering Storm, standard game with Barbarian Clans disabled.
use crate::Ruleset;
use c6_core::BitMask128;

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
