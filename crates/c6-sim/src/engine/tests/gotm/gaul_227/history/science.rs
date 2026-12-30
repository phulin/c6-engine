//! Bound prior Currency progress with the supplied route and no later diversions.
use super::*;
use c6_core::TechKind;

// Q8 ticks. The minimum pays for the four technologies exactly through T77.
// The exclusive upper limit finishes Currency on T68 when the route starts.
const MIN: i64 = 2512;
const LIMIT: i64 = 8768;

fn prepare(w: &mut WorldMut<'_>, prior: i64) {
    // The saved flag does not identify the source. Assume the Masonry
    // Eureka came in the Classical world era, before this queue.
    assert!(progression::boost_tech(w, A, TechKind::Masonry));
    let mut p = w.player_mut(A).unwrap();
    assert_eq!(
        p.tech_progress_precise(TechKind::Masonry.index()),
        25 * 256 * TICK
    );
    // The supplied third Mine on T20 already boosted Apprenticeship.
    assert_eq!(
        p.tech_progress_precise(TechKind::Apprenticeship.index()),
        143 * 256 * TICK
    );
    assert_eq!(p.tech_progress_precise(TechKind::Currency.index()), 0);
    assert_eq!(p.science_overflow_precise(), 0);
    p.set_tech_progress_precise(TechKind::Currency.index(), prior * TICK);
    p.set_tech_queue(&[
        TechKind::Currency,
        TechKind::Apprenticeship,
        TechKind::Masonry,
        TechKind::Construction,
    ]);
}

pub(super) fn start(pair: &Value, w: &mut WorldMut<'_>, second: CityId, capital: CityId) {
    let boosts = pair["eurekas"].as_array().unwrap();
    assert_eq!(boosts.len(), 54);
    for key in [
        "TECH_CURRENCY",
        "TECH_APPRENTICESHIP",
        "TECH_MASONRY",
        "TECH_CONSTRUCTION",
    ] {
        assert!(boosts.iter().any(|k| k == key));
    }
    // Probe the neighboring ticks using the archived rates and the
    // same two signals as the live branch. Only test the research here.
    for prior in [MIN - 1, LIMIT - 1, LIMIT] {
        let mut state = w.state().clone();
        let mut context = crate::SimRuntime::setup();
        let mut probe = state.world_mut(&mut context);
        prepare(&mut probe, prior);
        for turn in 68..=77 {
            let rate = pair["graphs"]["SCIENCEPERTURN"][turn - 1][1]
                .as_f64()
                .unwrap();
            let done = progression::credit_science_q8(&mut probe, A, (rate * 256.) as i64);
            if turn == 68 {
                volcanoes::start_route(&mut probe, second, capital);
                assert_eq!(
                    probe
                        .state()
                        .players()
                        .get(A)
                        .unwrap()
                        .has_tech(TechKind::Currency),
                    prior == LIMIT
                );
                if prior == LIMIT {
                    break;
                }
            }
            if turn == 76 {
                assert!(progression::boost_tech(
                    &mut probe,
                    A,
                    TechKind::Construction
                ));
            }
            assert_eq!(
                done,
                match turn {
                    69 => Some(TechKind::Currency),
                    74 => Some(TechKind::Apprenticeship),
                    75 => Some(TechKind::Masonry),
                    77 if prior >= MIN => Some(TechKind::Construction),
                    _ => None,
                }
            );
        }
        if prior == MIN - 1 {
            assert_eq!(
                probe
                    .state()
                    .players()
                    .get(A)
                    .unwrap()
                    .tech_progress_precise(TechKind::Construction.index()),
                (200 * 256 - 1) * TICK
            );
        }
    }
    prepare(w, MIN);
}

pub(super) fn settle(pair: &Value, w: &mut WorldMut<'_>, t: usize, rate: i64) {
    let r = stock_rules();
    let tech = w.state().players().get(A).unwrap().current_tech.unwrap();
    assert!(progression::can_research_tech(r, w.state(), A, tech));
    let done = progression::credit_science_q8(w, A, rate);
    let expected = match t {
        69 => Some((TechKind::Currency, 3356)),
        74 => Some((TechKind::Apprenticeship, 1338)),
        75 => Some((TechKind::Masonry, 4186)),
        77 => Some((TechKind::Construction, 0)),
        _ => None,
    };
    assert_eq!(done, expected.map(|x| x.0), "T{t}");
    let p = w.state().players().get(A).unwrap();
    assert_eq!(
        p.science_overflow_precise(),
        expected.map_or(0, |x| x.1) * TICK
    );
    let row = pair["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[0] == t && row[1] == "RESEARCH_TECH");
    if t == 75 {
        assert!(row.is_none());
        assert_eq!(p.era, Era::Medieval);
    } else {
        assert_eq!(
            row.map(|row| row[2].as_str().unwrap().to_owned()),
            done.map(|k| format!("TECH_{}", r.tech(k).key.to_uppercase()))
        );
    }
    if t == 77 {
        assert_eq!(p.current_tech, None);
    }
    progression::activate_era(w, A);
}
