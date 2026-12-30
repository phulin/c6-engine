use super::*;
use c6_core::{BeliefId, BuildingKind, DistrictKind, UnitKind};
use c6_rules::{Channel, Leader, TargetKind};
use c6_sim::modifiers::Evaluation;
use c6_sim::state::ProductionItem::{self, Building, District, Wonder};
use c6_sim::{CityOrder, CombatOrder, MovementOrder, ReligionOrder};

fn khmer(w: &mut WorldMut<'_>) {
    let r = stock_rules();
    let leader = r.leader(Some(Leader::Jayavarman)).unwrap();
    w.edit_player_facts(A, |p| {
        p.leader = Some(leader.leader);
    });
    w.edit_player(A, |p| {
        p.unique_buildings
            .insert(leader.building(BuildingKind::Temple).index());
        p.unique_units.insert(unit("khmer_domrey").index());
    });
}

fn unit(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}
fn build(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}

#[test]
fn domrey_replaces_trebuchet_for_construction_and_upgrade_and_can_move_before_firing() {
    let r = stock_rules();
    let domrey = unit("khmer_domrey");
    let trebuchet = unit("trebuchet");
    let (mut sim, (city, catapult, siege, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
        khmer(w);
        let city = found(w, A, 3);
        found(w, B, 18);
        w.edit_player_facts(A, |p| {
            p.techs.insert(r.unit(domrey).prereq_tech.unwrap().index());
        });
        w.edit_player(A, |p| {
            p.set_gold(100000);
        });
        w.set_war(A, B, true);
        (
            city,
            spawn(w, A, unit("catapult"), 3),
            spawn(w, A, domrey, 7),
            spawn(w, B, UnitKind::Warrior, 10),
        )
    });
    let choices = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_producible_items(city)
        .collect::<Vec<_>>();
    assert!(choices.contains(&ProductionItem::Unit(domrey)));
    assert!(!choices.contains(&ProductionItem::Unit(trebuchet)));
    assert_eq!(
        economy::actions::prepare_upgrade(r, sim.state(), A, catapult)
            .unwrap()
            .next_kind,
        domrey
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: siege,
            to: plot(8),
        }),
    )
    .unwrap();
    assert!(c6_sim::movement::is_in_enemy_zoc(
        sim.world(),
        enemy,
        plot(9),
        false
    ));
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: siege,
            mode: AttackMode::Bombard,
            plot: plot(10),
        }),
    )
    .unwrap();
    assert!(sim.state().units().get(enemy).is_none_or(|u| u.hp < 100));
}

#[test]
fn river_holy_site_annexes_owned_tiles_and_mirrors_modified_adjacency_as_food() {
    let r = stock_rules();
    let (sim, home) = scenario(&[PlayerKind::Major; 2], |w| {
        khmer(w);
        let home = found(w, A, 3);
        let foreign = found(w, B, 9);
        w.claim_plot_for_city(foreign, plot(5));
        w.set_river(plot(4), c6_core::Direction::East);
        w.set_terrain(plot(5), Terrain::Mountain, false);
        build(
            w,
            home,
            District {
                kind: DistrictKind::HolySite,
                plot: plot(4),
            },
        );
        home
    });
    assert_eq!(sim.state().board().city_owner(plot(5)), Some(home));
    let mut baseline = sim.snapshot();
    baseline
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_player_facts(A, |facts| facts.leader = None);
    let diff =
        economy::city_yields(r, sim.state(), home) - economy::city_yields(r, &baseline, home);
    assert_eq!((diff.faith, diff.food), (200, 300));
    let mut doubled = sim.snapshot();
    let scripture = r
        .policies
        .iter()
        .find(|p| p.key == "scripture")
        .unwrap()
        .kind;
    doubled
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_player(A, |player| player.active_policies_mut().push(scripture));
    let diff = economy::city_yields(r, &doubled, home) - economy::city_yields(r, sim.state(), home);
    assert_eq!((diff.faith, diff.food), (300, 300));
    assert_eq!(
        economy::city_housing(r, sim.state(), home) - economy::city_housing(r, &baseline, home),
        2
    );
}

