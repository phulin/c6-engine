use super::*;
use c6_rules::{Difficulty, Feature};

#[test]
fn gotm_226_capital_growth_before_second_founding() {
    let (r, i) = stock_rules();
    // Opening 782811, plot 3059 on T2. Translate its first ring into
    // the fixture and give it fresh water. Omit later tile acquisitions,
    // build orders, worker locks and tribal village rewards.
    scenario(&[PlayerKind::Major; 2], |w| {
        let mut p = w.player_mut(A).unwrap();
        p.set_leader(Some(Leader::MansaMusa));
        p.set_human_difficulty(Some(Difficulty::Deity));
        let home = plot(6);
        w.set_turn(2);
        w.set_terrain(home, Terrain::Desert, false);
        w.set_resource(home, i.aluminum);
        w.set_river(home, c6_core::Direction::East);
        for site in w.state().board().geometry().neighbors_raw(home) {
            w.set_terrain(site, Terrain::Desert, false);
        }
        for (direction, hills) in [
            (c6_core::Direction::East, false),
            (c6_core::Direction::SouthEast, true),
        ] {
            let site = w.state().board().geometry().neighbors_raw(home)[direction as usize];
            w.set_terrain(site, Terrain::Plains, hills);
            w.set_feature(site, Feature::Woods);
        }
        let city = found(w, A, 6);
        let center = w.state().board().district(home).unwrap();
        let output = economy::district_output(r, w.state(), center).unwrap();
        assert_eq!((output.food, output.faith), (400, 400));
        let y = economy::city_yields(r, w.state(), city);
        assert_eq!((y.food, y.faith), (700, 400));
        // Submission 785829, population at the T3 through T12 summaries
        // before that turn's growth. The second city appears on T12.
        for (turn, pop) in (3..=12).zip([1, 1, 1, 2, 2, 2, 2, 2, 2, 3]) {
            assert_eq!(
                w.state().cities().get(city).unwrap().population,
                pop,
                "T{turn}"
            );
            if turn < 12 {
                w.set_turn(turn);
                let rt = SimRuntime::rebuild(w.state());
                economy::settle_city_activation(r, w, &rt, city);
            }
        }
    });
}
