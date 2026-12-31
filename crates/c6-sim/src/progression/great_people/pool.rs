use super::*;
use crate::state::{climate::MapSize, great_people::Past};
use c6_rules::{BeliefKind, Era, great_people::recruitment_pool};

fn cost(era: Era, world_era: Era, start: Era, speed: c6_rules::GameSpeed) -> i32 {
    let mut points = [30, 60, 120, 240, 420, 660, 960, 1320, 1320][era as usize];
    // The configured opening era is exempt. Each step uses the full gap.
    if world_era != start {
        let gap = (era as i32 - world_era as i32).max(0);
        for _ in 0..gap {
            points += points * gap * 30 / 100;
        }
    }
    speed.adjust(points) / 5 * 5
}

fn prophet_limit(s: &GameState, ignore_map_cap: bool) -> usize {
    let rules = s.rules();
    let cap = match s.climate().map_size {
        Some(MapSize::Duel) => 2,
        Some(MapSize::Tiny) => 3,
        Some(MapSize::Small) => 4,
        Some(MapSize::Standard) => 5,
        Some(MapSize::Large) => 6,
        Some(MapSize::Huge) => 7,
        None => usize::MAX,
    };
    let followers = rules
        .beliefs
        .iter()
        .filter(|b| b.kind == BeliefKind::Follower)
        .count();
    let beliefs = followers.min(rules.beliefs.len() - followers);
    if ignore_map_cap {
        beliefs
    } else {
        cap.min(beliefs)
    }
}

fn past_prophets(s: &GameState) -> usize {
    s.great_people()
        .past
        .iter()
        .filter(|p| {
            p.person
                .definition()
                .is_some_and(|d| d.class == Class::Prophet)
        })
        .count()
}

pub(super) fn draw(
    w: &mut WorldMut<'_>,
    class: Class,
    min: Era,
    free_recipient: Option<PlayerId>,
) -> Option<Offer> {
    let rules = w.rules();
    let state = w.state();
    if class == Class::Prophet
        && past_prophets(state) >= prophet_limit(state, free_recipient.is_some())
    {
        return None;
    }
    // RollNewPerson scans eras in ascending order and draws once from the
    // first nonempty one. Retain collection order, including later DLC rows.
    let mut candidates = Vec::new();
    let mut era = Era::Future;
    for (id, d) in recruitment_pool(rules.content) {
        if d.class != class
            || d.era < min
            || d.era > era
            || state.great_people().past.iter().any(|p| {
                p.person == id
                    && (class != Class::Comandante || p.recipient.map(|r| r.0) == free_recipient)
            })
        {
            continue;
        }
        if d.era < era {
            era = d.era;
            candidates.clear();
        }
        candidates.push(id);
    }
    if candidates.is_empty() {
        return None;
    }
    let index = w.draw_gameplay(candidates.len() as u32) as usize;
    Some(Offer {
        person: candidates[index],
        cost: cost(
            era,
            w.state().world_era(),
            w.state().start_era(),
            w.state().game_speed(),
        ),
        claimant: None,
        passed: Default::default(),
    })
}

/// Draw starting offers once, before any scenario-specific scripted RNG.
pub fn initialize(w: &mut WorldMut<'_>) {
    if w.state().great_people().initialized {
        return;
    }
    let mut current = [None; Class::COUNT];
    let start = w.state().start_era();
    for class in Class::TIMELINE {
        current[class as usize] = draw(w, class, start, None);
    }
    w.set_great_person_offers(current);
}

pub(super) fn replace(w: &mut WorldMut<'_>, offer: Offer, recipient: Option<(PlayerId, UnitId)>) {
    let person = offer.person;
    let def = person.definition().unwrap();
    let entry = Past {
        cost: offer.cost,
        person,
        turn: w.state().turn(),
        recipient,
    };
    w.record_great_person_past(entry);
    // A guaranteed person rolled outside the current timeline goes
    // straight into the past. There is no present offer to replace.
    if w.state().great_people().offer(def.class).is_none() {
        return;
    }
    w.set_great_person_offer(def.class, None);
    let min = w.state().world_era().max(def.era);
    let next = draw(w, def.class, min, None);
    w.set_great_person_offer(def.class, next);
}

