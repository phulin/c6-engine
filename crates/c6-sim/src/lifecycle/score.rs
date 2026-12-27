//! XP2 Player::Scoring and the enabled ScoringLineItems.
use c6_core::PlayerId;
use c6_rules::CompiledRules;
use c6_state::{GameState, PlayerKind};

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
pub fn victory_score(r: &CompiledRules, s: &GameState, id: PlayerId) -> i32 {
    if let Some(p) = s.players().get(id)
        && p.score_turn == Some(s.turn())
    {
        return p.score;
    }
    live_score(r, s, id).total()
}

/// Recalculate from current ownership and history without updating the cache.
pub fn live_score(r: &CompiledRules, s: &GameState, id: PlayerId) -> ScoreBreakdown {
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
        for d in c
            .districts
            .iter()
            .filter_map(|&did| s.districts().get(did))
            .filter(|d| d.completed)
        {
            let def = r.district(d.kind);
            score.specialty_districts += u32::from(def.specialty);
            // Stats also queries the base class using this owner's replacement.
            if p.unique_districts.contains(d.kind.index())
                && def.replaces.is_some_and(|base| r.district(base).specialty)
            {
                score.specialty_districts += 1;
            }
        }
    }
    score.wonders = r
        .wonders
        .iter()
        .filter(|w| {
            s.wonder_city(w.kind)
                .and_then(|cid| s.cities().get(cid))
                .is_some_and(|c| c.owner == id)
        })
        .count() as u32;
    score.buildings += score.wonders;
    score.great_people = s
        .great_people()
        .past
        .iter()
        .filter(|entry| entry.recipient.is_some_and(|(owner, _)| owner == id))
        .count() as u32;
    if let Some(faith) = p.religion
        && let Some(rel) = s.religions().get(faith)
    {
        score.beliefs = [
            rel.follower_belief.is_some(),
            rel.founder_belief.is_some(),
            rel.worship.is_some(),
            rel.enhancer.is_some(),
        ]
        .into_iter()
        .filter(|&filled| filled)
        .count() as u32;
        score.foreign_conversions = s
            .cities()
            .iter()
            .filter(|(_, c)| c.owner != id && c.majority_religion() == Some(faith))
            .count() as u32;
    }
    score
}
