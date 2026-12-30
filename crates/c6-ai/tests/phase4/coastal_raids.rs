use super::*;
use c6_rules::{Leader, villages::Category};
use c6_sim::{CityOrder, CombatOrder, UnitOrder};

fn kind(key: &str) -> UnitKind {
    stock_rules()
        .0
        .units
        .iter()
        .find(|u| u.key == key)
        .unwrap()
        .kind
}

fn ship(w: &mut WorldMut<'_>, key: &str) -> UnitId {
    w.set_terrain(plot(8), Terrain::Coast, false);
    spawn(w, A, kind(key), 8)
}

fn loot(w: &mut WorldMut<'_>, unit: UnitId) {
    let gold = stock_rules()
        .0
        .promotions
        .iter()
        .find(|p| p.key == "loot")
        .unwrap()
        .kind;
    w.edit_unit(unit, |u| {
        u.promotions.insert(gold.index());
    });
}

fn raid(unit: UnitId, x: u32) -> Command {
    Command::Combat(CombatOrder::CoastalRaid {
        unit,
        plot: plot(x),
    })
}

fn visits(sim: &Simulator) -> u32 {
    let p = sim.state().players().get(A).unwrap();
    Category::TRIBAL
        .into_iter()
        .map(|cat| p.village_history.count(cat))
        .sum()
}

#[test]
fn founding_and_purchasing_activate_plots_once_without_an_entering_unit() {
    let ids = stock_rules().1;
    let (mut sim, settler) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, B, 18);
        w.place_village(plot(2));
        w.place_village(plot(3));
        w.place_village(plot(4));
        w.place_camp(plot(1), 1);
        w.player_mut(A).unwrap().set_gold(100000);
        spawn(w, A, ids.settler, 2)
    });
    let report = sim
        .execute(
            A,
            Command::Unit(UnitOrder::FoundCity {
                settler,
                name: "Port".into(),
            }),
        )
        .unwrap();
    assert_eq!(visits(&sim), 2);
    for x in [2, 3] {
        assert!(!sim.state().board().has_village(plot(x)));
        assert!(report.events.contains(&GameEvent::VillageClaimed {
            player: A,
            plot: plot(x)
        }));
    }
    assert!(report.events.contains(&GameEvent::CampCleared {
        player: A,
        plot: plot(1)
    }));
    let city = sim.state().city_at_plot(plot(2)).unwrap().0;
    let purchase = Command::City(CityOrder::PurchasePlot {
        city,
        plot: plot(4),
    });
    let buying = sim.execute(A, purchase.clone()).unwrap();
    assert_eq!(visits(&sim), 3);
    assert!(buying.events.contains(&GameEvent::VillageClaimed {
        player: A,
        plot: plot(4)
    }));
    assert!(sim.execute(A, purchase).is_err());
    assert_eq!(visits(&sim), 3);
}

#[test]
fn loot_adds_gold_to_a_camp_and_an_advanced_raider_can_also_visit_the_hut() {
    let ids = stock_rules().1;
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.place_camp(plot(7), 1);
        w.place_village(plot(9));
        let unit = ship(w, "ottoman_barbary_corsair");
        loot(w, unit);
        w.edit_unit(unit, |u| u.movement = MovementPoints::from_q8(33));
        unit
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.iter_coastal_raid_targets(unit).count(), 2);
    let camp = sim.execute(A, raid(unit, 7)).unwrap();
    assert!(camp.events.contains(&GameEvent::CampCleared {
        player: A,
        plot: plot(7)
    }));
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.gold, 10000);
    assert!(p.civic_boosts.contains(ids.c_military_tradition.index()));
    assert!(!sim.state().board().has_camp(plot(7)));
    let mut replay = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    let hut = sim.execute(A, raid(unit, 9)).unwrap();
    assert_eq!(hut, replay.execute(A, raid(unit, 9)).unwrap());
    assert_eq!(sim.state(), replay.state());
    assert!(hut.events.contains(&GameEvent::VillageClaimed {
        player: A,
        plot: plot(9)
    }));
    assert!(!sim.state().board().has_village(plot(9)));
    assert!(sim.state().players().get(A).unwrap().gold >= 15000);
    assert_eq!(visits(&sim), 1);
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(
        (u.movement.q8(), u.plot, u.attacks_remaining),
        (33, plot(8), 1)
    );
}

