use super::*;
use c6_core::{Direction, DistrictKind};
use c6_core::{ResourceKind, TechKind, UnitKind};
use c6_rules::{Feature, Leader};
use c6_sim::state::ProductionItem;
use c6_sim::{CityOrder, CombatOrder};

#[test]
fn district_reservation_requires_completion_before_pillage_and_repair() {
    use c6_sim::state::ProductionItem::*;
    let (mut sim, (city, raider)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 14);
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Writing.index());
        w.set_war(A, B, true);
        (city, spawn(w, B, UnitKind::Warrior, 3))
    });
    let item = District {
        kind: DistrictKind::Campus,
        plot: plot(3),
    };
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    )
    .unwrap();
    let district = sim.state().board().district(plot(3)).unwrap();
    assert!(!sim.state().districts().get(district).unwrap().completed);
    assert!(
        !sim.state()
            .cities()
            .get(city)
            .unwrap()
            .worked_plots
            .contains(&plot(3))
    );
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: true,
            city,
            item: Unit(UnitKind::Scout),
        }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::City(CityOrder::MoveProduction {
            city,
            from: 1,
            to: 0,
        }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    assert!(
        sim.validate(
            A,
            &Command::City(CityOrder::CancelProduction { city, index: 1 })
        )
        .is_err()
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    state.world_mut(&mut context).set_active_player(B);
    let mut sim = Simulator::from_snapshot(state);
    let before = sim.snapshot();
    assert!(
        !PlayerView::from_simulator(&sim, B)
            .unwrap()
            .can_pillage(raider)
    );
    assert!(
        sim.execute(B, Command::Combat(CombatOrder::Pillage { unit: raider }))
            .is_err()
    );
    assert_eq!(sim.state(), &before);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    let cost = w.state().cities().get(city).unwrap().queue[0].cost;
    // The occupied site keeps its work, but drops out of the queue.
    // Completion requires another order after the raider leaves.
    assert_eq!(economy::credit_production(&mut w, city, cost), None);
    assert!(w.state().cities().get(city).unwrap().queue.is_empty());
    assert_eq!(
        w.state()
            .districts()
            .get(district)
            .unwrap()
            .suspended_progress,
        cost
    );
    assert!(economy::can_produce(sim.rules(), w.state(), city, item).is_err());
    w.move_unit(raider, plot(4));
    w.set_active_player(A);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    assert_eq!(economy::credit_production(&mut w, city, 0), Some(item));
    w.set_active_player(B);
    w.move_unit(raider, plot(3));
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(B, Command::Combat(CombatOrder::Pillage { unit: raider }))
        .unwrap();
    assert!(sim.state().districts().get(district).unwrap().pillaged);
    assert_eq!(sim.state().players().get(B).unwrap().science_overflow, 2500);
    let mut state = sim.snapshot();
    // The raider occupies the district until it leaves.
    let mut w = state.world_mut(&mut context);
    w.set_active_player(A);
    assert!(economy::can_produce(sim.rules(), w.state(), city, RepairDistrict(district)).is_err());
    w.move_unit(raider, plot(4));
    w.set_fallout(plot(3), 3);
    assert!(economy::can_produce(sim.rules(), w.state(), city, RepairDistrict(district)).is_err());
    w.set_fallout(plot(3), 0);
    c6_sim::visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item: RepairDistrict(district),
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    let repair_cost = w.state().cities().get(city).unwrap().queue[0].cost;
    assert_eq!(
        economy::credit_production(&mut w, city, repair_cost),
        Some(RepairDistrict(district))
    );
    let d = w.state().districts().get(district).unwrap();
    assert!(d.completed && !d.pillaged);
    assert_eq!(w.state().cities().get(city).unwrap().districts.len(), 2);
}

fn district(key: &str) -> DistrictKind {
    stock_rules()
        .districts
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

fn unlock(w: &mut WorldMut<'_>, owner: PlayerId, kind: DistrictKind) {
    let d = stock_rules().district(kind);
    let p = w.player_facts_mut(owner).unwrap();
    if let Some(t) = d.prereq_tech {
        p.techs.insert(t.index());
    }
    if let Some(c) = d.prereq_civic {
        p.civics.insert(c.index());
    }
    if d.unique {
        let p = w.player_mut(owner).unwrap();
        p.unique_districts.insert(kind.index());
    }
}

fn site(kind: DistrictKind, x: u32) -> ProductionItem {
    ProductionItem::District {
        kind,
        plot: plot(x),
    }
}

fn legal(w: &WorldMut<'_>, city: CityId, kind: DistrictKind, x: u32) -> bool {
    economy::can_produce(stock_rules(), w.state(), city, site(kind, x)).is_ok()
}

fn complete(w: &mut WorldMut<'_>, city: CityId, kind: DistrictKind, x: u32) {
    economy::complete_item(w, city, site(kind, x));
}

#[test]
fn aqueduct_and_bath_need_a_source_other_than_the_center_edge() {
    for kind in [district("aqueduct"), district("bath")] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 17);
            unlock(w, A, kind);
            w.set_river(plot(3), Direction::West);
            w.recompute_fresh_water();
            assert!(w.state().board().has_fresh_water(plot(3)));
            assert!(!legal(w, city, kind, 3));
            w.set_feature(plot(4), Feature::Oasis);
            assert!(legal(w, city, kind, 3));
            w.set_feature(plot(4), Feature::None);
            w.set_terrain(plot(4), Terrain::Mountain, false);
            assert!(legal(w, city, kind, 3));
            w.set_terrain(plot(4), Terrain::Grassland, false);
            w.set_river(plot(3), Direction::East);
            assert!(legal(w, city, kind, 3));
        });
    }
}

