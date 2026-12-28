//! Each reward checks its own requirement. A tied winner can qualify
//! for a placement reward and a separate bracket reward.
use crate::progression::{self, great_people};
use c6_rules::{CompetitionKind as Kind, CompiledRules, Era, GreatPersonClass as Class};
use c6_state::{
    WorldMut,
    congress::{Competition, Standing, standings},
};

/// AddFavor checks the modifier owner. All rewards owned by an
/// emergency use the member bonus, even when the recipient is its target.
pub(super) fn favor(r: &CompiledRules, w: &mut WorldMut<'_>, actor: c6_core::PlayerId, base: i32) {
    if base == 0 {
        return;
    }
    let bonus = crate::modifiers::sum_i32(
        r,
        w.state(),
        c6_rules::TargetKind::Player,
        c6_rules::Channel::EmergencyFavorPercent,
        &crate::modifiers::EvalContext::for_player(actor),
    );
    let mut p = w.player_mut(actor).unwrap();
    p.set_diplomatic_favor(
        p.diplomatic_favor
            .saturating_add(base * (100 + bonus) / 100),
    );
}

pub(super) fn aid(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    entrants: &[c6_state::congress::Entrant],
) {
    for place in standings(entrants) {
        if place.first {
            w.player_mut(place.actor)
                .unwrap()
                .change_diplomatic_victory_points(2);
        }
        let base = if place.top {
            100
        } else if place.bottom {
            50
        } else {
            0
        };
        favor(r, w, place.actor, base);
    }
}

pub(super) fn grant(r: &CompiledRules, w: &mut WorldMut<'_>, event: &Competition) {
    use Kind::*;
    let places = standings(&event.entrants);
    for &Standing {
        actor,
        first,
        top,
        bottom,
    } in &places
    {
        let points = match event.kind {
            NobelPhysics | NobelLiterature => 0,
            ClimateAccords => 2,
            _ => 1,
        };
        if first {
            w.player_mut(actor)
                .unwrap()
                .change_diplomatic_victory_points(points);
        }
        let base = match event.kind {
            ClimateAccords if top => 100,
            ClimateAccords if bottom => 50,
            WorldGames | WorldsFair | SpaceStation if top => 50,
            _ => 0,
        };
        favor(r, w, actor, base);
        let mut p = w.player_mut(actor).unwrap();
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
                        if event.kind == NobelPhysics {
                            let max = if tier == 1 {
                                Era::Future
                            } else {
                                Era::Information
                            };
                            progression::boosts::eurekas(
                                r,
                                w,
                                p.actor,
                                Era::Industrial,
                                max,
                                Some(1),
                            );
                        } else if tier != 1 {
                            progression::boosts::inspirations(
                                r,
                                w,
                                p.actor,
                                Era::Industrial,
                                Era::Information,
                                Some(if tier == 2 { 2 } else { 1 }),
                            );
                        }
                    }
                }
            }
        }
        _ => {}
    }
}
