use super::*;
use c6_core::{ImprovementKind, ResourceKind, Yields};
use c6_core::{TechKind, UnitKind};
use c6_rules::Feature;
use c6_sim::state::{climate::Lowland, works::Park};
use c6_sim::{
    BuilderAction::{self, *},
    progression::parks::appeal,
};

fn command(builder: UnitId, action: BuilderAction) -> Command {
    Command::Unit(UnitOrder::BuilderAction { builder, action })
}

fn rested(sim: &Simulator, builder: UnitId) -> Simulator {
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    assert_eq!(&state, sim.state());
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(builder, |u| {
            u.movement = u.movement_start;
            u.acted_this_turn = false;
        });
    Simulator::from_snapshot(state)
}

#[test]
fn planting_adjusts_neighbor_appeal_but_never_gives_old_growth_or_chop_credit() {
    let r = stock_rules();
    let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        w.edit_player_facts(A, |p| {
            p.civics.insert(r.forest_planting.unwrap().index());
            p.techs.insert(TechKind::Mining.index());
        });
        spawn(w, A, UnitKind::Builder, 4)
    });
    let tile = plot(4);
    let adjacent = plot(3);
    let before = appeal(r, sim.state(), tile);
    let nearby = appeal(r, sim.state(), adjacent);
    let mut native = sim.snapshot();
    native
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_feature(tile, Feature::Woods);
    assert_eq!(appeal(r, &native, tile), before + 1);
    assert!(
        economy::actions::prepare_builder_action(r, &native, A, builder, RemoveFeature)
            .unwrap()
            .yields
            .production
            > 0
    );
    let preview = |sim: &Simulator, action| {
        PlayerView::from_simulator(sim, A)
            .unwrap()
            .builder_action_yields(builder, action)
    };
    assert_eq!(preview(&sim, PlantForest), Some(Yields::ZERO));
    sim.execute(A, command(builder, PlantForest)).unwrap();
    let unit = sim.state().units().get(builder).unwrap();
    assert_eq!(unit.charges, 2);
    assert_eq!(unit.movement, MovementPoints::ZERO);
    assert!(unit.acted_this_turn);
    assert_eq!(sim.state().board().feature(tile), Feature::Woods);
    assert!(sim.state().board().has_feature_been_added(tile));
    assert_eq!(appeal(r, sim.state(), tile), before);
    assert_eq!(appeal(r, sim.state(), adjacent), nearby + 1);
    assert_eq!(preview(&sim, RemoveFeature), None);
    let mut sim = rested(&sim, builder);
    assert_eq!(preview(&sim, RemoveFeature), Some(Yields::ZERO));
    sim.execute(A, command(builder, RemoveFeature)).unwrap();
    assert_eq!(sim.state().board().feature(tile), Feature::None);
    assert!(sim.state().board().has_feature_been_added(tile));
    assert_eq!(appeal(r, sim.state(), adjacent), nearby);
    let mut sim = rested(&sim, builder);
    sim.execute(A, command(builder, PlantForest)).unwrap();
    assert!(sim.state().units().get(builder).is_none());
    let restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    assert_eq!(&restored, sim.state());
    assert_eq!(appeal(r, &restored, tile), before);
}

#[test]
fn planting_checks_conservation_terrain_floods_and_only_visible_resources() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        let builder = spawn(w, A, UnitKind::Builder, 4);
        let tile = plot(4);
        let can = |w: &WorldMut<'_>, builder| {
            economy::actions::prepare_builder_action(r, w.state(), A, builder, PlantForest).is_ok()
        };
        assert!(!can(w, builder));
        w.edit_player_facts(A, |facts| {
            facts.civics.insert(r.forest_planting.unwrap().index())
        });
        let outside = spawn(w, A, UnitKind::Builder, 7);
        let center = spawn(w, A, UnitKind::Builder, 3);
        assert!(!can(w, outside));
        assert!(!can(w, center));
        for terrain in [
            Terrain::Desert,
            Terrain::Snow,
            Terrain::Mountain,
            Terrain::Coast,
            Terrain::Ocean,
        ] {
            w.set_terrain(tile, terrain, false);
            assert!(!can(w, builder));
        }
        for terrain in [Terrain::Grassland, Terrain::Plains, Terrain::Tundra] {
            for hills in [false, true] {
                w.set_terrain(tile, terrain, hills);
                assert!(can(w, builder));
            }
        }
        w.set_terrain(tile, Terrain::Grassland, false);
        w.set_lowland(tile, Lowland::OneMeter);
        w.set_flooded(tile, true);
        assert!(!can(w, builder));
        w.set_flooded(tile, false);
        w.set_feature(tile, Feature::Marsh);
        assert!(!can(w, builder));
        w.set_feature(tile, Feature::None);
        w.set_improvement(tile, ImprovementKind::Farm);
        assert!(!can(w, builder));
        w.set_improvement(tile, ImprovementKind::NONE);
        w.set_resource(tile, ResourceKind::Wheat);
        assert!(!can(w, builder));
        w.set_resource(tile, ResourceKind::Iron);
        assert!(can(w, builder));
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(TechKind::BronzeWorking.index())
        });
        assert!(!can(w, builder));
        w.set_resource(tile, ResourceKind::NONE);
        assert!(can(w, builder));
    });
}