#[test]
fn war_movement_and_ability_gate_ordinary_raids_and_harald_gets_mine_science() {
    let ids = stock_rules().1;
    for (key, harald, war, moves, legal) in [
        ("galley", false, true, 768, false),
        ("galley", true, true, 768, true),
        ("privateer", false, false, 1024, false),
        ("privateer", false, true, 767, false),
        ("privateer", false, true, 1024, true),
        ("submarine", true, true, 768, true),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 10);
            if harald {
                w.player_mut(A).unwrap().set_leader(Some(Leader::Harald));
            }
            if war {
                w.set_war(A, B, true);
            }
            w.set_improvement(plot(9), ids.mine);
            let unit = ship(w, key);
            w.edit_unit(unit, |u| u.movement = MovementPoints::from_q8(moves));
            unit
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.iter_coastal_raid_targets(unit).next(),
            legal.then_some(plot(9)),
            "{key} {harald}"
        );
        assert_eq!(sim.execute(A, raid(unit, 9)).is_ok(), legal);
        assert_eq!(sim.state().board().is_improvement_pillaged(plot(9)), legal);
        if legal {
            let p = sim.state().players().get(A).unwrap();
            assert_eq!(p.gold, 5000);
            assert_eq!(p.science_overflow, if harald { 1500 } else { 0 });
            let u = sim.state().units().get(unit).unwrap();
            assert_eq!(
                (u.plot, u.movement, u.attacks_remaining),
                (plot(8), MovementPoints::ZERO, 1)
            );
        }
    }
}

#[test]
fn civilian_capture_or_retreat_precedes_the_improvement_and_never_pays_loot() {
    let ids = stock_rules().1;
    for key in ["builder", "settler", "great_general", "military_engineer"] {
        let (mut sim, (unit, civilian)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 10);
            found(w, B, 18);
            w.set_war(A, B, true);
            w.set_improvement(plot(9), ids.mine);
            let unit = ship(w, "privateer");
            loot(w, unit);
            let civilian = spawn(w, B, kind(key), 9);
            w.edit_unit(civilian, |u| {
                u.hp = 72;
                if key == "builder" {
                    u.charges = 1;
                }
            });
            (unit, civilian)
        });
        sim.execute(A, raid(unit, 9)).unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().gold, 0);
        assert!(!sim.state().board().is_improvement_pillaged(plot(9)));
        assert!(sim.state().units().get(unit).unwrap().movement.is_zero());
        let survivor = sim.state().units().get(civilian);
        if key == "military_engineer" {
            assert!(survivor.is_none());
            continue;
        }
        let u = if key == "great_general" {
            let u = survivor.unwrap();
            assert_eq!((u.owner, u.plot), (B, plot(10)));
            u
        } else {
            assert!(survivor.is_none());
            let u = sim
                .state()
                .units()
                .iter()
                .find_map(|(_, u)| (u.kind == kind(key)).then_some(u))
                .unwrap();
            assert_ne!(u.id, civilian);
            assert_eq!((u.owner, u.plot), (A, plot(9)));
            assert_eq!(sim.state().captured_from(u.id), Some(B));
            if key == "builder" {
                assert_eq!(u.charges, 1);
            }
            assert!(u.acted_this_turn);
            u
        };
        assert!(u.movement.is_zero());
        assert_eq!(u.hp, 72);
    }
}

#[test]
fn defensive_district_occupants_water_and_origin_block_an_otherwise_valid_raid() {
    let ids = stock_rules().1;
    for case in [
        "defender",
        "peaceful",
        "water",
        "land_origin",
        "city",
        "impassable",
        "own",
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 3], |w| {
            let city = found(w, A, 2);
            found(w, B, if case == "city" { 9 } else { 18 });
            found(w, C, 14);
            w.set_war(A, B, true);
            let unit = ship(w, "privateer");
            spawn(w, B, ids.builder, 9);
            match case {
                "defender" => {
                    spawn(w, B, ids.warrior, 9);
                }
                "peaceful" => {
                    spawn(w, C, kind("military_engineer"), 9);
                }
                "water" => w.set_terrain(plot(9), Terrain::Coast, false),
                "land_origin" => w.set_terrain(plot(8), Terrain::Grassland, false),
                "impassable" => w.set_terrain(plot(9), Terrain::Mountain, false),
                "own" => w.claim_plot_for_city(city, plot(9)),
                _ => {}
            }
            unit
        });
        let before = sim.snapshot();
        for x in [9, 10] {
            assert!(sim.execute(A, raid(unit, x)).is_err(), "{case}");
        }
        assert_eq!(sim.state(), &before);
    }
}

