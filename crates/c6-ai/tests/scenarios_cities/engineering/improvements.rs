use crate::establish;
use super::*;
use c6_core::{Direction, ImprovementKind, ResourceKind, Yields};
use c6_core::{TechKind, UnitKind};
use c6_rules::{GovernorKind as G, GovernorPromotion as P};
use c6_sim::movement::{NavView, prepare_step, route};

fn site(key: &str) -> ImprovementKind {
    stock_rules()
        .improvements
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}
fn grant_tech(w: &mut WorldMut<'_>, key: &str) {
    w.grant_tech(
        A,
        stock_rules()
            .techs
            .iter()
            .find(|t| t.key == key)
            .unwrap()
            .kind,
    );
}
fn grant_civic(w: &mut WorldMut<'_>, key: &str) {
    w.grant_civic(
        A,
        stock_rules()
            .civics
            .iter()
            .find(|c| c.key == key)
            .unwrap()
            .kind,
    );
}
fn legal(w: &WorldMut<'_>, builder: UnitId, kind: ImprovementKind) -> bool {
    economy::can_build_improvement(w.state(), A, builder, kind).is_ok()
}
fn build(builder: UnitId, improvement: ImprovementKind) -> Command {
    Command::Unit(UnitOrder::ImproveTile {
        builder,
        improvement,
    })
}
fn tile(s: &GameState, p: PlotId) -> Yields {
    economy::plot_yields(s, p, Some(A))
}
fn tourism(s: &GameState) -> i32 {
    c6_sim::progression::culture::player_tourism_per_turn(s, A)
}
#[test]
fn legion_spends_its_charge_in_neutral_land_and_survives_fort_construction() {
    let r = stock_rules();
    let fort = site("roman_fort");
    let legion = r
        .units
        .iter()
        .find(|u| u.key == "roman_legion")
        .unwrap()
        .kind;
    let (mut sim, (soldier, builder, engineer)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 16);
        let soldier = spawn(w, A, legion, 6);
        let builder = spawn(w, A, UnitKind::Builder, 3);
        let engineer = spawn(w, A, UnitKind::MilitaryEngineer, 1);
        w.set_feature(plot(6), Feature::VolcanicSoil);
        (soldier, builder, engineer)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.legal_improvements(soldier), [fort]);
    for unit in [builder, engineer] {
        assert!(!v.legal_improvements(unit).contains(&fort));
    }
    sim.execute(A, build(soldier, fort)).unwrap();
    let u = sim.state().units().get(soldier).unwrap();
    assert!(u.acted_this_turn && u.movement.is_zero());
    assert_eq!((u.charges, u.fortified_turns), (0, 2));
    let b = sim.state().board();
    assert_eq!(b.owner(plot(6)), None);
    assert_eq!(b.improvement_owner(plot(6)), Some(A));
    assert_eq!(
        c6_sim::combat::terrain_defense_bonus(sim.state(), plot(6)),
        4
    );
    assert!(
        !sim.submit_operation(A, action(soldier, RemoveImprovement))
            .unwrap()
    );
}

#[test]
fn both_forts_allow_free_movement_until_a_hostile_unit_projects_control() {
    for fort in [ImprovementKind::Fort, site("roman_fort")] {
        for guarded in [false, true] {
            let (mut sim, mover) = scenario(&[PlayerKind::Major; 2], |w| {
                found(w, A, 2);
                let foreign = found(w, B, 15);
                w.set_war(A, B, true);
                w.claim_plot_for_city(foreign, plot(8));
                w.set_improvement(plot(8), fort);
                if guarded {
                    spawn(w, B, UnitKind::Warrior, 8);
                }
                spawn(w, A, UnitKind::Warrior, 6)
            });
            let step = prepare_step(sim.state(), A, mover, plot(7)).unwrap();
            assert_eq!(step.triggers_zoc, guarded);
            let mut rt = SimRuntime::rebuild(sim.state());
            for view in [NavView::Actual, NavView::Observed(A)] {
                let path = route(sim.state(), &mut rt, mover, plot(7), view, 50).unwrap();
                assert_eq!(path[0].remaining.is_zero(), guarded);
            }
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit {
                    unit: mover,
                    to: plot(7),
                }),
            )
            .unwrap();
            // Control locks movement while retaining the warrior's attack budget.
            let v = PlayerView::from_simulator(&sim, A).unwrap();
            let u = v.own_unit(mover).unwrap();
            assert_eq!(u.moved_into_zoc, guarded);
            assert_eq!(u.movement, c6_core::MovementPoints::from_whole(1));
            assert_eq!(v.can_step(mover, plot(6)), !guarded);
        }
    }
}

