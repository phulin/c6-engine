use super::*;
use c6_core::{BuildingKind, ResourceKind, TechKind, UnitKind};
use c6_sim::state::{
    ProductionOrder,
    climate::{Consumption, MapSize},
};

fn industrial(w: &mut WorldMut<'_>, city: CityId) {
    economy::complete_item(
        w,
        city,
        District {
            kind: c6_core::DistrictKind::IndustrialZone,
            plot: plot(3),
        },
    );
}

#[test]
fn climate_charges_only_fuel_paid_and_keeps_unit_fractions_across_turns() {
    let r = stock_rules();
    let (mut sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let other = found(w, B, 17);
        industrial(w, home);
        w.add_city_building(home, BuildingKind::Factory);
        w.add_city_building(home, BuildingKind::CoalPowerPlant);
        w.edit_climate(|c| c.map_size = Some(MapSize::Duel));
        for (owner, city) in [(A, home), (B, other)] {
            w.edit_city(city, |c| {
                c.queue.push(ProductionOrder {
                    item: Train(UnitKind::Warrior),
                    cost: 100_000,
                    progress: 0,
                    fraction: 0,
                })
            });
            let mut p = w.player_mut(owner).unwrap();
            p.set_current_tech(Some(TechKind::Rocketry));
            p.set_current_civic(Some(r.civics.last().unwrap().kind));
        }
        spawn(w, A, UnitKind::Infantry, 4);
        let mut p = w.player_mut(A).unwrap();
        p.strategic_stock_mut()[ResourceKind::Oil.index()] = 2;
        p.strategic_stock_mut()[ResourceKind::Coal.index()] = 1;
    });
    for turn in 1..=3 {
        sim.execute(A, Command::EndTurn).unwrap();
        sim.execute(B, Command::EndTurn).unwrap();
        let climate = sim.state().climate();
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(climate.power_emissions, 3280);
        assert_eq!(climate.unit_emissions, 980 * turn.min(2));
        let account = climate.account(A).unwrap();
        let oil = account
            .fuels
            .iter()
            .find(|f| f.resource == ResourceKind::Oil)
            .unwrap();
        assert_eq!(oil.turn.weighted_q8, if turn == 3 { 0 } else { 128 });
        assert_eq!(oil.total.raw_q8, turn.min(2) * 256);
        assert_eq!(view.player_co2(), if turn == 1 { 3 } else { 5 });
        assert_eq!(view.world_co2(), view.player_co2());
        assert_eq!(view.temperature_change(), view.world_co2() as f32 / 500.);
        if turn == 2 {
            assert_eq!(climate.first_consumption, Some(2));
            assert_eq!((account.previous, account.current), (0, 3));
            assert_eq!((climate.average_change, climate.worst_change), (1, 3));
            assert_eq!(climate.next_ice_loss_turns, Some(166));
            assert_eq!(climate.next_sea_rise_turns, Some(250));
        }
        let saved = serde_json::to_vec(sim.state()).unwrap();
        sim = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap())
            .with_runtime_verification(true);
    }
}

#[test]
fn climate_advanced_power_cells_discounts_unit_start_cost_and_upkeep() {
    let r = stock_rules();
    let (sim, _) = setup(|w, city| {
        let mut p = w.player_mut(A).unwrap();
        p.insert_tech(
            r.techs
                .iter()
                .find(|t| t.key == "advanced_power_cells")
                .unwrap()
                .kind,
        );
        p.strategic_stock_mut()[ResourceKind::Oil.index()] = 4;
        economy::complete_item(w, city, Train(UnitKind::Infantry));
        for _ in 0..4 {
            economy::power::settle(w, A);
        }
    });
    let c = sim.state().climate();
    let a = c.account(A).unwrap();
    assert_eq!(
        a.fuels[0].total,
        Consumption {
            raw_q8: 512,
            weighted_q8: 256
        }
    );
    assert_eq!(c.unit_emissions, 1960);
    assert_eq!(a.co2(r, sim.state().game_speed(), false), 1);
}

#[test]
fn climate_carbon_recapture_requires_civic_and_awards_repeatable_negative_emissions() {
    let r = stock_rules();
    let project = r
        .projects
        .iter()
        .find(|p| p.key == "carbon_recapture")
        .unwrap();
    let item = Project(project.kind);
    let (sim, city) = setup(industrial);
    assert_eq!(
        economy::can_produce(r, sim.state(), city, item),
        Err("missing prerequisite civic")
    );
    let (mut sim, city) = setup(|w, city| {
        industrial(w, city);
        w.player_mut(A)
            .unwrap()
            .insert_civic(project.prereq_civic.unwrap());
    });
    for n in 1..=2 {
        set(&mut sim, city, item);
        assert_eq!(credit(&mut sim, city, 40_000), Some(item));
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.player_co2(), -50 * n);
        assert_eq!(view.player().diplomatic_favor, 30 * n);
        assert_eq!(
            sim.state().climate().account(A).unwrap().captured,
            50_000 * n
        );
    }
}