#[test]
fn advanced_raid_can_strip_each_building_then_the_district_and_ignores_trader_layer() {
    let ids = stock_rules().1;
    let (mut sim, (unit, city, district, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 10);
        w.set_war(A, B, true);
        let district = w.insert_district(c6_state::District {
            id: c6_core::DistrictId::NONE,
            city,
            kind: ids.campus,
            plot: plot(9),
            completed: true,
            pillaged: false,
            hp: 0,
            max_hp: 0,
            outer_hp: 0,
            outer_max_hp: 0,
            construction_cost: 0,
            suspended_progress: 0,
            suspended_fraction: 0,
            repair_air_slots: 0,
            extra_regional_range: 0,
            extra_regional_production: 0,
            extra_regional_entertainment: 0,
            strikes_remaining: 0,
            last_damage_turn: None,
        });
        w.add_city_building(city, ids.library);
        w.add_city_building(city, ids.university);
        w.edit_city(city, |c| {
            c.building_plots
                .extend([(ids.library, plot(9)), (ids.university, plot(9))])
        });
        let trader = spawn(w, A, ids.trader, 9);
        let unit = ship(w, "ottoman_barbary_corsair");
        w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
        (unit, city, district, trader)
    });
    for (i, building) in [Some(ids.university), Some(ids.library), None]
        .into_iter()
        .enumerate()
    {
        sim.execute(A, raid(unit, 9)).unwrap();
        if let Some(b) = building {
            assert!(
                sim.state()
                    .cities()
                    .get(city)
                    .unwrap()
                    .pillaged_buildings
                    .contains(b.index())
            );
        }
        assert_eq!(
            sim.state().districts().get(district).unwrap().pillaged,
            building.is_none()
        );
        assert_eq!(
            sim.state().players().get(A).unwrap().science_overflow,
            2500 * (i as i32 + 1)
        );
        assert_eq!(sim.state().units().get(trader).unwrap().owner, A);
    }
    assert!(sim.execute(A, raid(unit, 9)).is_err());
}

#[test]
fn camp_moment_uses_the_ship_location_instead_of_the_shore() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.place_camp(plot(9), 1);
        ship(w, "privateer")
    });
    sim.execute(A, raid(unit, 9)).unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, 3);
}

#[test]
fn melee_advance_and_civilian_capture_both_report_camp_dispersal() {
    let ids = stock_rules().1;
    for victim in [ids.warrior, ids.builder] {
        let (mut sim, attacker) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.set_war(A, B, true);
            w.place_camp(plot(9), 1);
            let target = spawn(w, B, victim, 9);
            w.edit_unit(target, |u| u.hp = 1);
            spawn(w, A, ids.warrior, 8)
        });
        let report = sim
            .execute(
                A,
                Command::Combat(CombatOrder::Attack {
                    attacker,
                    plot: plot(9),
                    mode: AttackMode::Melee,
                }),
            )
            .unwrap();
        assert_eq!(
            report
                .events
                .iter()
                .filter(|e| **e
                    == GameEvent::CampCleared {
                        player: A,
                        plot: plot(9)
                    })
                .count(),
            1
        );
        assert!(!sim.state().board().has_camp(plot(9)));
        assert_eq!(sim.state().players().get(A).unwrap().gold, 5000);
    }
}

#[test]
fn a_late_arriving_low_id_waits_behind_support_on_the_shore_even_after_reload() {
    let ids = stock_rules().1;
    let (sim, (unit, builder, support)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_war(A, B, true);
        let unit = ship(w, "ottoman_barbary_corsair");
        let builder = spawn(w, B, ids.builder, 10);
        let support = spawn(w, B, kind("military_engineer"), 9);
        (unit, builder, support)
    });
    assert!(builder < support);
    let mut state = sim.snapshot();
    let mut rt = SimRuntime::rebuild(&state);
    let mut deltas = DeltaLog::new();
    state.world_mut(&mut deltas).move_unit(builder, plot(9));
    rt.sync_spatial(stock_rules().0, &state, &mut deltas);
    rt.verify_matches_rebuild(&state).unwrap();
    assert_eq!(rt.units_at(plot(9)).collect::<Vec<_>>(), [support, builder]);
    let wire = bincode::serialize(&state).unwrap();
    let json = serde_json::to_string(&state).unwrap();
    for restored in [
        state,
        bincode::deserialize(&wire).unwrap(),
        serde_json::from_str(&json).unwrap(),
    ] {
        let mut sim = Simulator::from_snapshot(restored).with_runtime_verification(true);
        sim.execute(A, raid(unit, 9)).unwrap();
        assert!(sim.state().units().get(support).is_none());
        assert_eq!(sim.state().units().get(builder).unwrap().owner, B);
        sim.execute(A, raid(unit, 9)).unwrap();
        assert!(sim.state().units().get(builder).is_none());
        let new = sim.runtime().units_at(plot(9)).next().unwrap();
        assert_ne!(new, builder);
        assert_eq!(sim.state().captured_from(new), Some(B));
        assert!(sim.validate(A, &raid(unit, 9)).is_err());
    }
}

