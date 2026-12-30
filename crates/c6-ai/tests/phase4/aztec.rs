use super::*;
use c6_core::Yields;
use c6_core::{BuildingKind, DistrictKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{GreatPersonClass, Leader};
use c6_sim::state::ProductionItem::{self, Building, District};

fn eagle() -> UnitKind {
    let r = stock_rules();
    r.leader(Some(Leader::Montezuma))
        .unwrap()
        .unit(UnitKind::Warrior)
}
fn aztec(w: &mut WorldMut<'_>) {
    let r = stock_rules();
    w.edit_player_facts(A, |p| {
        p.leader = Some(Leader::Montezuma);
    });
    w.edit_player(A, |p| {
        p.unique_units.insert(eagle().index());
        p.unique_buildings.insert(
            r.leader(Some(Leader::Montezuma))
                .unwrap()
                .building(BuildingKind::Arena)
                .index(),
        );
    });
}

#[test]
fn initial_guard_and_training_replace_warriors_and_tlachtli_replaces_arena() {
    let r = stock_rules();
    let k = eagle();
    assert_eq!(k.index(), 128);
    assert_eq!(
        (r.unit(k).cost, r.unit(k).melee, r.unit(k).upgrade_to),
        (65, 28, Some(UnitKind::Swordsman))
    );
    let mut sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Montezuma],
            ..Default::default()
        },
    )
    .unwrap();
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(sim.state().units().get(p.units[1]).unwrap().kind, k);
    let settler = p.units[0];
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Tenochtitlan".into(),
        }),
    )
    .unwrap();
    let city = sim.state().players().get(A).unwrap().capital;
    let items = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_producible_items(city)
        .collect::<Vec<_>>();
    assert!(items.contains(&ProductionItem::Unit(k)));
    assert!(!items.contains(&ProductionItem::Unit(UnitKind::Warrior)));
    let b = r
        .leader(Some(Leader::Montezuma))
        .unwrap()
        .building(BuildingKind::Arena);
    let def = r.building(b);
    assert_eq!(
        (
            def.cost,
            def.maintenance,
            def.amenities,
            def.concert_tourism
        ),
        (135, 1, 2, 250)
    );
    assert_eq!(def.yields, Yields::whole(0, 0, 0, 0, 2, 2));
    assert_eq!(def.person_points, [(GreatPersonClass::General, 1)]);
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        aztec(w);
        let city = found(w, A, 3);
        found(w, B, 19);
        w.edit_player_facts(A, |facts| {
            facts.civics.insert(def.prereq_civic.unwrap().index())
        });
        economy::complete_item(
            w,
            city,
            District {
                kind: DistrictKind::EntertainmentComplex,
                plot: plot(4),
            },
        );
        city
    });
    let items = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_producible_items(city)
        .collect::<Vec<_>>();
    assert!(items.contains(&Building(b)) && !items.contains(&Building(BuildingKind::Arena)));
}

fn district_setup(leader: bool, kind: UnitKind) -> (Simulator, (CityId, UnitId)) {
    let (mut sim, pair) = scenario(&[PlayerKind::Major; 2], |w| {
        if leader {
            aztec(w);
        }
        let city = found(w, A, 3);
        found(w, B, 19);
        w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Writing.index()));
        (city, spawn(w, A, kind, 4))
    });
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city: pair.0,
            item: District {
                kind: DistrictKind::Campus,
                plot: plot(4),
            },
        }),
    )
    .unwrap();
    (sim, pair)
}

fn charge(unit: UnitId) -> Command {
    Command::Unit(UnitOrder::DistrictProduction { unit })
}