#[test]
fn parks_allow_planting_but_protect_both_woods_and_resources_from_removal() {
    let r = stock_rules();
    let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        w.edit_player_facts(A, |p| {
            p.civics.insert(r.forest_planting.unwrap().index());
            p.techs.insert(TechKind::Mining.index());
            p.techs.insert(TechKind::Pottery.index());
        });
        let farmer = spawn(w, A, UnitKind::Builder, 5);
        let plots = c6_sim::progression::parks::site(w.state(), PlotId::new(101)).unwrap();
        for p in plots {
            w.claim_plot_for_city(city, p);
        }
        w.set_resource(plot(5), ResourceKind::Wheat);
        let harvest = |w: &WorldMut<'_>| {
            economy::actions::prepare_builder_action(r, w.state(), A, farmer, HarvestResource)
                .is_ok()
        };
        assert!(harvest(w));
        w.create_park(Park {
            founder: A,
            city,
            plots,
        });
        assert!(!harvest(w));
        spawn(w, A, UnitKind::Builder, 4)
    });
    sim.execute(A, command(builder, PlantForest)).unwrap();
    let sim = rested(&sim, builder);
    assert!(sim.validate(A, &command(builder, RemoveFeature)).is_err());
}

#[test]
fn calendar_and_harvest_previews_use_the_restored_speed_before_magnus() {
    use c6_rules::{GameSpeed::*, GovernorKind};
    use c6_sim::state::climate::{Consumption, Fuel, MapSize};
    let r = stock_rules();
    for (speed, year, scaled, boosted, carbon) in [
        (Online, -3920, 11, 16, 6),
        (Quick, -3940, 15, 22, 4),
        (Standard, -3960, 23, 34, 3),
        (Epic, -3975, 34, 51, 2),
        (Marathon, -3985, 69, 103, 1),
    ] {
        let mut state = GameState::new_at_speed(
            1,
            1,
            500,
            Board::new(24, 8, false, Terrain::Grassland),
            r.wonders.len(),
            speed,
        );
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.add_player(Player::new(
            A,
            "A".into(),
            PlayerKind::Major,
            192,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
        let city = found(&mut w, A, 3);
        w.set_turn(2);
        {
            w.edit_climate(|c| {
                c.map_size = Some(MapSize::Duel);
                c.account_mut(A).fuels.push(Fuel {
                    resource: ResourceKind::Coal,
                    total: Consumption {
                        weighted_q8: 256,
                        raw_q8: 256,
                    },
                    turn: Consumption::default(),
                });
            });
        };
        w.edit_player_facts(A, |p| {
            p.techs.insert(TechKind::Mining.index());
            p.techs.insert(TechKind::Pottery.index());
        });
        let wood = spawn(&mut w, A, UnitKind::Builder, 2);
        let wheat = spawn(&mut w, A, UnitKind::Builder, 4);
        w.set_feature(plot(2), Feature::Woods);
        w.set_resource(plot(4), ResourceKind::Wheat);
        for (builder, action) in [(wood, RemoveFeature), (wheat, HarvestResource)] {
            let y = economy::actions::prepare_builder_action(r, w.state(), A, builder, action)
                .unwrap()
                .yields;
            assert_eq!(y.production + y.food, scaled * 100);
        }
        let governor = GovernorKind::Magnus;
        w.edit_governors(A, |g, posts| {
            g.earned[governor as usize] = 1;
            posts[governor as usize] = city;
            g.sites.push((governor, city, 20));
        });
        c6_sim::visibility::refresh_all(&mut w);
        let sim = Simulator::from_snapshot(
            bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap(),
        );
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(sim.world().calendar_year(), year);
        assert_eq!(sim.world().calendar_month(), year * 12);
        assert_eq!(
            (
                sim.world()
                    .climate()
                    .total_co2(sim.rules(), sim.world().game_speed()),
                sim.world().climate().account(A).map_or(0, |a| a.co2(
                    sim.rules(),
                    sim.world().game_speed(),
                    false
                ))
            ),
            (carbon, carbon)
        );
        assert_eq!(
            sim.world()
                .climate()
                .temperature_change(sim.rules(), sim.world().game_speed()),
            carbon as f32 / 500.
        );
        assert_eq!(
            view.builder_action_yields(wood, RemoveFeature)
                .unwrap()
                .production,
            boosted * 100
        );
        assert_eq!(
            view.builder_action_yields(wheat, HarvestResource)
                .unwrap()
                .food,
            boosted * 100
        );
    }
}