#[test]
fn canal_requires_two_separate_water_runs_including_the_center() {
    let kind = district("canal");
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, kind);
        let ring = w.state().board().geometry().neighbors_raw(plot(3));
        assert_eq!(ring[4], plot(2));
        for mask in 0..64u8 {
            if mask & Direction::West.bit() == 0 {
                continue;
            }
            for (i, &n) in ring.iter().enumerate() {
                if n != plot(2) {
                    let t = if mask & (1 << i) != 0 {
                        Terrain::Coast
                    } else {
                        Terrain::Grassland
                    };
                    w.set_terrain(n, t, false);
                }
            }
            let starts = (0..6)
                .filter(|i| mask & (1 << i) != 0 && mask & (1 << ((i + 5) % 6)) == 0)
                .count();
            assert_eq!(legal(w, city, kind, 3), starts == 2, "{mask:06b}");
        }
        for n in ring {
            w.set_terrain(n, Terrain::Grassland, false);
        }
        w.set_terrain(plot(4), Terrain::Ocean, false);
        assert!(!legal(w, city, kind, 3));
        w.set_terrain(plot(4), Terrain::Coast, false);
        assert!(legal(w, city, kind, 3));
        w.set_terrain(plot(3), Terrain::Grassland, true);
        assert!(!legal(w, city, kind, 3));
        w.set_terrain(plot(3), Terrain::Grassland, false);
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind,
                plot: ring[5],
            },
        );
        assert!(!legal(w, city, kind, 3));
    });
}

fn floodplain(w: &mut WorldMut<'_>, x: u32, river: u32) {
    w.set_feature(plot(x), Feature::Floodplains);
    w.set_river(plot(x), Direction::East);
    w.set_river(plot(x), Direction::NorthEast);
    w.set_floodplain(plot(x), river, 0x3f);
}

#[test]
fn a_dam_requires_two_edges_of_its_assigned_floodable_river() {
    let kind = district("dam");
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, kind);
        w.set_feature(plot(3), Feature::Floodplains);
        w.set_river(plot(3), Direction::East);
        w.set_river(plot(3), Direction::NorthEast);
        assert!(!legal(w, city, kind, 3));
        w.set_floodplain(plot(3), 42, Direction::East.bit());
        assert!(!legal(w, city, kind, 3));
        w.set_floodplain(plot(3), 42, 0x3f);
        assert!(legal(w, city, kind, 3));
        city
    });
    let state: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let record = state.board().floodplain(plot(3)).unwrap();
    assert_eq!(record.river, 42);
    assert_eq!(
        record.edges,
        Direction::East.bit() | Direction::NorthEast.bit()
    );
    assert!(economy::can_produce(sim.rules(), &state, city, site(kind, 3)).is_ok());
}