#[test]
fn district_charges_use_locked_cost_q8_and_never_generate_overflow() {
    let (mut sim, (city, unit)) = district_setup(true, UnitKind::Builder);
    let cost = sim
        .state()
        .cities()
        .get(city)
        .unwrap()
        .active_order()
        .unwrap()
        .cost;
    let d = sim.state().board().district(plot(4)).unwrap();
    assert!(c6_sim::economy::district_charge::prepare(sim.rules(), sim.state(), A, unit).is_some());
    sim.execute(A, charge(unit)).unwrap();
    let order = sim
        .state()
        .cities()
        .get(city)
        .unwrap()
        .active_order()
        .unwrap();
    assert_eq!(
        order.progress * 64 + i32::from(order.fraction),
        cost / 100 * 256 / 5 * 25
    );
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.charges, 2);
    assert!(u.movement.is_zero());
    assert!(sim.validate(A, &charge(unit)).is_err());
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.edit_unit(unit, |u| {
        u.movement = MovementPoints::ONE;
        u.charges = 1;
    });
    w.edit_city(city, |c| {
        c.queue[0].progress = cost - 100;
        c.production_overflow = 100;
    });
    let mut sim = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap(),
    );
    sim.execute(A, charge(unit)).unwrap();
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!((c.production_overflow, c.overflow_fraction), (0, 0));
    assert!(sim.state().districts().get(d).unwrap().completed);
    assert!(sim.state().units().get(unit).is_none());
}

#[test]
fn only_active_sites_allow_production_and_trait_precedes_engineer_restrictions() {
    let r = stock_rules();
    let mut keys: Vec<_> = r
        .districts
        .iter()
        .filter(|d| d.engineer_charge_percent > 0)
        .map(|d| d.key.as_str())
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["aqueduct", "bath", "canal", "dam"]);
    for (leader, k, allowed) in [
        (false, UnitKind::Builder, false),
        (false, UnitKind::MilitaryEngineer, false),
        (true, UnitKind::MilitaryEngineer, true),
        (true, UnitKind::GreatEngineer, false),
    ] {
        let (mut sim, (city, unit)) = district_setup(leader, k);
        assert_eq!(
            c6_sim::economy::district_charge::prepare(sim.rules(), sim.state(), A, unit).is_some(),
            allowed
        );
        assert_eq!(sim.validate(A, &charge(unit)).is_ok(), allowed);
        sim.execute(
            A,
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item: Building(BuildingKind::Monument),
            }),
        )
        .unwrap();
        assert!(sim.validate(A, &charge(unit)).is_err());
    }
}

#[test]
fn eagle_warrior_capture_roll_is_inclusive_and_replacement_loses_combat_grants() {
    for (roll, captured, pyramids) in [(69, true, false), (70, false, false), (69, true, true)] {
        let (sim, (a, b)) = scenario(&[PlayerKind::Major; 2], |w| {
            aztec(w);
            let city = found(w, A, 2);
            if pyramids {
                w.complete_wonder(c6_core::WonderKind::Pyramids, city, plot(3));
                let card = stock_rules()
                    .policies
                    .iter()
                    .find(|p| p.key == "serfdom")
                    .unwrap()
                    .kind;
                w.edit_player(A, |player| player.active_policies_mut().push(card));
            }
            found(w, B, 18);
            w.set_war(A, B, true);
            let a = spawn(w, A, eagle(), 7);
            let b = spawn(w, B, UnitKind::Warrior, 8);
            w.edit_unit(b, |u| {
                u.hp = 1;
                u.xp = 35;
            });
            w.edit_unit_grants(b, |g| g.experience_percent = 35);
            (a, b)
        });
        // Let the research and recruitment shuffles finish before selecting the combat draw.
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_gameplay_rng(super::combat::capture_seed(AttackMode::Melee, roll));
        let mut sim = Simulator::from_snapshot(state);
        let mut rng = sim.state().rng().gameplay;
        rng.below(12);
        rng.below(12);
        assert_eq!(rng.below(100), roll);
        attack(&mut sim, a, 8);
        let s = sim.state();
        assert_eq!(s.rng().gameplay, rng);
        assert_eq!(s.units().get(a).unwrap().plot, plot(8));
        assert!(s.units().get(b).is_none());
        let builder = s.units().iter().find(|(_, u)| u.kind == UnitKind::Builder);
        assert_eq!(builder.is_some(), captured);
        if let Some((id, u)) = builder {
            assert_ne!(id, b);
            assert_eq!(
                (u.owner, u.plot, u.hp, u.xp, u.charges),
                (A, plot(8), 100, 0, 3 + u8::from(pyramids))
            );
            assert!(u.movement.is_zero() && u.acted_this_turn);
            assert_eq!(s.captured_from(id), Some(B));
            assert_eq!(s.unit_grants(id), Default::default());
        }
    }
}