#[test]
fn visible_resources_override_terrain_and_feature_rows_without_revealing_hidden_minerals() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        let p = plot(4);
        let u = spawn(w, A, UnitKind::Builder, 4);
        w.grant_tech(A, TechKind::Mining);
        w.set_resource(p, ResourceKind::Iron);
        assert!(legal(w, u, ImprovementKind::Farm));
        assert!(!legal(w, u, ImprovementKind::Mine));
        w.grant_tech(A, r.resource(ResourceKind::Iron).reveal_tech.unwrap());
        assert!(!legal(w, u, ImprovementKind::Farm));
        assert!(legal(w, u, ImprovementKind::Mine));
        w.set_feature(p, Feature::Woods);
        assert!(!legal(w, u, ImprovementKind::Mine));
        w.set_resource(p, ResourceKind::Diamonds);
        assert!(legal(w, u, ImprovementKind::Mine));
        w.set_resource(p, ResourceKind::Wheat);
        assert!(!legal(w, u, ImprovementKind::Farm));
        w.set_feature(p, Feature::Floodplains);
        assert!(legal(w, u, ImprovementKind::Farm));
        w.set_resource(p, ResourceKind::NONE);
        w.set_feature(p, Feature::None);
        w.set_terrain(p, Terrain::Desert, false);
        assert!(!legal(w, u, ImprovementKind::Farm));
        w.set_feature(p, Feature::VolcanicSoil);
        assert!(legal(w, u, ImprovementKind::Farm) && legal(w, u, ImprovementKind::Mine));
        w.set_feature(p, Feature::None);
        w.set_terrain(p, Terrain::Plains, true);
        assert!(!legal(w, u, ImprovementKind::Farm));
        grant_civic(w, "civil_engineering");
        assert!(legal(w, u, ImprovementKind::Farm));
    });
}