#[test]
fn raiding_unclaimed_land_tests_improvement_ownership_independently() {
    let ids = stock_rules().1;
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_improvement_by(plot(7), ids.mine, Some(A));
        w.set_improvement_by(plot(9), ids.mine, Some(B));
        ship(w, "privateer")
    });
    for x in [7, 9] {
        assert_eq!(sim.state().board().owner(plot(x)), None);
    }
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.iter_coastal_raid_targets(unit).collect::<Vec<_>>(),
        [plot(9)]
    );
    assert!(sim.execute(A, raid(unit, 7)).is_err());
    sim.execute(A, raid(unit, 9)).unwrap();
    assert_eq!(sim.state().board().improvement_owner(plot(9)), Some(B));
    assert!(sim.state().board().is_improvement_pillaged(plot(9)));
}

#[test]
fn annexation_reassigns_the_improvement_then_conquest_preserves_pillage_and_raze_removes_it() {
    let ids = stock_rules().1;
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        w.player_mut(A).unwrap().set_gold(100000);
        w.set_improvement_by(plot(4), ids.mine, Some(B));
        w.set_improvement_pillaged(plot(4), true);
        city
    });
    sim.execute(
        A,
        Command::City(CityOrder::PurchasePlot {
            city,
            plot: plot(4),
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    assert_eq!(w.state().board().improvement_owner(plot(4)), Some(A));
    assert!(!w.state().board().is_improvement_pillaged(plot(4)));
    w.set_improvement_pillaged(plot(4), true);
    w.transfer_city(city, B);
    assert_eq!(w.state().board().improvement_owner(plot(4)), Some(B));
    assert!(w.state().board().is_improvement_pillaged(plot(4)));
    w.remove_city(city);
    assert_eq!(w.state().board().improvement_owner(plot(4)), None);
    assert_eq!(w.state().board().improvement(plot(4)), None);
    assert!(!w.state().board().is_improvement_pillaged(plot(4)));
}

#[test]
fn destroyed_camp_targets_the_first_non_barbarian_arrival_on_the_primary_layer() {
    use c6_rules::barbarians::{TribeKind, TribeName};
    let (r, ids) = stock_rules();
    let (sim, tribe) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian],
        |w| {
            w.place_camp(plot(9), 1);
            let tribe = w
                .start_tribe(
                    plot(9),
                    TribeName {
                        kind: TribeKind::Melee,
                        number: 1,
                    },
                )
                .unwrap();
            let late = spawn(w, A, ids.warrior, 10);
            spawn(w, C, ids.warrior, 9);
            spawn(w, A, ids.trader, 9);
            spawn(w, B, ids.builder, 9);
            w.move_unit(late, plot(9));
            assert!(w.remove_camp(r, plot(9)));
            tribe
        },
    );
    assert_eq!(sim.state().tribes()[tribe.index()].rampage_target, Some(B));
}

#[test]
fn a_linked_raider_cannot_add_a_builder_from_a_different_location() {
    let ids = stock_rules().1;
    let (mut sim, (unit, builder, guard)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_war(A, B, true);
        let unit = ship(w, "ottoman_barbary_corsair");
        let guard = spawn(w, A, ids.warrior, 8);
        w.edit_unit(guard, |u| u.embarked = true);
        w.link_escort(unit, guard);
        let builder = spawn(w, B, ids.builder, 9);
        (unit, builder, guard)
    });
    sim.execute(A, raid(unit, 9)).unwrap();
    let s = sim.state();
    assert_eq!(s.units().get(builder).unwrap().owner, B);
    assert_eq!(
        s.escort_group(unit).members().collect::<Vec<_>>(),
        [unit, guard]
    );
}

#[test]
fn camp_dispersal_scales_unit_and_loot_rewards_separately_but_not_annexation() {
    let (r, _) = stock_rules();
    let rites = r
        .beliefs
        .iter()
        .find(|b| b.key == "initiation_rites")
        .unwrap()
        .id;
    for (speed, grant) in c6_rules::GameSpeed::ALL
        .into_iter()
        .zip([25, 33, 50, 75, 150])
    {
        let (mut sim, unit) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            w.claim_pantheon(A, rites);
            w.place_camp(plot(3), 1);
            found(w, A, 2);
            found(w, B, 18);
            w.place_camp(plot(7), 1);
            let unit = ship(w, "ottoman_barbary_corsair");
            loot(w, unit);
            unit
        });
        let p = sim.state().players().get(A).unwrap();
        assert_eq!((p.gold, p.faith), (5000, 5000));
        sim.execute(A, raid(unit, 7)).unwrap();
        let p = sim.state().players().get(A).unwrap();
        assert_eq!((p.gold, p.faith), (5000 + grant * 200, 5000 + grant * 100));
    }
}

#[test]
fn coastal_clan_clear_grants_dispersal_experience_without_the_raid_reward() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_clan_claim_counter(0);
        w.place_camp(plot(7), 1);
        ship(w, "ottoman_barbary_corsair")
    });
    sim.execute(A, raid(unit, 7)).unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().gold, 0);
    assert_eq!(sim.state().units().get(unit).unwrap().xp, 10);
    assert!(!sim.state().board().has_camp(plot(7)));
}