#[test]
fn aqueduct_and_holy_site_farm_bonuses_stack_once_and_require_intact_districts() {
    let r = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        khmer(w);
        let home = found(w, A, 3);
        found(w, B, 18);
        w.edit_city(home, |c| c.population = 6);
        w.claim_plot_for_city(home, plot(5));
        w.claim_plot_for_city(home, plot(6));
        build(
            w,
            home,
            District {
                kind: DistrictKind::Aqueduct,
                plot: plot(4),
            },
        );
        build(
            w,
            home,
            District {
                kind: DistrictKind::HolySite,
                plot: plot(6),
            },
        );
        w.set_improvement(plot(5), c6_core::ImprovementKind::Farm);
        home
    });
    let mut state = sim.snapshot();
    let farm = |s: &GameState| economy::plot_yields(r, s, plot(5), Some(A));
    let faith = |s: &GameState| {
        Evaluation::for_city(r, s, A, city)
            .sum_yields(TargetKind::City, Channel::YieldFlat)
            .faith
    };
    let aq = state.board().district(plot(4)).unwrap();
    let holy = state.board().district(plot(6)).unwrap();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_district(aq, |d| d.pillaged = true);
    assert_eq!(
        farm(sim.state()) - farm(&state),
        c6_core::Yields::whole(2, 0, 0, 0, 0, 0)
    );
    assert_eq!(faith(sim.state()) - faith(&state), 600);
    assert_eq!(
        economy::city_net_amenities(r, sim.state(), city)
            - economy::city_net_amenities(r, &state, city),
        1
    );
    let before = farm(&state);
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_district(holy, |d| d.pillaged = true);
    assert_eq!(
        before - farm(&state),
        c6_core::Yields::whole(0, 0, 0, 0, 0, 1)
    );
}

#[test]
fn prasat_replaces_temple_and_has_one_relic_slot_and_flight_tourism_thresholds() {
    let r = stock_rules();
    let prasat = r
        .leader(Some(Leader::Jayavarman))
        .unwrap()
        .building(BuildingKind::Temple);
    let (mut sim, (city, prophet)) = scenario(&[PlayerKind::Major; 2], |w| {
        khmer(w);
        let city = found(w, A, 3);
        found(w, B, 18);
        build(
            w,
            city,
            District {
                kind: DistrictKind::HolySite,
                plot: plot(4),
            },
        );
        w.edit_player_facts(A, |p| {
            p.civics
                .insert(r.building(prasat).prereq_civic.unwrap().index());
        });
        w.edit_player(A, |p| {
            p.set_faith(100000);
        });
        w.edit_player_facts(A, |p| {
            p.pantheon = Some(BeliefId::GodOfCraftsmen);
        });
        assert!(economy::can_produce(r, w.state(), city, Building(prasat)).is_err());
        w.add_city_building(city, BuildingKind::Shrine);
        assert!(economy::can_produce(r, w.state(), city, Building(prasat)).is_ok());
        assert!(economy::can_produce(r, w.state(), city, Building(BuildingKind::Temple)).is_err());
        build(w, city, Building(prasat));
        (city, spawn(w, A, UnitKind::GreatProphet, 4))
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.iter_work_slots()
            .filter(|s| s.venue == c6_sim::state::works::Venue::Building(prasat))
            .count(),
        1
    );
    let mut state = sim.snapshot();
    assert_eq!(r.building(prasat).yields.faith, 600);
    let tourism = |s: &GameState| c6_sim::progression::culture::player_tourism_per_turn(r, s, A);
    let base = tourism(&state);
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_city(city, |c| c.population = 20);
    assert_eq!(tourism(&state), base);
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_player_facts(A, |facts| {
            facts.techs.insert(c6_core::TechKind::Flight.index())
        });
    for (pop, extra) in [(9, 0), (10, 10), (19, 10), (20, 20)] {
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_city(city, |c| c.population = pop);
        assert_eq!(tourism(&state) - base, extra);
        let culture = Evaluation::for_city(r, &state, A, city)
            .sum_yields(TargetKind::City, Channel::YieldFlat)
            .culture;
        assert_eq!(culture, i32::from(pop) * 50);
    }
    sim.execute(
        A,
        Command::Religion(ReligionOrder::FoundReligion {
            prophet,
            founder_belief: BeliefId::Tithe,
            follower_belief: BeliefId::WorkEthic,
        }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city,
            item: c6_sim::state::ProductionItem::Unit(UnitKind::Apostle),
        }),
    )
    .unwrap();
    let martyr = r
        .promotions
        .iter()
        .find(|p| p.key == "martyr")
        .unwrap()
        .kind;
    let apostle = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Apostle)
        .unwrap()
        .1;
    assert!(!apostle.promotions.contains(martyr.index()));
}