#[test]
fn funded_dam_ends_the_river_race_while_immediate_creation_leaves_rivals_reserved() {
    let kind = district("dam");
    let (mut sim, (one, two, rival)) = scenario(&[PlayerKind::Major; 2], |w| {
        let one = found(w, A, 2);
        let two = found(w, A, 9);
        let rival = found(w, B, 17);
        for owner in [A, B] {
            unlock(w, owner, kind);
        }
        for x in [3, 10, 18] {
            floodplain(w, x, 11);
        }
        (one, two, rival)
    });
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city: one,
            item: site(kind, 3),
        }),
    )
    .unwrap();
    let backup = ProductionItem::Unit(UnitKind::Warrior);
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: true,
            city: one,
            item: backup,
        }),
    )
    .unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assert!(!legal(&w, two, kind, 10));
    assert!(legal(&w, rival, kind, 18));
    assert_eq!(economy::credit_production(&mut w, one, 1200), None);
    let mut instant = w.state().clone();
    complete(
        &mut instant.world_mut(&mut c6_sim::SimRuntime::setup()),
        rival,
        kind,
        18,
    );
    assert!(instant.board().district(plot(3)).is_some());
    w.set_active_player(B);
    let mut sim = Simulator::from_snapshot(s);
    let rival_item = site(kind, 18);
    sim.execute(
        B,
        Command::City(CityOrder::Produce {
            append: false,
            city: rival,
            item: rival_item,
        }),
    )
    .unwrap();
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    assert_eq!(
        economy::credit_production(&mut w, rival, 100000),
        Some(rival_item)
    );
    assert_eq!(w.state().board().district(plot(3)), None);
    let c = w.state().cities().get(one).unwrap();
    assert_eq!(c.active_order().unwrap().item, backup);
    assert_eq!(c.active_order().unwrap().progress, 0);
    assert!(c.suspended.is_empty());
    assert!(!legal(&w, one, kind, 3));
    let id = w.state().board().district(plot(18)).unwrap();
    w.edit_district(id, |d| d.pillaged = true);
    assert!(legal(&w, one, kind, 3));
    w.set_floodplain(plot(10), 12, 0x3f);
    assert!(legal(&w, two, kind, 10));
}

#[test]
fn reservation_clears_only_harvestable_resources_and_removable_features() {
    let rules = stock_rules();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        unlock(w, A, DistrictKind::Campus);
        w.set_feature(plot(3), Feature::Woods);
        assert!(!legal(w, city, DistrictKind::Campus, 3));
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Mining.index());
        assert!(legal(w, city, DistrictKind::Campus, 3));
        w.set_resource(plot(3), ResourceKind::Wheat);
        assert!(!legal(w, city, DistrictKind::Campus, 3));
        let tech = rules.resource(ResourceKind::Wheat).harvest.unwrap().tech;
        w.player_facts_mut(A).unwrap().techs.insert(tech.index());
        assert!(legal(w, city, DistrictKind::Campus, 3));
        city
    });
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item: site(DistrictKind::Campus, 3),
        }),
    )
    .unwrap();
    let board = sim.state().board();
    assert_eq!(board.feature(plot(3)), Feature::None);
    assert_eq!(board.resource(plot(3)), None);
    let city = sim.state().cities().get(city).unwrap();
    assert_eq!(city.queue[0].progress, 0);
    assert_eq!(city.population, 1);
}

#[test]
fn strategic_reveal_blocks_new_sites_but_preserves_an_existing_one() {
    let rules = stock_rules();
    let (mut sim, (one, two)) = scenario(&[PlayerKind::Major; 2], |w| {
        let one = found(w, A, 2);
        let two = found(w, A, 9);
        found(w, B, 18);
        unlock(w, A, DistrictKind::Campus);
        for x in [3, 10] {
            w.set_resource(plot(x), ResourceKind::Iron);
        }
        (one, two)
    });
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city: one,
            item: site(DistrictKind::Campus, 3),
        }),
    )
    .unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assert!(legal(&w, two, DistrictKind::Campus, 10));
    let reveal = rules.resource(ResourceKind::Iron).reveal_tech.unwrap();
    w.player_facts_mut(A).unwrap().techs.insert(reveal.index());
    assert_eq!(
        w.state().board().resource(plot(3)),
        Some(ResourceKind::Iron)
    );
    assert!(legal(&w, one, DistrictKind::Campus, 3));
    assert!(!legal(&w, two, DistrictKind::Campus, 10));
}

#[test]
fn maori_harvest_restriction_applies_to_districts_and_builders() {
    use economy::actions::{BuilderAction::HarvestResource, prepare_builder_action};
    let rules = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        unlock(w, A, DistrictKind::Campus);
        w.set_resource(plot(3), ResourceKind::Wheat);
        let tech = rules.resource(ResourceKind::Wheat).harvest.unwrap().tech;
        w.player_facts_mut(A).unwrap().techs.insert(tech.index());
        let builder = spawn(w, A, UnitKind::Builder, 3);
        assert!(legal(w, city, DistrictKind::Campus, 3));
        assert!(prepare_builder_action(rules, w.state(), A, builder, HarvestResource).is_ok());
        w.player_facts_mut(A).unwrap().leader = Some(Leader::Kupe);
        assert!(!legal(w, city, DistrictKind::Campus, 3));
        assert!(prepare_builder_action(rules, w.state(), A, builder, HarvestResource).is_err());
    });
}

