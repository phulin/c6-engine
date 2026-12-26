use super::*;
use c6_core::{ImprovementKind, ResourceKind, Yields};
use c6_rules::Feature;
use c6_sim::{
    BuilderAction::{self, *},
    progression::parks::appeal,
};
use c6_state::{climate::Lowland, works::Park};

fn command(builder: UnitId, action: BuilderAction) -> Command {
    Command::Unit(UnitOrder::BuilderAction { builder, action })
}

fn rested(sim: &Simulator, builder: UnitId) -> Simulator {
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    assert_eq!(&state, sim.state());
    state
        .world_mut(&mut DeltaLog::new())
        .edit_unit(builder, |u| {
            u.movement = u.movement_start;
            u.acted_this_turn = false;
        });
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

#[test]
fn planting_adjusts_neighbor_appeal_but_never_gives_old_growth_or_chop_credit() {
    let (r, ids) = stock_rules();
    let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(r.forest_planting.unwrap());
        p.insert_tech(ids.mining);
        spawn(w, A, ids.builder, 4)
    });
    let tile = plot(4);
    let adjacent = plot(3);
    let before = appeal(r, sim.state(), tile);
    let nearby = appeal(r, sim.state(), adjacent);
    let mut native = sim.snapshot();
    native
        .world_mut(&mut DeltaLog::new())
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
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        let builder = spawn(w, A, ids.builder, 4);
        let tile = plot(4);
        let can = |w: &WorldMut<'_>, builder| {
            economy::actions::prepare_builder_action(r, w.state(), A, builder, PlantForest).is_ok()
        };
        assert!(!can(w, builder));
        w.player_mut(A)
            .unwrap()
            .insert_civic(r.forest_planting.unwrap());
        let outside = spawn(w, A, ids.builder, 7);
        let center = spawn(w, A, ids.builder, 3);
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
        w.set_improvement(tile, ids.farm);
        assert!(!can(w, builder));
        w.set_improvement(tile, ImprovementKind::NONE);
        w.set_resource(tile, ids.wheat);
        assert!(!can(w, builder));
        w.set_resource(tile, ids.iron);
        assert!(can(w, builder));
        w.player_mut(A).unwrap().insert_tech(ids.bronze_working);
        assert!(!can(w, builder));
        w.set_resource(tile, ResourceKind::NONE);
        assert!(can(w, builder));
    });
}

#[test]
fn parks_allow_planting_but_protect_both_woods_and_resources_from_removal() {
    let (r, ids) = stock_rules();
    let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(r.forest_planting.unwrap());
        p.insert_tech(ids.mining);
        p.insert_tech(ids.pottery);
        let farmer = spawn(w, A, ids.builder, 5);
        let plots = c6_sim::progression::parks::site(w.state(), PlotId::new(101)).unwrap();
        for p in plots {
            w.claim_plot_for_city(city, p);
        }
        w.set_resource(plot(5), ids.wheat);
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
        spawn(w, A, ids.builder, 4)
    });
    sim.execute(A, command(builder, PlantForest)).unwrap();
    let sim = rested(&sim, builder);
    assert!(sim.validate(A, &command(builder, RemoveFeature)).is_err());
}