#[test]
fn duel_rail_crosses_the_threshold_before_rome_finishes_its_barrier() {
    use c6_rules::Leader;
    use c6_sim::state::climate::Fuel;
    use c6_view::climate::{FloodProtection, FuelFootprint};
    let r = stock_rules();
    let mut s = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
    .snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for actor in [A, B, C, PlayerId::new(3)] {
        let settler = *w
            .state()
            .players()
            .get(actor)
            .unwrap()
            .units
            .iter()
            .find(|&&id| w.state().units().get(id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        let site = lifecycle::can_found_city(r, w.state(), actor, settler).unwrap();
        lifecycle::apply_found_city(&mut w, actor, settler, site, String::new());
        if actor == A || actor == B {
            let mut p = w.player_mut(actor).unwrap();
            p.set_current_tech(Some(TechKind::Rocketry));
            p.set_current_civic(Some(r.civics.last().unwrap().kind));
        }
    }
    let city = w.state().players().get(A).unwrap().capital;
    let center = w.state().cities().get(city).unwrap().plot;
    let low = PlotId::new(697);
    let phase = w.state().board().lowland(low).unwrap().flood_phase();
    let barrier = r
        .buildings
        .iter()
        .find(|b| b.blocks_coastal_flooding)
        .unwrap();
    let kind = barrier.kind;
    let item = Building(kind);
    let mut p = w.player_mut(A).unwrap();
    p.insert_tech(barrier.prereq_tech.unwrap());
    p.insert_tech(TechKind::SteamPower);
    for resource in [ResourceKind::Iron, ResourceKind::Coal] {
        p.strategic_stock_mut()[resource.index()] = 1;
    }
    w.set_improvement(low, c6_core::ImprovementKind::Farm);
    let engineer = spawn_at(&mut w, A, UnitKind::MilitaryEngineer, low);
    let contributor = spawn_at(&mut w, A, UnitKind::MilitaryEngineer, center);
    let builder = spawn_at(&mut w, A, UnitKind::Builder, low);
    let (coal, before, after, turns) = match phase {
        2 => (285, 934, 938, 84),
        3 => (381, 1249, 1252, 125),
        _ => unreachable!(),
    };
    let total = Consumption {
        raw_q8: coal * 256,
        weighted_q8: coal * 256,
    };
    w.edit_climate(|c| {
        c.phase = phase - 1;
        c.modifier_percent = -20;
        let a = c.account_mut(A);
        a.current = before;
        a.fuels.push(Fuel {
            resource: ResourceKind::Coal,
            total,
            turn: Consumption::default(),
        });
    });
    c6_sim::visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(
        A,
        Command::City(CityOrder::ManageCitizen { city, plot: low }),
    )
    .unwrap();
    set(&mut sim, city, item);
    let initial = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .production_cost(city, item)
        .unwrap();
    assert_eq!(credit(&mut sim, city, 2500), None);
    set(&mut sim, city, Train(UnitKind::Scout));
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.flood_protection(low),
        Some(FloodProtection::Building {
            kind,
            production: 25
        })
    );
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .flood_protection(low),
        None
    );
    set(&mut sim, city, item);
    sim.execute(A, Command::Unit(UnitOrder::BuildRoute { engineer }))
        .unwrap();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.player_fuel_footprints().collect::<Vec<_>>(),
        [FuelFootprint {
            resource: ResourceKind::Coal,
            co2: after,
            turn_co2: 3,
            turn_consumption: 1
        }]
    );
    assert_eq!(
        view.world_fuel_footprints().next(),
        view.player_fuel_footprints().next()
    );
    assert_eq!(sim.state().climate().route_emissions, 3280);
    assert_eq!(view.climate_phase(), phase - 1);
    let saved = serde_json::to_vec(sim.state()).unwrap();
    let mut replay = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap())
        .with_runtime_verification(true);
    let mut changed = false;
    for _ in 0..sim.state().players().len() {
        let actor = sim.state().active_player();
        if actor == B {
            let city = sim.state().players().get(B).unwrap().capital;
            let cmd = Command::City(CityOrder::SetProduction {
                city,
                item: Train(UnitKind::Scout),
            });
            for game in [&mut sim, &mut replay] {
                game.execute(B, cmd.clone()).unwrap();
            }
        }
        let events = sim.execute(actor, Command::EndTurn).unwrap().events;
        assert_eq!(
            events,
            replay.execute(actor, Command::EndTurn).unwrap().events
        );
        changed |= events.contains(&GameEvent::ClimatePhaseChanged { phase });
        assert_eq!(sim.state(), replay.state());
    }
    assert!(changed);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let forecast = view.climate_forecast();
    assert_eq!(forecast.phase, phase);
    assert_eq!(forecast.points, i32::from(phase) + 1);
    assert_eq!(forecast.sea_level_cm, 50 * u16::from(phase));
    assert_eq!(forecast.ice_loss_percent, phase * 10);
    assert_eq!(forecast.next_ice_loss_turns, Some(turns));
    assert_eq!(forecast.next_sea_rise_turns, Some(turns));
    assert_eq!(forecast.hazards.storm, 3);
    assert_eq!(forecast.hazards.drought, 1);
    assert_eq!(view.flooded(low), Some(true));
    assert!(view.own_city(city).unwrap().locked_plots.contains(&low));
    assert!(view.own_city(city).unwrap().worked_plots.contains(&low));
    let cost = initial / i32::from(phase) * (i32::from(phase) + 1);
    assert_eq!(view.production_cost(city, item), Some(cost));
    let repair = Command::Unit(UnitOrder::BuilderAction {
        builder,
        action: c6_sim::BuilderAction::RepairImprovement,
    });
    assert!(sim.validate(A, &repair).is_err());
    sim.execute(A, Command::Unit(UnitOrder::RepairRoute { unit: engineer }))
        .unwrap();
    assert_eq!(sim.state().board().route(low), c6_core::RouteTier::Railroad);
    let remaining = cost * 4 / 5 - work(&sim, city).0;
    assert_eq!(credit(&mut sim, city, remaining), None);
    sim.execute(
        A,
        Command::Unit(UnitOrder::BuildingProduction { unit: contributor }),
    )
    .unwrap();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.flood_protection(low),
        Some(FloodProtection::Protected { kind })
    );
    assert_eq!(view.flooded(low), Some(false));
    assert!(sim.state().board().is_improvement_pillaged(low));
    sim.execute(A, repair).unwrap();
    assert!(!sim.state().board().is_improvement_pillaged(low));
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}
