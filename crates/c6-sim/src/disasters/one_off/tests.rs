use super::*;
use crate::state::Board;
use c6_core::{StockRng, Yields};
use c6_rules::{disasters::Intensity, stock_rules};

fn board() -> GameState {
    GameState::new(
        Board::new(8, 8, false, Terrain::Grassland),
        crate::GameSettings {
            map_seed: 2,
            turn_limit: 200,
            ..Default::default()
        },
    )
}

#[test]
fn one_off_weights_and_empty_fire_site_do_not_draw_a_location() {
    let mut s = board();
    let base = GameState::new(
        Board::new(8, 8, false, Terrain::Grassland),
        crate::GameSettings {
            map_seed: 2,
            turn_limit: 200,
            content: c6_rules::Content::NO_EXTRA_PACKS,
            ..Default::default()
        },
    );
    assert!(candidates(&base).iter().all(|x| x.1 == 0));
    assert_eq!(
        ONE_OFFS.map(|k| k.one_off_weight(Intensity::Moderate, 84 * 54, 1.0)),
        [60, 90, 90]
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let initial = w.state().rng().gameplay;
    start(&mut w, Source::ForestFire);
    assert_eq!(w.state().rng().gameplay, initial);
    let d = &w.state().climate().disasters;
    assert!(d.active_fires.is_empty());
    assert_eq!(d.history[0].plot, PlotId::NONE);
}

#[test]
fn forest_fire_clears_unowned_tribal_sites() {
    let mut s = board();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let camp = PlotId::new(27);
    let village = PlotId::new(28);
    w.set_feature(camp, Feature::Woods);
    w.set_feature(village, Feature::Woods);
    w.place_camp(camp, 1);
    w.place_village(village);
    for p in [camp, village] {
        initiate(&mut w, Source::ForestFire, p, false);
    }
    assert!(!w.state().board().has_camp(camp));
    assert!(!w.state().board().has_goody(village));
}

#[test]
fn rainforest_fire_spreads_by_ring_then_regrows_once_even_at_maximum_warming() {
    let mut s = board();
    let mut context = crate::SimRuntime::setup();
    let center = PlotId::new(27);
    let next = PlotId::new(28);
    let woods = PlotId::new(26);

    {
        let mut w = s.world_mut(&mut context);
        w.set_turn(10);
        w.set_climate_phase(7);
        w.set_feature(center, Feature::Rainforest);
        w.set_improvement(center, c6_core::ImprovementKind::LumberMill);
        w.set_feature(next, Feature::Rainforest);
        w.set_feature(woods, Feature::Woods);
        let mut draw = w.state().rng().gameplay;
        initiate(&mut w, Source::RainforestFire, center, false);
        assert_eq!(w.state().board().improvement(center), None);

        for _ in 0..6 {
            draw.below(100);
        }
        assert_eq!(w.state().rng().gameplay, draw);
        assert_eq!(
            w.state().board().feature(center),
            Feature::BurningRainforest
        );
        assert_eq!(w.state().board().feature(next), Feature::Rainforest);

        w.set_turn(11);
        let mut rng = (1..100)
            .map(StockRng::from_seed)
            .find(|rng| {
                let mut q = *rng;
                for _ in 0..4 {
                    q.below(100);
                }
                q.below(100) < 50
            })
            .unwrap();
        w.set_gameplay_rng(rng);
        resume(&mut w);

        for _ in 0..11 {
            rng.below(100);
        }
        assert_eq!(w.state().rng().gameplay, rng);
        let d = &w.state().climate().disasters;
        assert_eq!(d.active_fires, vec![0, 1]);
        assert!(d.history[1].spread);
        assert_eq!(d.history[1].turn, 11);
        assert_eq!(w.state().board().feature(next), Feature::BurningRainforest);
    }
    let mut restored: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    for turn in 12..=20 {
        let mut w = restored.world_mut(&mut context);
        w.set_turn(turn);
        resume(&mut w);

        let d = &w.state().climate().disasters;
        assert_eq!(
            d.active_fires.len(),
            usize::from(turn < 19) + usize::from(turn < 20)
        );
        assert_eq!(w.state().board().feature(woods), Feature::Woods);
        for (plot, age) in [(center, turn - 10), (next, turn - 11)] {
            let feature = match age {
                0 | 1 => Feature::BurningRainforest,
                2..6 => Feature::BurntRainforest,
                _ => Feature::Rainforest,
            };
            assert_eq!(w.state().board().feature(plot), feature);
            assert_eq!(
                d.fertility(plot),
                Yields::whole(i32::from(age >= 2), i32::from(age >= 6), 0, 0, 0, 0)
            );
        }
    }
}

#[test]
fn xp2_climate_resume_uses_next_turn_and_preserves_player_fuel() {
    let r = stock_rules();
    let mut state = board();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = c6_core::PlayerId::new(0);
    w.set_turn(20);
    w.set_climate_totals(None, 0, 768, 3280, 0);
    w.set_climate_account_totals(actor, 32, 19, 1000);
    for (turn, plot) in [(12, 10), (13, 11), (14, 12)] {
        let mut event =
            Occurrence::new(turn, Source::ForestFire, Severity::Major, PlotId::new(plot));
        event.end_turn = turn + 9;
        w.record_disaster(event, None, true);
    }
    w.set_feature(PlotId::new(12), Feature::Woods);
    let prior = w.state().climate().accounts.clone();
    let rng = w.state().rng().gameplay;
    w.resume_xp2_climate();
    assert_eq!(w.state().climate().disasters.active_fires, [1, 2]);
    assert_eq!(w.state().climate().accounts, prior);
    assert_eq!(w.state().rng().gameplay, rng);
    assert_eq!(w.state().climate().project_emissions, 0);
    assert_eq!(w.state().climate().route_emissions, 0);
    assert_eq!(
        w.state()
            .climate()
            .account(actor)
            .unwrap()
            .co2(r, w.state().game_speed(), false),
        -1
    );
}
