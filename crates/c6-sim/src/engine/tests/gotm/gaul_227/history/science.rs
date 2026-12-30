//! Bound prior Currency progress with the supplied route and no later diversions.
use super::*;

// Q8 ticks. The minimum pays for the four technologies exactly through T77.
// The exclusive upper limit finishes Currency on T68 when the route starts.
const MIN: i64 = 2512;
const LIMIT: i64 = 8768;

fn prepare(w: &mut WorldMut<'_>, prior: i64) {
    let (r, i) = stock_rules();
    // The saved flag does not identify the source. Assume the Masonry
    // Eureka came in the Classical world era, before this queue.
    assert!(progression::boost_tech(r, w, A, i.masonry));
    let mut p = w.player_mut(A).unwrap();
    assert_eq!(p.tech_progress_precise(i.masonry.index()), 25 * 256 * TICK);
    // The supplied third Mine on T20 already boosted Apprenticeship.
    assert_eq!(
        p.tech_progress_precise(i.apprenticeship.index()),
        143 * 256 * TICK
    );
    assert_eq!(p.tech_progress_precise(i.currency.index()), 0);
    assert_eq!(p.science_overflow_precise(), 0);
    p.set_tech_progress_precise(i.currency.index(), prior * TICK);
    p.set_tech_queue(&[i.currency, i.apprenticeship, i.masonry, i.construction]);
}

pub(super) fn start(pair: &Value, w: &mut WorldMut<'_>, second: CityId, capital: CityId) {
    let (r, i) = stock_rules();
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
            let done = progression::credit_science_q8(r, &mut probe, A, (rate * 256.) as i64);
            if turn == 68 {
                volcanoes::start_route(&mut probe, second, capital);
                assert_eq!(
                    probe.state().players().get(A).unwrap().has_tech(i.currency),
                    prior == LIMIT
                );
                if prior == LIMIT {
                    break;
                }
            }
            if turn == 76 {
                assert!(progression::boost_tech(r, &mut probe, A, i.construction));
            }
            assert_eq!(
                done,
                match turn {
                    69 => Some(i.currency),
                    74 => Some(i.apprenticeship),
                    75 => Some(i.masonry),
                    77 if prior >= MIN => Some(i.construction),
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
                    .tech_progress_precise(i.construction.index()),
                (200 * 256 - 1) * TICK
            );
        }
    }
    prepare(w, MIN);
}

pub(super) fn settle(pair: &Value, w: &mut WorldMut<'_>, t: usize, rate: i64) {
    let (r, i) = stock_rules();
    let tech = w.state().players().get(A).unwrap().current_tech.unwrap();
    assert!(progression::can_research_tech(r, w.state(), A, tech));
    let done = progression::credit_science_q8(r, w, A, rate);
    let expected = match t {
        69 => Some((i.currency, 3356)),
        74 => Some((i.apprenticeship, 1338)),
        75 => Some((i.masonry, 4186)),
        77 => Some((i.construction, 0)),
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
    progression::activate_era(r, w, A);
}
