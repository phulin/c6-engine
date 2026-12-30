use super::*;
use c6_core::Yields;
use c6_core::{BuildingKind, ImprovementKind, ResourceKind, UnitKind};
use c6_rules::{Channel, Leader, TargetKind};
use c6_sim::{
    modifiers::Evaluation,
    progression::{culture, parks},
};

#[test]
fn etemenanki_requires_preserved_wetlands_and_only_marshes_benefit_empire_wide() {
    let r = stock_rules();
    let k = kind("etemenanki");
    assert_eq!(k.index(), 49);
    assert_eq!(r.wonder(k).yields.science, 200);
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, A, 9);
        found(w, B, 18);
        unlock(w, A, k);
        assert!(!legal(w.state(), home, k, 2));
        for terrain in [Terrain::Grassland, Terrain::Plains, Terrain::Desert] {
            w.set_terrain(plot(2), terrain, false);
            w.set_feature(plot(2), Feature::Floodplains);
            assert!(legal(w.state(), home, k, 2));
        }
        w.set_terrain(plot(2), Terrain::Grassland, false);
        w.set_feature(plot(2), Feature::Marsh);
        assert!(legal(w.state(), home, k, 2));
        for x in [4, 8] {
            w.set_feature(plot(x), Feature::Floodplains);
        }
        for x in [10, 17] {
            w.set_feature(plot(x), Feature::Marsh);
        }
        let yields = |s: &GameState| {
            [4, 8, 10, 17].map(|x| economy::plot_yields(r, s, plot(x), s.board().owner(plot(x))))
        };
        let before = yields(w.state());
        build(w, home, site(k, 2));
        assert_eq!(w.state().board().feature(plot(2)), Feature::Marsh);
        let after = yields(w.state());
        assert_eq!(after[0] - before[0], Yields::whole(0, 1, 0, 1, 0, 0));
        assert_eq!(after[1], before[1]);
        assert_eq!(after[2] - before[2], Yields::whole(0, 1, 0, 2, 0, 0));
        assert_eq!(after[3], before[3]);
        w.transfer_city(home, B);
        let captured = yields(w.state());
        assert_eq!(captured[2], before[2]);
        assert_eq!(captured[3] - before[3], Yields::whole(0, 1, 0, 2, 0, 0));
    });
}

