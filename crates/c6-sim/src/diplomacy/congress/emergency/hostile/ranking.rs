//! PlayerHasHighestRankInAnyVictory compares each victory independently.
//! Equal progress on a track disqualifies both players from leading it.
use super::*;
use crate::progression::culture;
fn tracks(s: &GameState, id: PlayerId) -> [f32; 5] {
    let p = s.players().get(id).unwrap();
    // All players have the same denominator for domination, points and
    // religious victory. Science weights the expedition four times as heavily
    // as each of the four prerequisite projects.
    let capitals = p
        .cities
        .iter()
        .filter_map(|&id| s.cities().get(id))
        .filter(|c| {
            c.is_original_capital
                && s.players()
                    .get(c.original_owner)
                    .is_some_and(|p| p.kind == PlayerKind::Major)
        })
        .count();
    let mut religion = 0;
    let visitors = culture::visiting_tourists(s, id);
    let (mut current, mut total) = (0, 0);
    for (other, rival) in s
        .players()
        .iter()
        .filter(|(other, _)| *other != id && major(s, *other))
    {
        if p.religion.is_some() && culture::majority_religion(s, rival) == p.religion {
            religion += 1
        }
        let domestic = culture::domestic_tourists(s, other);
        // A met requirement set has progress 1/1, regardless of its previous scale.
        if visitors > domestic {
            current += 1;
            total += 1
        } else {
            current += visitors;
            total += domestic
        }
    }
    [
        capitals as f32,
        p.diplomatic_victory_points as f32,
        religion as f32,
        current as f32 / total.max(1) as f32,
        f32::from(p.space.space_stage.min(4)) * 100.0
            + f32::from(p.space.expedition_distance.min(50)) * 8.0,
    ]
}
pub(super) fn leads(r: &CompiledRules, s: &GameState, target: PlayerId) -> bool {
    if crate::lifecycle::score_leader(r, s) == Some(target) {
        return true;
    }
    let own = tracks(s, target);
    let mut leads = [true; 5];
    for (other, _) in s
        .players()
        .iter()
        .filter(|(id, _)| *id != target && major(s, *id))
    {
        let rival = tracks(s, other);
        for i in 0..5 {
            leads[i] &= own[i] > rival[i]
        }
        if !leads.contains(&true) {
            return false;
        }
    }
    true
}
