use super::*;
use crate::state::Board;
use c6_core::{StockRng, Yields};
use c6_rules::{disasters::Intensity, stock_rules};

fn board() -> GameState {
    GameState::new(
        1,
        2,
        200,
        Board::new(8, 8, false, Terrain::Grassland),
        stock_rules().wonders.len(),
    )
}

#[test]
fn one_off_weights_and_empty_fire_site_do_not_draw_a_location() {
    let mut s = board();
    let base = c6_rules::catalog::build_stock_rules_with_content(Default::default());
    assert!(candidates(&base, &s).iter().all(|x| x.1 == 0));
    assert_eq!(
        ONE_OFFS.map(|k| k.one_off_weight(Intensity::Moderate, 84 * 54, 1.0)),
        [60, 90, 90]
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let initial = *w.gameplay_rng();
    let mut events = Vec::new();
    start(&mut w, Source::ForestFire);
    events.extend(w.runtime_mut().take_notices());
    assert_eq!(*w.gameplay_rng(), initial);
    assert!(events.is_empty());
    let d = &w.state().climate().disasters;
    assert!(d.active_fires.is_empty());
    assert_eq!(d.history[0].plot, PlotId::NONE);
}

#[test]
fn rainforest_fire_spreads_by_ring_then_regrows_once_even_at_maximum_warming() {
    let mut s = board();
    let mut context = crate::SimRuntime::setup();
    let center = PlotId::new(27);
    let next = PlotId::new(28);
    let woods = PlotId::new(26);
    let mut events = Vec::new();
    {
        let mut w = s.world_mut(&mut context);
        w.set_turn(10);
        w.climate_mut().phase = 7;
        w.set_feature(center, Feature::Rainforest);
        w.set_feature(next, Feature::Rainforest);
        w.set_feature(woods, Feature::Woods);
        let mut draw = *w.gameplay_rng();
        initiate(&mut w, Source::RainforestFire, center, false);
        events.extend(w.runtime_mut().take_notices());
        for _ in 0..6 {
            draw.below(100);
        }
        assert_eq!(*w.gameplay_rng(), draw);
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
        *w.gameplay_rng() = rng;
        resume(&mut w);
        events.extend(w.runtime_mut().take_notices());
        for _ in 0..11 {
            rng.below(100);
        }
        assert_eq!(*w.gameplay_rng(), rng);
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
        events.extend(w.runtime_mut().take_notices());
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
    {
        let c = w.climate_mut();
        c.route_emissions = 3280;
        c.project_emissions = 768;
        let a = c.account_mut(actor);
        a.current = 32;
        a.previous = 19;
        a.captured = 1000;
        for (turn, plot) in [(12, 10), (13, 11), (14, 12)] {
            let mut e =
                Occurrence::new(turn, Source::ForestFire, Severity::Major, PlotId::new(plot));
            e.end_turn = turn + 9;
            c.disasters.history.push(e);
        }
        c.disasters.active_fires = vec![0, 1, 2];
    };
    w.set_feature(PlotId::new(12), Feature::Woods);
    let prior = w.state().climate().accounts.clone();
    let rng = *w.gameplay_rng();
    w.resume_xp2_climate();
    assert_eq!(w.state().climate().disasters.active_fires, [1, 2]);
    assert_eq!(w.state().climate().accounts, prior);
    assert_eq!(*w.gameplay_rng(), rng);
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