// Arabia receives the last Prophet once the outstanding offer fills the cap.
// If no offer survives, the guarantee can draw outside the ordinary pool.
pub(super) fn check_guarantee(w: &mut WorldMut<'_>) {
    let class = Class::Prophet;
    let s = w.state();
    let offered = s.great_people().offer(class);
    if offered.is_some() && past_prophets(s) + 1 != prophet_limit(s, false) {
        return;
    }
    let Some(actor) = s.players().iter().find_map(|(id, p)| {
        (p.alive
            && p.kind == PlayerKind::Major
            && p.religion.is_none()
            && !s.great_people().received(id, class)
            && Evaluation::for_player(s, id).has_flag(RuleFlag::LastProphet)
            && spawn_plot(s, id, class).is_some())
        .then_some(id)
    }) else {
        return;
    };
    if let Some(offer) = offered {
        grant(w, actor, offer, Recruitment::Free);
    } else if s.start_era() < Era::Industrial
        && let Some(offer) = draw(w, class, Era::Ancient, Some(actor))
    {
        grant(w, actor, offer, Recruitment::Free);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn babylon_changes_the_general_pool_without_changing_the_draw_count() {
        for (babylon, first, classical) in [(false, "sun_tzu", 3), (true, "trung_trac", 4)] {
            let content = c6_rules::Content {
                babylon,
                ..Default::default()
            };
            let board = crate::state::Board::new(8, 8, false, c6_rules::Terrain::Grassland);
            let mut state = GameState::new(
                board,
                crate::GameSettings {
                    seed: 3,
                    content,
                    ..Default::default()
                },
            );
            let mut context = crate::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            initialize(&mut w);
            let general = |s: &GameState| s.great_people().offer(Class::General).unwrap();
            assert_eq!(general(w.state()).person.definition().unwrap().key, first);
            assert_eq!(
                w.state().rng().gameplay.call_count(),
                Class::TIMELINE.len() as u32
            );
            for _ in 0..classical {
                let offer = general(w.state());
                assert_eq!(offer.person.definition().unwrap().era, Era::Classical);
                replace(&mut w, offer, None);
            }
            assert_eq!(
                general(w.state()).person.definition().unwrap().era,
                Era::Medieval
            );
        }
    }

    #[test]
    fn duel_rolls_in_collection_order_until_only_unavailable_prophets_remain() {
        let rules = c6_rules::stock_rules();
        let board = crate::state::Board::new(8, 8, false, c6_rules::Terrain::Grassland);
        let mut state = GameState::new(
            board,
            crate::GameSettings {
                content: rules.content,
                ..Default::default()
            },
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_climate_map_size(Some(MapSize::Duel));
        initialize(&mut w);
        let keys = |s: &GameState| {
            Class::TIMELINE.map(|class| {
                s.great_people()
                    .offer(class)
                    .unwrap()
                    .person
                    .definition()
                    .unwrap()
                    .key
            })
        };
        assert_eq!(
            keys(w.state()),
            [
                "hannibal_barca",
                "themistocles",
                "bi_sheng",
                "zhang_qian",
                "simon_peter",
                "hypatia",
                "valmiki",
                "michelangelo",
                "yatsuhashi_kengyo"
            ]
        );
        assert_eq!(w.state().rng().gameplay.seed(), 3210001534);
        for class in Class::TIMELINE {
            let current = w.state().great_people().offer(class).unwrap();
            replace(&mut w, current, None);
        }
        assert_eq!(
            keys(w.state()),
            [
                "boudica",
                "artemisia",
                "isidore_of_miletus",
                "colaeus",
                "siddhartha_gautama",
                "euclid",
                "qu_yuan",
                "kamal_ud_din_behzad",
                "dimitrie_cantemir"
            ]
        );
        assert_eq!(w.state().rng().gameplay.seed(), 3535774167);
        for class in Class::TIMELINE {
            let mut era = Era::Ancient;
            while let Some(next) = w.state().great_people().offer(class) {
                let d = next.person.definition().unwrap();
                assert_eq!(d.class, class);
                assert!(d.era >= era);
                assert!(
                    !w.state()
                        .great_people()
                        .past
                        .iter()
                        .any(|p| p.person == next.person)
                );
                era = d.era;
                replace(&mut w, next, None);
            }
        }
        assert_eq!(past_prophets(w.state()), 2);
        assert_eq!(w.state().great_people().past.len(), 188);
        assert_eq!(w.state().rng().gameplay.call_count(), 188);
    }

    #[test]
    fn prices_compound_the_entire_gap_before_rounding_to_five() {
        let price = |era| {
            cost(
                Era::Renaissance,
                era,
                Era::Ancient,
                c6_rules::GameSpeed::Standard,
            )
        };
        assert_eq!(price(Era::Ancient), 240);
        assert_eq!(price(Era::Classical), 610);
        assert_eq!(price(Era::Medieval), 310);
        assert_eq!(price(Era::Modern), 240);
        assert_eq!(
            cost(
                Era::Renaissance,
                Era::Classical,
                Era::Ancient,
                c6_rules::GameSpeed::Quick
            ),
            410
        );
    }
}
