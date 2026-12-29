use super::*;
use c6_rules::{Alliance, Channel, TargetKind};
use c6_sim::{
    modifiers::{EvalContext, sum_yields},
    progression::{culture, religion},
};
use c6_state::{
    Religion,
    diplomacy::{Deal, Terms},
};

fn found_at(w: &mut WorldMut<'_>, founder: PlayerId, holy_city: CityId) -> ReligionId {
    let i = stock_rules().1;
    w.insert_religion(Religion {
        id: ReligionId::NONE,
        founder,
        holy_city,
        founder_belief: belief(if founder == A {
            "world_church"
        } else {
            "cross_cultural_dialogue"
        }),
        follower_belief: if founder == A {
            i.belief_work_ethic
        } else {
            i.belief_choral_music
        },
        enhancer: None,
        worship: None,
    })
}

fn check_counts(s: &GameState) {
    for actor in [A, B] {
        let faith = s.players().get(actor).unwrap().religion.unwrap();
        let followers = s
            .cities()
            .iter()
            .map(|(_, c)| i32::from(c.followers(faith)))
            .sum::<i32>();
        let income = sum_yields(
            stock_rules().0,
            s,
            TargetKind::Player,
            Channel::YieldFlat,
            &EvalContext::for_player(actor),
        );
        assert_eq!(
            if actor == A {
                income.culture
            } else {
                income.science
            },
            followers * 25
        );
    }
}

#[test]
fn reciprocal_routes_change_pressure_once_and_forecasts_survive_reload() {
    let (sim, _, frontier, china) = start();
    let (r, i) = stock_rules();
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_met(A, B);
    let roman = found_at(&mut w, A, frontier);
    let qin = found_at(&mut w, B, china);
    // Keep the staged five citizens through the first food settlement.
    w.edit_city(china, |c| c.food_stored = 1000);
    for actor in [A, B] {
        w.player_mut(actor).unwrap().set_trade_capacity(1);
    }
    let out = spawn_at(&mut w, A, i.trader, PlotId::new(498));
    let back = spawn_at(&mut w, B, i.trader, PlotId::new(494));
    let unit = spawn_at(&mut w, A, i.missionary, PlotId::new(495));
    w.edit_unit(unit, |u| u.religion = Some(roman));
    let other = spawn_at(&mut w, B, i.missionary, PlotId::new(496));
    w.edit_unit(other, |u| u.religion = Some(qin));
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(r, &mut w, &mut rt);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let inspect = |sim: &Simulator, forward: i32, reverse: i32| {
        let a = PlayerView::from_simulator(sim, A).unwrap();
        let b = PlayerView::from_simulator(sim, B).unwrap();
        assert_eq!(a.next_religion(china), None);
        assert_eq!(
            b.next_religion(china),
            Some(sim.state().cities().get(china).unwrap().next_religion)
        );
        assert_eq!(a.city_pressure_q8(china, frontier), Some((qin, reverse)));
        assert_eq!(b.city_pressure_q8(frontier, china), Some((roman, forward)));
        assert_eq!(b.city_pressure_q8(china, frontier), None);
        assert!(b.forecast_spread(unit).is_none());
        if forward > 1024 {
            assert_eq!(a.trade_tourism_q8(), [5 * 256]);
            // Rome's two cities split the vote, so Qin has no penalty.
            assert_eq!(b.trade_tourism_q8(), [10 * 256]);
        }
        check_counts(sim.state());
    };
    inspect(&sim, 1024, 1024);
    let send = |trader, destination| {
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination,
        })
    };
    issue(&mut sim, send(out, china));
    inspect(&sim, 1280, 1152);
    next(&mut sim, B);
    assert_eq!(
        sim.state().cities().get(frontier).unwrap().pressure_q8(qin),
        1152
    );
    issue(&mut sim, send(back, frontier));
    inspect(&sim, 1408, 1408);
    let mut restored = reload(&sim);
    next(&mut sim, A);
    next(&mut restored, A);
    assert_eq!(sim.state(), restored.state());
    inspect(&sim, 1408, 1408);
    assert_eq!(
        sim.state().cities().get(china).unwrap().pressure_q8(roman),
        1408
    );
    let forecast = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .forecast_spread(unit)
        .unwrap();
    issue(&mut sim, spread(unit));
    issue(&mut restored, spread(unit));
    assert_eq!(sim.state(), restored.state());
    let c = sim.state().cities().get(china).unwrap();
    assert_eq!(c.followers(roman), forecast.followers);
    assert_eq!(c.majority_religion(), forecast.majority);
    assert_eq!(
        (forecast.followers, forecast.majority),
        (1, Some(qin)),
        "population {}, pressure {:?}",
        c.population,
        c.faiths
    );
    check_counts(sim.state());
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let turn = w.state().turn();
    for t in 1..=50 {
        w.set_turn(turn + t);
        for actor in [A, B] {
            economy::trade::settle_routes(r, &mut w, actor);
        }
        if w.state().trade_routes().is_empty() {
            break;
        }
    }
    assert!(w.state().trade_routes().is_empty());
    let sim = Simulator::from_snapshot(s);
    inspect(&sim, 1024, 1024);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .trade_tourism_q8()
            .is_empty()
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    w.move_unit(unit, PlotId::new(697));
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(r, &mut w, &mut rt);
    let sim = Simulator::from_snapshot(s);
    let a = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!a.is_visible(PlotId::new(494)));
    assert_eq!(a.city_pressure_q8(china, frontier), None);
}

