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

#[test]
fn mine_yield_uses_its_owner_even_for_a_foreign_observer() {
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        w.player_mut(A).unwrap().set_leader(Some(Leader::MansaMusa));
        let mali = found(w, A, 3);
        let other = found(w, B, 8);
        // Desert hill as at GOTM 226 plot 2887, evaluated without upgrades.
        let p = plot(5);
        w.set_terrain(p, Terrain::Desert, true);
        w.set_improvement(p, i.mine);
        let output = |s: &GameState, viewer| {
            let y = economy::plot_yields(r, s, p, viewer);
            (y.production, y.gold)
        };
        assert_eq!(output(w.state(), Some(A)), (200, 0));
        w.claim_plot_for_city(mali, p);
        assert_eq!(output(w.state(), Some(B)), (100, 400));
        assert_eq!(output(w.state(), None), (100, 400));
        w.transfer_territory(other, p);
        assert_eq!(output(w.state(), Some(A)), (200, 0));
    });
}

#[test]
fn border_preview_scores_neutral_mine_before_malis_trait_applies() {
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        w.player_mut(A).unwrap().set_leader(Some(Leader::MansaMusa));
        let city = found(w, A, 6);
        // Equal distance and improvement discount. A neutral farm's three
        // food beats the mine's two production. Counting the four gold
        // that Mali would gain after acquisition would reverse the result.
        w.set_improvement(plot(4), i.farm);
        w.set_terrain(plot(8), Terrain::Desert, true);
        w.set_improvement(plot(8), i.mine);
        let rt = SimRuntime::rebuild(w.state());
        economy::settle_city_activation(r, w, &rt, city);
        assert_eq!(
            w.state().cities().get(city).unwrap().next_culture_plot,
            Some(plot(4))
        );
    });
}
