use super::super::collections::{create, creator, venue};
use super::*;
use c6_core::UnitKind;

fn buy(sim: &mut Simulator, city: CityId) {
    sim.execute(
        A,
        Command::City(CityOrder::PurchasePlot {
            city,
            plot: plot(4),
        }),
    )
    .unwrap();
}

fn frontier(w: &mut WorldMut<'_>) -> CityId {
    let city = found(w, A, 2);
    found(w, B, 18);
    w.edit_player_facts(A, |p| {
        p.civics.insert(c6_core::CivicKind::EarlyEmpire.index());
    });
    w.edit_player(A, |p| {
        p.set_gold(100000);
    });
    city
}

#[test]
fn enforced_borders_move_a_peaceful_formation_but_leave_other_layers_and_belligerents() {
    for war in [false, true] {
        let (mut sim, (city, guard, builder, missionary)) =
            scenario(&[PlayerKind::Major; 2], |w| {
                let city = frontier(w);
                if war {
                    w.set_war(A, B, true);
                }
                let guard = spawn(w, B, UnitKind::Warrior, 4);
                let builder = spawn(w, B, UnitKind::Builder, 4);
                w.link_escort(guard, builder);
                for id in [guard, builder] {
                    w.edit_unit(id, |u| u.standing_order = StandingOrder::Sleep);
                }
                (city, guard, builder, spawn(w, B, UnitKind::Missionary, 4))
            });
        let mp = sim.state().units().get(guard).unwrap().movement;
        buy(&mut sim, city);
        let s = sim.state();
        let u = s.units().get(guard).unwrap();
        assert_eq!(u.plot == plot(4), war);
        assert_eq!(u.movement, mp);
        assert_eq!(
            u.standing_order,
            if war {
                StandingOrder::Sleep
            } else {
                StandingOrder::None
            }
        );
        assert_eq!(s.units().get(builder).unwrap().plot, u.plot);
        assert_eq!(
            s.units().get(builder).unwrap().standing_order,
            StandingOrder::Sleep
        );
        assert_eq!(
            s.escort_group(guard).members().collect::<Vec<_>>(),
            [guard, builder]
        );
        assert_eq!(s.units().get(missionary).unwrap().plot, plot(4));
        assert!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .is_visible(u.plot)
        );
    }
}

#[test]
fn isolated_ship_survives_failed_expulsion_without_losing_orders() {
    let (mut sim, (city, ship)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = frontier(w);
        w.set_terrain(plot(4), Terrain::Coast, false);
        let ship = spawn(w, B, UnitKind::Galley, 4);
        w.edit_unit(ship, |u| u.standing_order = StandingOrder::Sleep);
        (city, ship)
    });
    buy(&mut sim, city);
    let ship = sim.state().units().get(ship).unwrap();
    assert_eq!(ship.plot, plot(4));
    assert_eq!(ship.standing_order, StandingOrder::Sleep);
}

#[test]
fn partially_placed_formation_keeps_its_anchor_through_reload_and_next_move() {
    let r = stock_rules();
    let (mut sim, (city, guard, ship)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = frontier(w);
        w.edit_player_facts(B, |facts| {
            facts.techs.insert(r.embark_tech.unwrap().index())
        });
        w.set_terrain(plot(4), Terrain::Coast, false);
        w.set_terrain(plot(6), Terrain::Coast, false);
        for p in w.state().board().geometry().neighbors_raw(plot(4)) {
            if p != plot(3) && p != plot(5) {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        let guard = spawn(w, B, UnitKind::Warrior, 4);
        w.edit_unit(guard, |u| u.embarked = true);
        let ship = spawn(w, B, UnitKind::Galley, 4);
        w.link_escort(guard, ship);
        (city, guard, ship)
    });
    buy(&mut sim, city);
    let mut state = sim.snapshot();
    assert_eq!(state.units().get(guard).unwrap().plot, plot(5));
    assert!(!state.units().get(guard).unwrap().embarked);
    assert_eq!(state.units().get(ship).unwrap().plot, plot(4));
    assert_eq!(
        state.escort_group(ship).members().collect::<Vec<_>>(),
        [guard, ship]
    );
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(B);
    let mut sim = Simulator::from_snapshot(
        serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap(),
    );
    let view = PlayerView::from_simulator(&sim, B).unwrap();
    assert!(
        view.iter_legal_step_moves(ship)
            .collect::<Vec<_>>()
            .contains(&plot(6))
    );
    assert!(
        view.spatial_queries(Default::default())
            .reach(ship, 1)
            .iter()
            .any(|a| a.plot == plot(6))
    );
    sim.execute(
        B,
        Command::Movement(MovementOrder::MoveUnit {
            unit: ship,
            to: plot(6),
        }),
    )
    .unwrap();
    for id in [guard, ship] {
        assert_eq!(sim.state().units().get(id).unwrap().plot, plot(6));
    }
    assert!(sim.state().units().get(guard).unwrap().embarked);
}

#[test]
fn mother_russia_founds_with_five_extra_tiles_and_only_an_active_lavra_rewards_each_work() {
    let r = stock_rules();
    for pillaged in [None, Some(true), Some(false)] {
        let (mut sim, (city, artist)) = scenario(&[PlayerKind::Major; 2], |w| {
            let leader = Some(Leader::Peter);
            w.edit_player_facts(A, |facts| facts.leader = leader);
            let city = found(w, A, 10);
            assert_eq!(w.state().cities().get(city).unwrap().territory.len(), 12);
            assert_eq!(w.state().cities().get(city).unwrap().plots_acquired, 11);
            found(w, B, 20);
            venue(w, city, 11, "museum_art");
            if let Some(damaged) = pillaged {
                let kind = r
                    .leader(leader)
                    .unwrap()
                    .district(c6_core::DistrictKind::HolySite);
                economy::complete_item(
                    w,
                    city,
                    c6_sim::state::ProductionItem::District {
                        kind,
                        plot: plot(9),
                    },
                );
                let d = w.state().board().district(plot(9)).unwrap();
                w.edit_district(d, |d| d.pillaged = damaged);
            }
            (city, creator(w, 11, "rembrandt_van_rijn"))
        });
        create(&mut sim, artist);
        assert_eq!(sim.state().units().get(artist).unwrap().charges, 0);
        assert_eq!(
            sim.state()
                .great_people()
                .individual(artist)
                .into_iter()
                .flat_map(|id| c6_sim::progression::works::remaining_works(sim.state(), id))
                .count(),
            2
        );
        assert_eq!(
            sim.state().cities().get(city).unwrap().plots_acquired,
            11 + i32::from(pillaged == Some(false))
        );
    }
}