#[test]
fn liang_enables_local_construction_and_only_governor_yields_expire_on_reassignment() {
    let park = site("city_park");
    let fishery = site("fishery");
    let (mut sim, (home, land, sea)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 17);
        found(w, A, 10);
        let land = spawn(w, A, UnitKind::Builder, 2);
        let sea = spawn(w, A, UnitKind::Builder, 4);
        let remote = spawn(w, A, UnitKind::Builder, 9);
        w.set_terrain(plot(4), Terrain::Coast, false);
        w.set_unit_embarked(sea, true);
        w.set_terrain(plot(5), Terrain::Coast, false);
        w.set_resource(plot(5), ResourceKind::Fish);
        w.set_river(plot(2), Direction::West);
        grant_tech(w, "sailing");
        grant_civic(w, "games_and_recreation");
        establish(
            w,
            home,
            G::Liang,
            &[P::Aquaculture, P::ParksAndRecreation],
            0,
        );
        assert!(!legal(w, land, park) && !legal(w, sea, fishery));
        w.set_first_governor_site_turns(A, G::Liang.turns_to_establish());
        assert!(legal(w, land, park) && legal(w, sea, fishery));
        assert!(!legal(w, remote, park));
        w.set_improvement(plot(1), park);
        assert!(!legal(w, land, park));
        w.set_improvement(plot(1), ImprovementKind::NONE);
        (home, land, sea)
    });
    let amenities = |s: &GameState| economy::city_net_amenities(s, home);
    let initial = amenities(sim.state());
    let base = tile(sim.state(), plot(4));
    sim.execute(A, build(land, park)).unwrap();
    sim.execute(A, build(sea, fishery)).unwrap();
    assert_eq!(amenities(sim.state()), initial + 1);
    assert_eq!(tile(sim.state(), plot(2)).culture, 400);
    assert_eq!(
        tile(sim.state(), plot(4)) - base,
        Yields::whole(2, 1, 0, 0, 0, 0)
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let original = tourism(w.state());
    w.grant_tech(A, TechKind::Flight);
    assert_eq!(tourism(w.state()), original + 4);
    w.unassign_governor(A, home);
    assert_eq!(amenities(w.state()), initial + 1);
    assert_eq!(tile(w.state(), plot(2)).culture, 100);
    assert_eq!(tourism(w.state()), original + 1);
    assert_eq!(
        tile(w.state(), plot(4)) - base,
        Yields::whole(2, 0, 0, 0, 0, 0)
    );
    w.set_improvement_pillaged(plot(2), true);
    assert_eq!(amenities(w.state()), initial);
    assert_eq!(tourism(w.state()), original);
}
#[test]
fn seasteads_and_fishing_boats_gain_mutual_production_and_reefs_supply_immediate_tourism() {
    let sea = site("seastead");
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let p = plot(4);
        let reef = w
            .state()
            .board()
            .geometry()
            .neighbor(p, Direction::SouthEast)
            .unwrap();
        w.set_terrain(reef, Terrain::Coast, false);
        w.set_feature(reef, Feature::Reef);
        w.set_terrain(p, Terrain::Ocean, false);
        w.set_terrain(plot(5), Terrain::Coast, false);
        w.claim_plot_for_city(home, plot(5));
        let u = spawn(w, A, UnitKind::Builder, 4);
        w.set_unit_embarked(u, true);
        assert!(!legal(w, u, sea));
        grant_tech(w, "seasteads");
        assert!(legal(w, u, sea));
        w.set_improvement(plot(5), sea);
        assert!(!legal(w, u, sea));
        w.set_resource(plot(5), ResourceKind::Fish);
        w.set_improvement(plot(5), ImprovementKind::FishingBoats);
        let initial = tourism(w.state());
        let base = tile(w.state(), p);
        let boats = tile(w.state(), plot(5));
        let housing = economy::city_housing(w.state(), home);
        w.set_improvement(p, sea);
        assert_eq!(tile(w.state(), p) - base, Yields::whole(2, 1, 0, 0, 1, 0));
        assert_eq!(tile(w.state(), plot(5)).production, boats.production + 100);
        assert_eq!(tourism(w.state()), initial + 1);
        assert_eq!(economy::city_housing(w.state(), home), housing + 2);
        w.set_improvement_pillaged(plot(5), true);
        assert_eq!(tile(w.state(), p).production, base.production);
        w.set_improvement_pillaged(p, true);
        assert_eq!(tourism(w.state()), initial);
    });
}

#[test]
fn lumber_mills_require_woodland_or_mercantilism_rainforest_and_follow_both_tech_bonuses() {
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        let u = spawn(w, A, UnitKind::Builder, 4);
        let p = plot(4);
        grant_tech(w, "construction");
        assert!(!legal(w, u, ImprovementKind::LumberMill));
        w.set_feature(p, Feature::Woods);
        assert!(legal(w, u, ImprovementKind::LumberMill));
        w.set_feature(p, Feature::Rainforest);
        assert!(!legal(w, u, ImprovementKind::LumberMill));
        grant_civic(w, "mercantilism");
        assert!(legal(w, u, ImprovementKind::LumberMill));
        let base = tile(w.state(), p);
        w.set_improvement(p, ImprovementKind::LumberMill);
        assert_eq!(tile(w.state(), p).production - base.production, 200);
        for (key, extra) in [("steel", 300), ("cybernetics", 400)] {
            grant_tech(w, key);
            assert_eq!(tile(w.state(), p).production - base.production, extra);
        }
    });
}