#[test]
fn alliance_panel_multiplier_does_not_apply_to_founder_settlement() {
    let (sim, rome, frontier, china) = start();
    let r = stock_rules().0;
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let roman = found_at(&mut w, A, rome);
    w.edit_city(frontier, |c| c.found_religion(roman));
    found_at(&mut w, B, china);
    w.set_met(A, B);
    w.add_deal(Deal {
        from: A,
        to: B,
        terms: Terms {
            alliance: Some(Alliance::Religious),
            ..Default::default()
        },
        expires: 40,
        active: true,
    });
    w.set_alliance_points(A, B, 960);
    assert_eq!(
        religion::city_pressure_q8(r, w.state(), frontier, china),
        None
    );
    w.edit_city(china, |c| c.remove_other_religions(roman, 100));
    assert_eq!(
        religion::city_pressure_q8(r, w.state(), frontier, china),
        Some((roman, 614))
    );
    religion::settle_pressure(r, &mut w, A);
    assert_eq!(
        w.state().cities().get(china).unwrap().pressure_q8(roman),
        512
    );
}

#[test]
fn holy_city_follows_the_founding_plot_across_owners_and_resettlement() {
    let (sim, _, frontier, china) = start();
    let (r, i) = stock_rules();
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let roman = found_at(&mut w, A, frontier);
    let qin = found_at(&mut w, B, china);
    let output =
        |w: &WorldMut<'_>, city| culture::city_tourism_per_turn(r, w.state(), city).unwrap();
    assert_eq!(output(&w, frontier), 8);
    w.transfer_city(frontier, B);
    assert_eq!(output(&w, frontier), 0);
    assert_eq!(
        religion::city_pressure_q8(r, w.state(), frontier, china),
        Some((roman, 1024))
    );
    let lost = w.remove_city(frontier).unwrap();
    assert!(
        w.state()
            .religions()
            .get(roman)
            .unwrap()
            .holy_city
            .is_none()
    );
    let mut s = reload(&Simulator::from_snapshot(s)).snapshot();
    let mut w = s.world_mut(&mut log);
    let settler = spawn_at(&mut w, A, i.settler, lost.plot);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(r, &mut w, &mut rt);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    issue(
        &mut sim,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Ostia Nova".into(),
        }),
    );
    let mut s = reload(&sim).snapshot();
    let mut w = s.world_mut(&mut log);
    let new = w.state().city_at_plot(lost.plot).unwrap().0;
    assert_ne!(frontier, new);
    assert_eq!(w.state().religions().get(roman).unwrap().holy_city, new);
    assert_eq!(w.state().religions().get(qin).unwrap().holy_city, china);
    assert_eq!(output(&w, new), 8);
    assert_eq!(religion::city_pressure_q8(r, w.state(), new, china), None);
    w.edit_city(new, |c| c.add_religion_pressure(roman, 100));
    assert_eq!(
        religion::city_pressure_q8(r, w.state(), new, china),
        Some((roman, 1024))
    );
    w.edit_city(new, |c| c.add_religion_pressure(qin, 300));
    assert_eq!(
        religion::city_pressure_q8(r, w.state(), new, china),
        Some((qin, 256))
    );
    assert_eq!(output(&w, new), 8);
    check_counts(w.state());
}
