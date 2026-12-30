use super::*;
use c6_core::Yields;
use c6_core::{DistrictKind, ImprovementKind, ResourceKind, UnitKind};
use c6_rules::{Feature, Leader};
use c6_sim::state::ProductionItem;
use c6_sim::{CityOrder, UnitOrder};

fn unit(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}
fn australia(w: &mut WorldMut<'_>) {
    let p = w.player_mut(A).unwrap();
    p.leader = Some(Leader::JohnCurtin);
    p.unique_units.insert(unit("digger").index());
}
fn baseline(s: &GameState) -> GameState {
    let mut other = s.clone();
    other
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .player_mut(A)
        .unwrap()
        .leader = None;
    other
}
#[test]
fn coastal_housing_and_appeal_thresholds_apply_only_to_the_four_eligible_districts() {
    let r = stock_rules();
    for (kind, bonus) in [
        (DistrictKind::Campus, Yields::whole(0, 0, 0, 1, 0, 0)),
        (DistrictKind::CommercialHub, Yields::whole(0, 0, 1, 0, 0, 0)),
        (DistrictKind::HolySite, Yields::whole(0, 0, 0, 0, 0, 1)),
        (DistrictKind::TheaterSquare, Yields::whole(0, 0, 0, 0, 1, 0)),
        (DistrictKind::IndustrialZone, Yields::ZERO),
    ] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            australia(w);
            let city = found(w, A, 3);
            found(w, B, 18);
            w.set_terrain(plot(2), Terrain::Coast, false);
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(4),
                },
            );
            city
        });
        let mut state = sim.snapshot();
        assert_eq!(
            economy::city_housing(r, &state, city)
                - economy::city_housing(r, &baseline(&state), city),
            3
        );
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_feature(plot(2), Feature::Lake);
        assert_eq!(
            economy::city_housing(r, &state, city),
            economy::city_housing(r, &baseline(&state), city)
        );
        for (appeal, n) in [(1, 0), (2, 1), (3, 1), (4, 3)] {
            state
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .edit_city(city, |c| c.engineers.appeal = appeal);
            let delta = economy::city_yields(r, &state, city)
                - economy::city_yields(r, &baseline(&state), city);
            let mut expected = Yields::ZERO;
            for _ in 0..n {
                expected += bonus;
            }
            assert_eq!(delta, expected, "{kind:?} at {appeal}");
        }
    }
}
#[test]
fn pasture_annexes_foreign_tiles_but_an_outback_station_does_not() {
    let r = stock_rules();
    for improvement in [ImprovementKind::Pasture, ImprovementKind::OutbackStation] {
        let (mut sim, (home, foreign, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            australia(w);
            let home = found(w, A, 3);
            let foreign = found(w, B, 9);
            w.claim_plot_for_city(foreign, plot(5));
            if improvement == ImprovementKind::Pasture {
                w.set_resource(plot(4), ResourceKind::Cattle);
                w.player_mut(A)
                    .unwrap()
                    .techs
                    .insert(c6_core::TechKind::AnimalHusbandry.index());
            } else {
                w.player_mut(A)
                    .unwrap()
                    .civics
                    .insert(r.improvement(improvement).prereq_civic.unwrap().index());
            }
            (home, foreign, spawn(w, A, UnitKind::Builder, 4))
        });
        let report = sim
            .execute(
                A,
                Command::Unit(UnitOrder::ImproveTile {
                    builder,
                    improvement,
                }),
            )
            .unwrap();
        let mut captured = 0;
        for event in report.events {
            if let GameEvent::CityPlot(row) = event {
                assert_eq!((row.player, row.city), (A, home));
                if row.plot == plot(5)
                    && row.change == c6_sim::state::reports::CityPlotChange::Acquired
                {
                    captured += 1;
                }
            }
        }
        assert_eq!(
            captured,
            usize::from(improvement == ImprovementKind::Pasture)
        );
        assert_eq!(
            sim.state().board().city_owner(plot(5)),
            Some(if improvement == ImprovementKind::Pasture {
                home
            } else {
                foreign
            })
        );
        assert_eq!(sim.state().units().get(builder).unwrap().charges, 2);
        sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    }
}

#[test]
fn outback_building_checks_unrevealed_resources_and_desert_hills() {
    let r = stock_rules();
    let k = ImprovementKind::OutbackStation;
    let (mut sim, (builder, city, before)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 19);
        let builder = spawn(w, A, UnitKind::Builder, 4);
        let legal =
            |w: &WorldMut<'_>| economy::can_build_improvement(r, w.state(), A, builder, k).is_ok();
        let guilds = r.improvement(k).prereq_civic.unwrap().index();
        w.player_mut(A)
            .unwrap()
            .civics
            .insert(c6_core::CivicKind::new(guilds as u16).index());
        assert!(!legal(w));
        australia(w);
        w.player_mut(A)
            .unwrap()
            .civics
            .remove(c6_core::CivicKind::new(guilds as u16).index());
        assert!(!legal(w));
        w.player_mut(A)
            .unwrap()
            .civics
            .insert(c6_core::CivicKind::new(guilds as u16).index());
        for (t, hills, expected) in [
            (Terrain::Plains, false, true),
            (Terrain::Grassland, false, true),
            (Terrain::Tundra, false, false),
            (Terrain::Plains, true, false),
            (Terrain::Grassland, true, false),
            (Terrain::Desert, false, true),
            (Terrain::Desert, true, true),
        ] {
            w.set_terrain(plot(4), t, hills);
            assert_eq!(legal(w), expected);
        }
        w.set_feature(plot(4), Feature::Woods);
        assert!(!legal(w));
        w.set_feature(plot(4), Feature::None);
        w.set_resource(plot(4), ResourceKind::Cattle);
        assert!(!legal(w));
        w.set_resource(plot(4), ResourceKind::Oil);
        assert!(legal(w));
        w.set_improvement(plot(2), k);
        (builder, city, economy::city_housing(r, w.state(), city))
    });
    sim.execute(
        A,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: k,
        }),
    )
    .unwrap();
    assert_eq!(economy::city_housing(r, sim.state(), city), before + 1);
}