#[test]
fn wind_plants_require_clear_hills_or_shallows_and_restore_power_after_repair() {
    for (name, tech, terrain, hills, bonus) in [
        (
            "wind_farm",
            "composites",
            Terrain::Tundra,
            true,
            Yields::whole(0, 1, 2, 0, 0, 0),
        ),
        (
            "offshore_wind_farm",
            "predictive_systems",
            Terrain::Coast,
            false,
            Yields::whole(0, 2, 0, 0, 0, 0),
        ),
    ] {
        let k = site(name);
        let p = plot(2);
        let (mut sim, (city, u)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 18);
            let u = spawn(w, A, UnitKind::Builder, 2);
            w.set_unit_embarked(u, terrain.is_water());
            w.set_terrain(p, terrain, hills);
            assert!(!legal(w, u, k));
            grant_tech(w, tech);
            w.set_terrain(p, if hills { terrain } else { Terrain::Ocean }, false);
            assert!(!legal(w, u, k));
            w.set_terrain(p, terrain, hills);
            w.set_feature(p, if hills { Feature::Woods } else { Feature::Reef });
            assert!(!legal(w, u, k));
            w.set_feature(p, Feature::None);
            w.set_resource(
                p,
                if hills {
                    ResourceKind::Diamonds
                } else {
                    ResourceKind::Fish
                },
            );
            assert!(!legal(w, u, k));
            w.set_resource(p, ResourceKind::NONE);
            assert!(legal(w, u, k));
            (city, u)
        });
        let base = tile(sim.state(), p);
        let power = |s: &GameState| economy::power::free_power(s, s.cities().get(city).unwrap());
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(v.worker_improvements_at(p).contains(&k) && v.legal_improvements(u).contains(&k));
        sim.execute(A, build(u, k)).unwrap();
        assert_eq!(power(sim.state()), 2);
        assert_eq!(tile(sim.state(), p) - base, bonus);
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        establish(
            &mut w,
            city,
            G::Reyna,
            &[P::RenewableEnergy],
            G::Reyna.turns_to_establish(),
        );
        assert_eq!(power(w.state()), 4);
        assert_eq!(tile(w.state(), p).gold, base.gold + bonus.gold + 200);
        w.set_improvement_pillaged(p, true);
        assert_eq!(power(w.state()), 0);
        assert_eq!(tile(w.state(), p), base);
        w.set_unit_movement(u, w.unit(u).movement_start);
        let charges = w.state().units().get(u).unwrap().charges;
        let mut sim = Simulator::from_snapshot(state);
        sim.execute(A, action(u, RepairImprovement)).unwrap();
        assert_eq!(sim.state().units().get(u).unwrap().charges, charges);
        assert_eq!(power(sim.state()), 4);
    }
}

#[test]
fn farm_adjacency_replaces_rather_than_stacks_feudalism_after_replaceable_parts() {
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        let p = plot(4);
        w.set_improvement(p, ImprovementKind::Farm);
        let base = tile(w.state(), p).food;
        let ring = w.state().board().geometry().neighbors_raw(p);
        for &n in &ring[..3] {
            w.set_improvement(n, ImprovementKind::Farm);
        }
        assert_eq!(tile(w.state(), p).food, base);
        grant_civic(w, "feudalism");
        assert_eq!(tile(w.state(), p).food, base + 100);
        grant_tech(w, "replaceable_parts");
        assert_eq!(tile(w.state(), p).food, base + 300);
        w.set_improvement_pillaged(ring[1], true);
        assert_eq!(tile(w.state(), p).food, base + 200);
    });
}

// Windows 52, turn 396. The silk Plantation benefits from the neighboring Hacienda.
#[test]
fn plantation_production_counts_each_hacienda_after_rapid_deployment() {
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        let p = plot(4);
        w.set_improvement(p, ImprovementKind::Plantation);
        let base = tile(w.state(), p).production;
        let ring = w.state().board().geometry().neighbors_raw(p);
        w.set_improvement(ring[0], ImprovementKind::Hacienda);
        assert_eq!(tile(w.state(), p).production, base);
        w.set_improvement(ring[1], ImprovementKind::Hacienda);
        assert_eq!(tile(w.state(), p).production, base + 100);
        grant_civic(w, "rapid_deployment");
        assert_eq!(tile(w.state(), p).production, base + 200);
    });
}