#[test]
fn angkor_wat_requires_aqueduct_and_grants_population_once_but_housing_follows_owner() {
    let r = stock_rules();
    let wat = r.wonders.iter().find(|w| w.key == "angkor_wat").unwrap();
    let item = Wonder {
        kind: wat.kind,
        plot: plot(5),
    };
    let (mut sim, (home, other, foreign)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let other = found(w, A, 10);
        let foreign = found(w, B, 18);
        w.claim_plot_for_city(home, plot(5));
        w.edit_player_facts(A, |facts| {
            facts.civics.insert(wat.prereq_civic.unwrap().index())
        });
        assert!(economy::can_produce(r, w.state(), home, item).is_err());
        build(
            w,
            home,
            District {
                kind: DistrictKind::Aqueduct,
                plot: plot(4),
            },
        );
        w.edit_city(other, |c| c.population = 3);
        (home, other, foreign)
    });
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city: home,
            item,
        }),
    )
    .unwrap();
    let housing = |s: &GameState, id| economy::city_housing(r, s, id);
    let pop = |s: &GameState, id| s.cities().get(id).unwrap().population;
    let mut state = sim.snapshot();
    assert_eq!(
        economy::credit_production(
            &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
            home,
            71000
        ),
        Some(item)
    );
    for id in [home, other] {
        assert_eq!(pop(&state, id), pop(sim.state(), id) + 1);
        assert_eq!(housing(&state, id), housing(sim.state(), id) + 1);
    }
    assert_eq!(pop(&state, foreign), 1);
    assert!(
        state
            .players()
            .get(A)
            .unwrap()
            .civic_boosts
            .contains(c6_core::CivicKind::EarlyEmpire.index())
    );
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_city(home, B);
    assert_eq!(pop(&state, home), 2);
    assert_eq!(pop(&state, foreign), 1);
    assert_eq!(housing(&state, other), housing(sim.state(), other));
    assert_eq!(housing(&state, foreign), housing(sim.state(), foreign) + 1);
}

#[test]
fn unique_unit_mask_preserves_word_boundaries_and_sorted_iteration_in_snapshots() {
    let bits = [0, 63, 64, 127, 128, 191];
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        w.edit_player(A, |p| {
            for i in bits.into_iter().rev() {
                assert!(p.unique_units.insert(i));
                assert!(!p.unique_units.insert(i));
            }
        })
    });
    let json = serde_json::to_vec(sim.state()).unwrap();
    let binary = bincode::serialize(sim.state()).unwrap();
    let states: [GameState; 2] = [
        serde_json::from_slice(&json).unwrap(),
        bincode::deserialize(&binary).unwrap(),
    ];
    for state in states {
        let mask = state.players().get(A).unwrap().unique_units;
        assert_eq!(mask.iter_ones().collect::<Vec<_>>(), bits);
        assert_eq!(mask.count(), 6);
        for i in 0..=192 {
            assert_eq!(mask.contains(i), bits.contains(&i));
        }
    }
}