#[test]
fn zeus_grants_unique_army_in_modifier_order_and_transfers_only_production() {
    let r = stock_rules();
    let k = kind("statue_of_zeus");
    assert_eq!(k.index(), 50);
    let hoplite = r
        .units
        .iter()
        .find(|d| d.key == "greek_hoplite")
        .unwrap()
        .kind;
    let (sim, (city, other, rival)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.edit_player_facts(A, |facts| facts.leader = Some(Leader::Pericles));
        let city = found(w, A, 4);
        let other = found(w, A, 11);
        let rival = found(w, B, 18);
        unlock(w, A, k);
        w.claim_plot_for_city(city, plot(6));
        build(
            w,
            city,
            District {
                kind: c6_core::DistrictKind::Encampment,
                plot: plot(6),
            },
        );
        assert!(!legal(w.state(), city, k, 5));
        w.add_city_building(city, BuildingKind::Barracks);
        w.set_terrain(plot(5), Terrain::Grassland, true);
        assert!(!legal(w.state(), city, k, 5));
        w.set_terrain(plot(5), Terrain::Grassland, false);
        assert!(legal(w.state(), city, k, 5));
        (city, other, rival)
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    build(&mut w, city, site(k, 5));
    let army: Vec<_> = w
        .state()
        .units()
        .iter()
        .map(|(_, u)| (u.kind, u.plot))
        .collect();
    assert_eq!(
        army.iter().map(|t| t.0).collect::<Vec<_>>(),
        [
            UnitKind::Archer,
            UnitKind::Archer,
            UnitKind::Archer,
            UnitKind::BatteringRam,
            hoplite,
            hoplite,
            hoplite
        ]
    );
    // Each creation rechecks both origins. Once both combat slots
    // are taken the remaining troops stack at the Encampment. The ram
    // uses the center's separate support slot.
    assert_eq!(
        army.iter().map(|t| t.1).collect::<Vec<_>>(),
        [6, 4, 6, 4, 6, 6, 6].map(plot)
    );
    let bonus = |s: &GameState, owner, city, kind| {
        let mut ctx = Evaluation::for_city(r, s, owner, city);
        ctx.target = Some(kind);
        ctx.sum_i32(TargetKind::City, Channel::UnitProductionPercent)
    };
    assert_eq!(bonus(w.state(), A, other, hoplite), 50);
    assert_eq!(bonus(w.state(), A, other, UnitKind::Archer), 0);
    w.transfer_city(city, B);
    assert_eq!(bonus(w.state(), A, other, hoplite), 0);
    assert_eq!(bonus(w.state(), B, rival, UnitKind::Spearman), 50);
    assert_eq!(
        w.state()
            .units()
            .iter()
            .filter(|(_, u)| u.owner == B)
            .count(),
        0
    );
}

#[test]
fn torre_grants_cheapest_building_on_other_continents_and_counts_local_luxury_copies() {
    let r = stock_rules();
    let k = kind("torre_de_belem");
    assert_eq!(k.index(), 51);
    scenario(&[PlayerKind::Major; 2], |w| {
        for x in [8, 13] {
            w.set_continent(plot(x), 2);
        }
        w.set_continent(plot(2), 1);
        let city = found(w, A, 2);
        let colony = found(w, A, 8);
        let second = found(w, A, 13);
        let target = found(w, B, 19);
        unlock(w, A, k);
        w.set_terrain(plot(3), Terrain::Coast, false);
        assert!(!legal(w.state(), city, k, 3));
        w.claim_plot_for_city(city, plot(4));
        w.set_terrain(plot(4), Terrain::Coast, false);
        build(
            w,
            city,
            District {
                kind: district("harbor"),
                plot: plot(4),
            },
        );
        w.set_feature(plot(3), Feature::Lake);
        assert!(!legal(w.state(), city, k, 3));
        w.set_feature(plot(3), Feature::None);
        assert!(legal(w.state(), city, k, 3));
        w.add_city_building(second, BuildingKind::Monument);
        w.add_city_building(second, BuildingKind::Granary);
        w.set_river(plot(13), c6_core::Direction::East);
        for b in [BuildingKind::WaterMill, BuildingKind::AncientWalls] {
            w.edit_player_facts(A, |facts| {
                facts
                    .techs
                    .insert(r.building(b).prereq_tech.unwrap().index())
            });
            assert!(
                economy::can_produce(r, w.state(), second, ProductionItem::Building(b)).is_ok()
            );
        }
        for x in [18, 20, 23] {
            w.claim_plot_for_city(target, plot(x));
            w.set_resource(plot(x), ResourceKind::Wine);
        }
        w.set_resource(plot(9), ResourceKind::Silk);
        let gold = |s: &GameState| {
            [(city, target), (colony, target), (city, colony)]
                .map(|(a, b)| economy::trade::route_yields(r, s, a, b).gold)
        };
        let before = gold(w.state());
        build(w, city, site(k, 3));
        let after = gold(w.state());
        assert_eq!(after, [before[0] + 400, before[1], before[2]]);
        let has = |c, b| w.state().cities().get(c).unwrap().has_building(b);
        assert!(!has(city, BuildingKind::Monument));
        assert!(has(colony, BuildingKind::Monument));
        assert!(has(second, BuildingKind::AncientWalls));
        assert!(!has(second, BuildingKind::WaterMill));
    });
}

#[test]
fn biosphere_triples_unclamped_free_power_for_tourism_and_follows_feature_owner() {
    let r = stock_rules();
    let k = kind("biosphere");
    assert_eq!(k.index(), 52);
    let solar = r
        .improvements
        .iter()
        .find(|d| d.key == "solar_farm")
        .unwrap()
        .kind;
    let hydro = r
        .buildings
        .iter()
        .find(|d| d.key == "hydroelectric_dam")
        .unwrap()
        .kind;
    let (sim, (city, remote)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let remote = found(w, A, 10);
        found(w, B, 18);
        unlock(w, A, k);
        w.claim_plot_for_city(city, plot(4));
        build(
            w,
            city,
            District {
                kind: district("neighborhood"),
                plot: plot(4),
            },
        );
        assert!(!legal(w.state(), city, k, 3));
        w.set_river(plot(3), c6_core::Direction::East);
        assert!(legal(w.state(), city, k, 3));
        w.set_feature(plot(11), Feature::Marsh);
        w.set_feature(plot(9), Feature::Rainforest);
        w.set_improvement(plot(1), solar);
        w.add_city_building(city, BuildingKind::Factory);
        w.add_city_building(city, BuildingKind::ResearchLab);
        w.add_city_building(remote, hydro);
        let appeal = |s: &GameState| [8, 12].map(|x| parks::appeal(r, s, plot(x)));
        let before = appeal(w.state());
        build(w, city, site(k, 3));
        assert_eq!(appeal(w.state()), before.map(|a| a + 1));
        economy::power::settle(w, A);
        let host = w.state().cities().get(city).unwrap();
        assert!(host.power_demand > 2);
        assert_eq!(host.power_supplied, host.power_demand.min(6));
        (city, remote)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.player()
            .tourism
            .locations
            .iter()
            .find(|row| row.plot == plot(1))
            .map_or(0, |row| row.lifetime),
        0
    );
    assert_eq!(
        view.player()
            .tourism
            .locations
            .iter()
            .find(|l| l.plot == plot(1))
            .map_or(0, |l| l.visitors),
        0
    );
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let tourism = |s: &GameState| culture::player_tourism_per_turn(r, s, A);
    let before = tourism(w.state());
    w.set_improvement_pillaged(plot(1), true);
    assert_eq!(tourism(w.state()), before - 6);
    w.pillage_building(remote, hydro);
    assert_eq!(tourism(w.state()), before - 24);
    w.transfer_city(city, B);
    w.add_city_building(remote, hydro);
    let after = tourism(w.state());
    w.pillage_building(remote, hydro);
    assert_eq!(tourism(w.state()), after);
}

#[test]
fn artemis_improvement_amenities_cross_borders_and_stop_at_four_tiles() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let rival = found(w, B, 10);
        w.claim_plot_for_city(rival, plot(8));
        w.claim_plot_for_city(rival, plot(7));
        for (x, kind) in [
            (5, ImprovementKind::Camp),
            (8, ImprovementKind::Pasture),
            (7, ImprovementKind::Plantation),
            (9, ImprovementKind::Camp),
        ] {
            if x == 5 {
                w.claim_plot_for_city(home, plot(x));
            }
            w.set_improvement(plot(x), kind);
        }
        let amenities = |w: &WorldMut<'_>| {
            [home, rival].map(|id| economy::city_net_amenities(r, w.state(), id))
        };
        let [a, b] = amenities(w);
        w.complete_wonder(kind("temple_artemis"), home, plot(4));
        assert_eq!(amenities(w), [a + 1, b + 2]);
        w.set_improvement_pillaged(plot(7), true);
        assert_eq!(amenities(w), [a + 1, b + 1]);
        w.set_wonder_pillaged(plot(4), true);
        assert_eq!(amenities(w), [a, b]);
        w.set_wonder_pillaged(plot(4), false);
        assert_eq!(amenities(w), [a + 1, b + 1]);
    });
}
