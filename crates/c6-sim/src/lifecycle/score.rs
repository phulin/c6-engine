//! XP2 Player::Scoring and the enabled ScoringLineItems.
use crate::state::{GameState, PlayerKind};
use c6_core::PlayerId;

/// Raw counts before line-item multipliers. Completed wonders also count
/// as buildings. Research counts include each repeat completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScoreBreakdown {
    pub cities: u32,
    pub population: u32,
    pub specialty_districts: u32,
    pub buildings: u32,
    pub wonders: u32,
    pub great_people: u32,
    pub beliefs: u32,
    pub foreign_conversions: u32,
    pub technologies: u32,
    pub civics: u32,
    pub era_score: u32,
}

impl ScoreBreakdown {
    pub fn total(self) -> i32 {
        (5 * self.cities
            + self.population
            + 2 * self.specialty_districts
            + self.buildings
            + 15 * self.wonders
            + 5 * self.great_people
            + 5 * self.beliefs
            + 2 * self.foreign_conversions
            + 2 * self.technologies
            + 3 * self.civics
            + self.era_score) as i32
    }
}

/// Player::Scoring::GetScore uses the cached total only during its own
/// game turn. A player still waiting for activation contributes live counts.
pub fn victory_score(s: &GameState, id: PlayerId) -> i32 {
    if let Some(p) = s.players().get(id)
        && p.score_turn == Some(s.turn())
    {
        return p.score;
    }
    live_score(s, id).total()
}

/// Recalculate from current ownership and history without updating the cache.
pub fn live_score(s: &GameState, id: PlayerId) -> ScoreBreakdown {
    let Some(p) = s.players().get(id) else {
        return ScoreBreakdown::default();
    };
    let mut score = ScoreBreakdown {
        technologies: p.techs.count() + p.repeated_techs,
        civics: p.civics.count() + p.repeated_civics,
        ..Default::default()
    };
    if p.kind == PlayerKind::Major {
        score.era_score = p.ages.era_score;
    }
    for c in p.cities.iter().filter_map(|&cid| s.cities().get(cid)) {
        score.cities += 1;
        score.population += u32::from(c.population);
        score.buildings += c.buildings.count();
        score.specialty_districts += city_specialties(s, p, c);
    }
    score.wonders = wonders(s, id);
    score.buildings += score.wonders;
    score.great_people = great_people(s, id);
    if let Some(faith) = p.religion
        && let Some(rel) = s.religions().get(faith)
    {
        score.beliefs = u32::from(rel.belief_count());
        score.foreign_conversions = s
            .cities()
            .iter()
            .filter(|(_, c)| c.owner != id && c.majority_religion() == Some(faith))
            .count() as u32;
    }
    score
}

pub(crate) fn wonders(s: &GameState, id: PlayerId) -> u32 {
    s.rules()
        .wonders
        .iter()
        .filter(|w| {
            s.wonder_city(w.kind)
                .and_then(|cid| s.cities().get(cid))
                .is_some_and(|c| c.owner == id)
        })
        .count() as u32
}

pub(crate) fn great_people(s: &GameState, id: PlayerId) -> u32 {
    s.great_people()
        .past
        .iter()
        .filter(|entry| entry.recipient.is_some_and(|(owner, _)| owner == id))
        .count() as u32
}

pub(crate) fn city_specialties(
    s: &GameState,
    p: &crate::state::Player,
    c: &crate::state::City,
) -> u32 {
    let r = s.rules();
    let mut count = 0;
    for d in c
        .districts
        .iter()
        .filter_map(|&did| s.districts().get(did))
        .filter(|d| d.completed)
    {
        let def = r.district(d.kind);
        count += u32::from(def.specialty);
        // Stats also queries the base class using this owner's replacement.
        if p.unique_districts.contains(d.kind.index())
            && def.replaces.is_some_and(|base| r.district(base).specialty)
        {
            count += 1;
        }
    }
    count
}