#[test]
fn forest_required_for_mbanza_survives_placement_and_more_can_be_built() {
    let kind = district("mbanza");
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        w.player_facts_mut(A).unwrap().leader = Some(Leader::Mvemba);
        unlock(w, A, kind);
        assert!(!legal(w, city, kind, 3));
        w.set_feature(plot(3), Feature::Rainforest);
        assert!(legal(w, city, kind, 3));
        complete(w, city, kind, 3);
        assert_eq!(w.state().board().feature(plot(3)), Feature::Rainforest);
        w.set_feature(plot(1), Feature::Woods);
        assert!(legal(w, city, kind, 1));
    });
}

#[test]
fn water_park_and_entertainment_complex_exclude_each_other() {
    for (land, sea) in [
        ("entertainment_complex", "water_entertainment_complex"),
        ("street_carnival", "water_street_carnival"),
    ] {
        let (land, sea) = (district(land), district(sea));
        for first in [land, sea] {
            scenario(&[PlayerKind::Major; 2], |w| {
                let city = found(w, A, 2);
                found(w, B, 18);
                w.edit_city(city, |c| c.population = 7);
                for k in [land, sea] {
                    unlock(w, A, k);
                }
                w.set_terrain(plot(3), Terrain::Coast, false);
                assert!(legal(w, city, land, 1));
                assert!(legal(w, city, sea, 3));
                if first == land {
                    complete(w, city, land, 1);
                    assert!(!legal(w, city, sea, 3));
                } else {
                    complete(w, city, sea, 3);
                    assert!(!legal(w, city, land, 1));
                }
            });
        }
    }
}

#[test]
fn district_elevation_and_coastal_land_access_are_mandatory() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        for (key, hill) in [
            ("acropolis", true),
            ("seowon", true),
            ("spaceport", false),
            ("aerodrome", false),
        ] {
            let k = district(key);
            unlock(w, A, k);
            w.set_terrain(plot(3), Terrain::Plains, !hill);
            assert!(!legal(w, city, k, 3), "{key}");
            w.set_terrain(plot(3), Terrain::Plains, hill);
            assert!(legal(w, city, k, 3), "{key}");
        }
        let harbor = district("harbor");
        unlock(w, A, harbor);
        w.claim_plot_for_city(city, plot(4));
        w.set_terrain(plot(4), Terrain::Coast, false);
        for n in w.state().board().geometry().neighbors_raw(plot(4)) {
            w.set_terrain(n, Terrain::Coast, false);
        }
        assert!(!legal(w, city, harbor, 4));
        w.set_terrain(plot(3), Terrain::Grassland, false);
        assert!(legal(w, city, harbor, 4));
        w.set_feature(plot(4), Feature::Reef);
        assert!(!legal(w, city, harbor, 4));
    });
}

#[test]
fn another_neighborhood_in_the_same_city_uses_the_first_price() {
    let kind = district("neighborhood");
    let rules = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let second = found(w, A, 9);
        found(w, B, 17);
        unlock(w, A, kind);
        let first = economy::production_cost_hundredths(rules, w.state(), A, site(kind, 3));
        complete(w, city, kind, 3);
        for i in 0..rules.techs.len() {
            w.player_facts_mut(A)
                .unwrap()
                .techs
                .insert(TechKind::new(i as u16).index());
        }
        assert!(legal(w, city, kind, 1));
        assert!(legal(w, second, kind, 10));
        assert_eq!(
            economy::production_cost_hundredths(rules, w.state(), A, site(kind, 1)),
            first
        );
        assert!(economy::production_cost_hundredths(rules, w.state(), A, site(kind, 10)) > first);
    });
}

#[test]
fn generated_floodplains_keep_their_own_river_edges() {
    use c6_sim::{MapProfile, MatchConfig};
    let sim = Simulator::new_stock(MatchConfig {
        profile: MapProfile::StandardContinents,
        ..MatchConfig::default()
    });
    let board = sim.state().board();
    let mut candidates = 0;
    for i in 0..board.plot_count() {
        let p = PlotId::new(i as u32);
        if board.feature(p) != Feature::Floodplains {
            continue;
        }
        let f = board
            .floodplain(p)
            .expect("generated floodplain with no river");
        assert_eq!(f.plot, p);
        assert_ne!(f.edges, 0);
        assert_eq!(f.edges & !board.edge_masks(p).0, 0);
        for dir in Direction::ALL {
            if f.edges & dir.bit() == 0 {
                continue;
            }
            let n = board.geometry().neighbor(p, dir).unwrap();
            if let Some(other) = board.floodplain(n) {
                assert_eq!(
                    f.river == other.river,
                    other.edges & dir.opposite().bit() != 0
                );
            }
        }
        candidates += usize::from(f.edges.count_ones() >= 2);
    }
    assert!(candidates > 0);
}