#[test]
fn stations_and_pastures_count_intact_neighbors_using_the_new_owners_research() {
    let r = stock_rules();
    let k = ImprovementKind::OutbackStation;
    let (sim, (foreign, ring)) = scenario(&[PlayerKind::Major; 2], |w| {
        australia(w);
        found(w, A, 3);
        let foreign = found(w, B, 9);
        let ring = w
            .state()
            .board()
            .geometry()
            .neighbors_raw(plot(4))
            .into_iter()
            .filter(|&p| p != plot(3))
            .collect::<Vec<_>>();
        w.set_improvement(plot(4), k);
        for &p in &ring[..3] {
            w.set_improvement(p, k);
        }
        for &p in &ring[3..] {
            w.set_improvement(p, ImprovementKind::Pasture);
        }
        (foreign, ring)
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let y = |w: &WorldMut<'_>| {
        economy::plot_yields(r, w.state(), plot(4), w.state().board().owner(plot(4)))
    };
    assert_eq!(y(&w), Yields::whole(5, 1, 0, 0, 0, 0));
    let p = w.player_mut(A).unwrap();
    let steam = r
        .techs
        .iter()
        .find(|t| t.key == "steam_power")
        .unwrap()
        .kind
        .index();
    p.techs.insert(c6_core::TechKind::new(steam as u16).index());
    p.civics.insert(
        r.civics
            .iter()
            .find(|c| c.key == "rapid_deployment")
            .unwrap()
            .kind
            .index(),
    );
    assert_eq!(y(&w), Yields::whole(6, 2, 0, 0, 0, 0));
    for &p in &ring[..2] {
        w.set_improvement_pillaged(p, true);
    }
    assert_eq!(y(&w), Yields::whole(5, 1, 0, 0, 0, 0));
    w.set_improvement_pillaged(ring[0], false);
    w.claim_plot_for_city(foreign, plot(4));
    assert_eq!(y(&w), Yields::whole(5, 1, 0, 0, 0, 0));
    w.claim_plot_for_city(foreign, ring[3]);
    let on_pasture =
        |w: &WorldMut<'_>| economy::plot_yields(r, w.state(), ring[3], Some(B)).production;
    let initial = on_pasture(&w);
    w.player_mut(B)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::new(steam as u16).index());
    assert!(on_pasture(&w) > initial);
}

#[test]
fn digger_replaces_infantry_without_oil_and_stacks_coastal_and_away_bonuses() {
    let r = stock_rules();
    let k = unit("digger");
    for (coastal, owned, expected) in [
        (false, true, 78),
        (false, false, 83),
        (true, true, 88),
        (true, false, 93),
    ] {
        let (mut sim, (city, line, digger)) = scenario(&[PlayerKind::Major; 2], |w| {
            australia(w);
            let city = found(w, A, 3);
            found(w, B, 19);
            if owned {
                w.claim_plot_for_city(city, plot(7));
            }
            if coastal {
                w.set_terrain(plot(6), Terrain::Coast, false);
            }
            let p = w.player_mut(A).unwrap();
            p.techs.insert(r.unit(k).prereq_tech.unwrap().index());
            p.set_gold(100000);
            w.set_war(A, B, true);
            spawn(w, B, UnitKind::Warrior, 8);
            (
                city,
                spawn(w, A, unit("line_infantry"), 3),
                spawn(w, A, k, 7),
            )
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let items = v.producible_items(city);
        assert!(items.contains(&ProductionItem::Unit(k)));
        assert!(!items.contains(&ProductionItem::Unit(UnitKind::Infantry)));
        let forecast = v
            .iter_legal_attacks(digger)
            .find(|a| a.target_plot == plot(8))
            .unwrap()
            .forecast;
        assert_eq!(forecast.attacker_strength, expected);
        sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit: line }))
            .unwrap();
        assert!(
            sim.state()
                .units()
                .iter()
                .any(|(_, u)| u.kind == k && u.plot == plot(3))
        );
    }
}

#[test]
fn defense_and_liberation_refresh_production_without_stacking_through_the_tenth_turn() {
    let r = stock_rules();
    let (mut sim, (home, city, unit)) = scenario(&[PlayerKind::Major; 3], |w| {
        australia(w);
        let home = found(w, A, 2);
        found(w, B, 14);
        let city = found(w, C, 8);
        w.transfer_city(city, B);
        w.set_alive(C, false);
        w.edit_city(city, |c| {
            c.hp = 1;
            c.is_original_capital = false;
        });
        w.set_turn(2);
        w.set_war(B, A, true);
        w.set_turn(6);
        (home, city, spawn(w, A, UnitKind::Warrior, 7))
    });
    let check = |s: &GameState, factor| {
        assert_eq!(
            economy::city_yields(r, s, home).production,
            economy::city_yields(r, &baseline(s), home).production * factor
        )
    };
    check(sim.state(), 2);
    attack(&mut sim, unit, 8);
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Liberate,
        }),
    )
    .unwrap();
    check(sim.state(), 2);
    let mut s: GameState = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    assert_eq!(s.players().get(A).unwrap().city_liberated_turn, Some(6));
    for (turn, factor) in [(12, 2), (13, 2), (16, 2), (17, 1)] {
        s.world_mut(&mut c6_sim::SimRuntime::setup()).set_turn(turn);
        check(&s, factor);
    }
}