#[test]
fn barbarians_and_attacker_escorts_do_not_draw_for_combat_capture() {
    for kind in [PlayerKind::Barbarian, PlayerKind::Major] {
        let (mut sim, a) = scenario(&[PlayerKind::Major, kind], |w| {
            aztec(w);
            found(w, A, 2);
            w.set_war(A, B, true);
            let a = spawn(w, A, eagle(), 7);
            if kind == PlayerKind::Major {
                found(w, B, 18);
                let escort = spawn(w, A, UnitKind::Builder, 7);
                w.link_escort(a, escort);
            }
            let b = spawn(w, B, UnitKind::Warrior, 8);
            w.edit_unit(b, |u| u.hp = 1);
            a
        });
        let mut rng = sim.state().rng().gameplay;
        rng.below(12);
        rng.below(12);
        attack(&mut sim, a, 8);
        assert_eq!(sim.state().rng().gameplay, rng);
        assert!(
            !sim.state()
                .units()
                .iter()
                .any(|(id, _)| sim.state().captured_from(id).is_some())
        );
    }
}

#[test]
fn luxury_copies_count_once_for_attacks_and_reach_two_additional_cities() {
    let (sim, (attacker, defender)) = scenario(&[PlayerKind::Major; 2], |w| {
        aztec(w);
        for x in [1, 5, 9, 13, 17, 21] {
            found(w, A, x);
        }
        w.edit_player(A, |p| {
            p.free_luxuries = vec![(ResourceKind::Silk, 2), (ResourceKind::Wine, 1)];
        });

        economy::reconcile_luxury_amenities(w);
        w.set_war(A, B, true);
        (spawn(w, A, eagle(), 7), spawn(w, B, UnitKind::Warrior, 8))
    });
    let s = sim.state();
    let cities = &s.players().get(A).unwrap().cities;
    assert_eq!(cities.len(), 6);
    assert!(
        cities
            .iter()
            .all(|&id| s.cities().get(id).unwrap().luxury_amenities == 2)
    );
    for (id, unit, target, atk, def) in [(A, attacker, 8, 30, 20), (B, defender, 7, 20, 28)] {
        let f = PlayerView::from_simulator(&sim, id)
            .unwrap()
            .iter_legal_attacks(unit)
            .find(|p| p.target_plot == plot(target))
            .unwrap()
            .forecast;
        assert_eq!((f.attacker_strength, f.defender_strength), (atk, def));
    }
}

#[test]
fn military_engineer_contributes_to_an_aqueduct_without_the_trait() {
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 19);
        w.set_terrain(plot(5), Terrain::Mountain, false);
        w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Engineering.index()));
        (city, spawn(w, A, UnitKind::MilitaryEngineer, 4))
    });
    let item = District {
        kind: DistrictKind::Aqueduct,
        plot: plot(4),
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
    sim.execute(A, charge(unit)).unwrap();
    let order = sim
        .state()
        .cities()
        .get(city)
        .unwrap()
        .active_order()
        .unwrap();
    assert_eq!(
        order.progress * 64 + i32::from(order.fraction),
        order.cost / 100 * 256 / 5 * 25
    );
    assert_eq!(sim.state().units().get(unit).unwrap().charges, 1);
}

