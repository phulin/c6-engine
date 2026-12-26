//! Each reward checks its own requirement. A tied winner can qualify
//! for a placement reward and a separate bracket reward.
use crate::progression::{self, great_people};
use c6_core::PlayerId;
use c6_rules::{CompetitionKind as Kind, CompiledRules, Era, GreatPersonClass as Class};
use c6_state::{WorldMut, congress::Competition};

#[derive(Clone, Copy)]
struct Place {
    actor: PlayerId,
    first: bool,
    top: bool,
    bottom: bool,
}

fn standings(entrants: &[c6_state::congress::Entrant]) -> Vec<Place> {
    let mut entries: Vec<_> = entrants.iter().filter(|e| e.score > 0).collect();
    entries.sort_by_key(|e| std::cmp::Reverse(e.score));
    let count = entries.len();
    let mut places: Vec<_> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| Place {
            actor: e.player,
            first: e.score == entries[0].score,
            top: i <= count / 4,
            bottom: i > count / 4 && i <= count / 2,
        })
        .collect();
    places.sort_by_key(|p| p.actor.index());
    places
}

pub(super) fn aid(w: &mut WorldMut<'_>, entrants: &[c6_state::congress::Entrant]) {
    for place in standings(entrants) {
        let mut p = w.player_mut(place.actor).unwrap();
        if place.first {
            p.set_diplomatic_victory_points(p.diplomatic_victory_points.saturating_add(2));
        }
        let favor = if place.top {
            100
        } else if place.bottom {
            50
        } else {
            0
        };
        p.set_diplomatic_favor(p.diplomatic_favor.saturating_add(favor));
    }
}

pub(super) fn grant(r: &CompiledRules, w: &mut WorldMut<'_>, event: &Competition) {
    use Kind::*;
    let places = standings(&event.entrants);
    for &Place {
        actor,
        first,
        top,
        bottom,
    } in &places
    {
        let mut p = w.player_mut(actor).unwrap();
        let points = match event.kind {
            NobelPhysics | NobelLiterature => 0,
            ClimateAccords => 2,
            _ => 1,
        };
        if first {
            p.set_diplomatic_victory_points(p.diplomatic_victory_points.saturating_add(points));
        }
        let favor = match event.kind {
            ClimateAccords if top => 100,
            ClimateAccords if bottom => 50,
            WorldGames | WorldsFair | SpaceStation if top => 50,
            _ => 0,
        };
        p.set_diplomatic_favor(p.diplomatic_favor.saturating_add(favor));
        let b = p.competition_rewards_mut();
        match event.kind {
            SpaceStation => {
                b.expedition_speed += 3 * u16::from(first);
                b.space_production += 40 * u16::from(top) + 20 * u16::from(bottom);
            }
            WorldGames => {
                b.campus_tourism += 2 * u16::from(first);
                b.stadium_tourism += 2 * u16::from(top) + u16::from(bottom);
            }
            NobelPhysics => {
                b.university_accumulation += u16::from(first);
                b.lab_accumulation += u16::from(top);
            }
            NobelLiterature => {
                b.band_discount += 20 * u16::from(first);
                b.band_sales +=
                    50 * u16::from(first) + 75 * u16::from(top) + 25 * u16::from(bottom);
            }
            WorldsFair if first => b.free_points += 100,
            _ => {}
        }
    }
    // Modifier application iterates recipients in player order for each
    // definition. This also fixes shared pool and gameplay RNG ordering.
    match event.kind {
        NobelPeace => {
            for (tier, class) in [
                (1, Class::Musician),
                (1, Class::Scientist),
                (2, Class::Engineer),
                (2, Class::Artist),
                (3, Class::Artist),
            ] {
                for p in &places {
                    if w.state().players().get(p.actor).unwrap().capital.is_none() {
                        continue;
                    }
                    if match tier {
                        1 => p.first,
                        2 => p.top,
                        _ => p.bottom,
                    } {
                        great_people::free_person(r, w, p.actor, class);
                    }
                }
            }
        }
        WorldsFair | NobelPhysics => {
            for tier in 1..=3 {
                for p in &places {
                    if match tier {
                        1 => p.first,
                        2 => p.top,
                        _ => p.bottom,
                    } {
                        let player = w.state().players().get(p.actor).unwrap();
                        if event.kind == NobelPhysics {
                            let max = if tier == 1 {
                                Era::Future
                            } else {
                                Era::Information
                            };
                            let choices = r
                                .techs
                                .iter()
                                .filter(|t| {
                                    t.has_boost
                                        && (Era::Industrial..=max).contains(&t.era)
                                        && !player.has_tech(t.kind)
                                        && !player.tech_boosts.contains(t.kind.index())
                                })
                                .map(|t| (t.era, t.collection_index, t.kind))
                                .collect();
                            great_people::actions::boosts(
                                r,
                                w,
                                p.actor,
                                Some(1),
                                choices,
                                progression::boost_tech,
                            );
                        } else if tier != 1 {
                            let choices = r
                                .civics
                                .iter()
                                .filter(|c| {
                                    c.has_boost
                                        && (Era::Industrial..=Era::Information).contains(&c.era)
                                        && !player.has_civic(c.kind)
                                        && !player.civic_boosts.contains(c.kind.index())
                                })
                                .map(|c| (c.era, c.collection_index, c.kind))
                                .collect();
                            great_people::actions::boosts(
                                r,
                                w,
                                p.actor,
                                Some(if tier == 2 { 2 } else { 1 }),
                                choices,
                                progression::boost_civic,
                            );
                        }
                    }
                }
            }
        }
        _ => {}
    }
}