#[test]
fn exported_and_imported_luxuries_do_not_count_as_owned() {
    use c6_sim::state::diplomacy::{Deal, Payment, Terms};
    let (sim, attacker) = scenario(&[PlayerKind::Major; 3], |w| {
        aztec(w);
        for x in [1, 5, 9, 13, 17, 21] {
            found(w, A, x);
        }
        w.edit_player(A, |player| {
            player.free_luxuries = vec![(ResourceKind::Silk, 1)]
        });
        w.edit_player(C, |player| {
            player.free_luxuries = vec![(ResourceKind::Wine, 1)]
        });
        let payment = |k| Payment {
            resources: vec![(k, 1)],
            ..Default::default()
        };
        w.set_met(A, C);
        w.add_deal(Deal {
            from: A,
            to: C,
            active: true,
            expires: 31,
            terms: Terms {
                give: payment(ResourceKind::Silk),
                request: payment(ResourceKind::Wine),
                ..Default::default()
            },
        });
        economy::reconcile_luxury_amenities(w);
        w.set_war(A, B, true);
        spawn(w, B, UnitKind::Warrior, 8);
        spawn(w, A, eagle(), 7)
    });
    assert_eq!(
        sim.state()
            .cities()
            .iter()
            .map(|(_, c)| c.luxury_amenities)
            .sum::<i16>(),
        4
    );
    let forecast = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_legal_attacks(attacker)
        .find(|p| p.target_plot == plot(8))
        .unwrap()
        .forecast;
    assert_eq!(forecast.attacker_strength, 28);
}

#[test]
fn congress_allows_duplicate_luxuries_but_the_owned_bonus_is_per_type() {
    use c6_sim::state::congress::{Resolution, Target};
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        aztec(w);
        let city = found(w, A, 2);
        found(w, B, 18);
        w.edit_player(A, |player| {
            player.free_luxuries = vec![(ResourceKind::Silk, 2)]
        });
        w.edit_congress(|congress| {
            congress.resolutions.push(Resolution {
                target: Target::Luxury(ResourceKind::Silk),
                support: true,
            })
        });
        economy::reconcile_luxury_amenities(w);
        city
    });
    assert_eq!(sim.state().cities().get(city).unwrap().luxury_amenities, 10);
}

#[test]
fn self_play_purchase_uses_the_legal_starting_replacement() {
    use c6_ai::{HeuristicPolicy, Policy};
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        aztec(w);
        let city = found(w, A, 2);
        found(w, B, 18);
        w.edit_player(A, |player| player.set_gold(30_000));
        city
    });
    let mut policy = HeuristicPolicy::new();
    let mut rng = c6_core::Rng::from_seed(17);
    for _ in 0..12 {
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let command = policy.choose_command(&v, &mut rng);
        if matches!(
            command,
            Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                ..
            })
        ) {
            assert_eq!(
                command,
                Command::City(CityOrder::Purchase {
                    currency: c6_sim::economy::Currency::Gold,
                    city,
                    item: ProductionItem::Unit(eagle())
                })
            );
            sim.execute(A, command).unwrap();
            return;
        }
        sim.execute(A, command).unwrap();
    }
    panic!("expected a purchase after resolving opening obligations");
}

#[test]
fn eagle_conversion_copies_only_positive_build_charges() {
    let r = stock_rules();
    for (key, left, expected) in [
        ("maori_toa", 1, 1),
        ("maori_toa", 0, 3),
        ("canada_mountie", 2, 3),
    ] {
        let kind = r.units.iter().find(|d| d.key == key).unwrap().kind;
        let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            aztec(w);
            found(w, A, 2);
            found(w, B, 18);
            w.set_war(A, B, true);
            let a = spawn(w, A, eagle(), 7);
            let b = spawn(w, B, kind, 8);
            w.edit_unit(b, |u| {
                u.hp = 1;
                u.charges = left;
            });
            a
        });
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_gameplay_rng(super::combat::capture_seed(AttackMode::Melee, 0));
        let mut sim = Simulator::from_snapshot(s);
        attack(&mut sim, unit, 8);
        let (_, builder) = sim
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == UnitKind::Builder)
            .unwrap();
        assert_eq!(builder.charges, expected);
    }
}
