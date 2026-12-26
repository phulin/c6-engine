use c6_core::{CityId, MovementPoints, PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{AttackMode, Terrain, stock_rules};
use c6_sim::{
    CaptureDisposition as Choice, Command, CommandError, GameEvent, Obligation, SimRuntime,
    Simulator, economy, lifecycle,
};
use c6_state::{Board, DeltaLog, GameState, Player, PlayerKind, StandingOrder, Unit, WorldMut};
use c6_view::PlayerView;

const A: PlayerId = PlayerId::new(0);
const B: PlayerId = PlayerId::new(1);
const C: PlayerId = PlayerId::new(2);

fn plot(x: u32) -> PlotId {
    PlotId::new(3 * 24 + x)
}

fn spawn(w: &mut WorldMut<'_>, owner: PlayerId, kind: UnitKind, x: u32) -> UnitId {
    let def = stock_rules().0.unit(kind);
    let mp = MovementPoints::from_whole(def.base_movement as u32);
    w.spawn_unit(Unit {
        id: UnitId::NONE,
        tribe: None,
        owner,
        kind,
        plot: plot(x),
        hp: 100,
        movement: mp,
        movement_start: mp,
        has_moved: false,
        attacks_remaining: 1,
        charges: def.charges,
        xp: 0,
        level: 0,
        promotions: Default::default(),
        formation: Default::default(),
        exit_cost: Default::default(),
        escort: None,
        fortified_turns: 0,
        embarked: false,
        standing_order: StandingOrder::None,
        acted_this_turn: false,
        religion: None,
    })
}

fn found(w: &mut WorldMut<'_>, owner: PlayerId, x: u32) -> CityId {
    let (rules, ids) = stock_rules();
    let settler = spawn(w, owner, ids.settler, x);
    lifecycle::apply_found_city(rules, ids, w, owner, settler, plot(x), format!("City {x}"))
}

fn scenario<T>(
    players: &[PlayerKind],
    setup: impl FnOnce(&mut WorldMut<'_>) -> T,
) -> (Simulator, T) {
    let (rules, ids) = stock_rules();
    let mut state = GameState::new(
        1,
        1,
        200,
        Board::new(24, 8, false, Terrain::Grassland),
        rules.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for &kind in players {
        w.add_player(Player::new(
            PlayerId::NONE,
            format!("{kind:?}"),
            kind,
            192,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            ids.chiefdom,
        ));
    }
    let out = setup(&mut w);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(rules, &mut w, &mut rt);
    (
        Simulator::from_snapshot(state).with_runtime_verification(true),
        out,
    )
}

fn attack(sim: &mut Simulator, unit: UnitId, x: u32) {
    sim.execute(
        A,
        Command::Attack {
            attacker: unit,
            plot: plot(x),
            mode: AttackMode::Melee,
        },
    )
    .unwrap();
}

#[test]
fn capture_blocks_victory_and_other_orders_until_resolved_even_after_resume() {
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        w.edit_city(city, |c| c.hp = 1);
        w.set_war(A, B, true);
        (city, spawn(w, A, stock_rules().1.warrior, 7))
    });
    attack(&mut sim, unit, 8);
    let saved = sim.snapshot();
    assert_eq!(saved.victory(), None);
    assert_eq!(saved.cities().get(city).unwrap().loyalty, 50);
    let mut sim = Simulator::from_snapshot(
        serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap(),
    )
    .with_runtime_verification(true);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.legal_dispositions(city).collect::<Vec<_>>(),
        [Choice::Keep]
    );
    assert_eq!(view.obligations(), sim.obligations(A));
    assert_eq!(
        sim.execute(A, Command::EndTurn),
        Err(CommandError::PendingObligation(Obligation::ResolveCapture(
            city
        )))
    );
    for disposition in [Choice::Raze, Choice::Liberate] {
        assert!(
            sim.execute(A, Command::ResolveCapture { city, disposition })
                .is_err()
        );
    }
    assert_eq!(sim.state(), &saved);
    sim.execute(
        A,
        Command::ResolveCapture {
            city,
            disposition: Choice::Keep,
        },
    )
    .unwrap();
    assert_eq!(sim.state().victory().unwrap().winner, A);
    assert!(!sim.state().players().get(B).unwrap().alive);
}

#[test]
fn raze_and_liberation_branch_from_one_capture() {
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 3], |w| {
        found(w, A, 2);
        found(w, B, 14);
        let city = found(w, C, 8);
        w.transfer_city(city, B);
        w.player_mut(C).unwrap().alive = false;
        w.edit_city(city, |c| {
            c.hp = 1;
            c.is_original_capital = false;
        });
        w.set_war(A, B, true);
        (city, spawn(w, A, stock_rules().1.warrior, 7))
    });
    attack(&mut sim, unit, 8);
    let mut branch = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    sim.execute(
        A,
        Command::ResolveCapture {
            city,
            disposition: Choice::Liberate,
        },
    )
    .unwrap();
    let restored = sim.state().players().get(C).unwrap();
    assert!(restored.alive);
    assert_eq!(restored.capital, city);
    assert_eq!(sim.state().cities().get(city).unwrap().loyalty, 100);
    assert_ne!(sim.state().units().get(unit).unwrap().plot, plot(8));
    let territory = sim.state().cities().get(city).unwrap().territory.clone();
    branch
        .execute(
            A,
            Command::ResolveCapture {
                city,
                disposition: Choice::Raze,
            },
        )
        .unwrap();
    assert!(branch.state().cities().get(city).is_none());
    for p in territory {
        assert_eq!(sim.state().board().owner(p), Some(C));
        assert_eq!(branch.state().board().owner(p), None);
        assert_eq!(branch.state().board().district(p), None);
    }
}

#[test]
fn rebellions_reuse_free_player_and_skip_eliminated_actor() {
    let (mut sim, cities) = scenario(
        &[
            PlayerKind::CityState,
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::Major,
        ],
        |w| {
            found(w, A, 21);
            let cities = [found(w, B, 6), found(w, B, 14)];
            let big = found(w, C, 10);
            w.set_met(B, C);
            found(w, PlayerId::new(3), 2);
            w.edit_city(big, |c| c.population = 30);
            for city in cities {
                w.edit_city(city, |c| c.loyalty = 1);
            }
            cities
        },
    );
    let report = sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| matches!(e, GameEvent::CityRebelled { .. }))
            .count(),
        2
    );
    assert_eq!(sim.state().active_player(), C);
    let free = PlayerId::new(4);
    assert_eq!(sim.state().players().slot_count(), 5);
    let p = sim.state().players().get(free).unwrap();
    assert_eq!(p.kind, PlayerKind::FreeCities);
    assert_eq!(p.capital, CityId::NONE);
    assert_eq!(p.cities, cities);
    assert!(sim.state().is_at_war(free, C));
    assert_eq!(sim.state().starting_majors(), 3);
    for id in cities {
        let city = sim.state().cities().get(id).unwrap();
        assert_eq!(city.loyalty, 100);
        assert_eq!(city.original_owner, B);
        assert!(p.visible.contains(city.plot.index()));
    }
}

#[test]
fn loyalty_thresholds_scale_non_food_and_surplus_separately() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, B, 14);
        found(w, A, 2)
    });
    let base = economy::city_yields(sim.rules(), sim.state(), city);
    assert_eq!(base.food, 400);
    for (level, pct, growth) in [
        (100, 0, 200),
        (76, 0, 200),
        (75, -25, 150),
        (51, -25, 150),
        (50, -50, 50),
        (26, -50, 50),
        (25, -100, 0),
        (0, -100, 0),
    ] {
        let mut state = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.edit_city(city, |c| c.loyalty = level);
        let mut expected = base.scale_percent(pct);
        expected.food = base.food;
        assert_eq!(economy::city_yields(sim.rules(), w.state(), city), expected);
        economy::settle_city_activation(sim.rules(), &mut w, sim.runtime(), city);
        assert_eq!(w.state().cities().get(city).unwrap().food_stored, growth);
    }
}

#[test]
fn swap_is_atomic_and_charges_each_directed_cost() {
    let (mut sim, (first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 14);
        w.set_feature(plot(4), c6_rules::Feature::Woods);
        let ids = stock_rules().1;
        (spawn(w, A, ids.warrior, 3), spawn(w, A, ids.warrior, 4))
    });
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_swap_units(first, second)
    );
    sim.execute(A, Command::SwapUnits { first, second })
        .unwrap();
    let units = sim.state().units();
    assert_eq!(units.get(first).unwrap().movement, MovementPoints::ZERO);
    assert_eq!(units.get(second).unwrap().movement, MovementPoints::ONE);
    assert_eq!(sim.runtime().units_at(plot(4)).next(), Some(first));
    let saved = sim.snapshot();
    assert!(
        sim.execute(
            A,
            Command::SwapUnits {
                first: second,
                second: first
            }
        )
        .is_err()
    );
    assert_eq!(&saved, sim.state());
}

#[test]
fn harvest_spends_one_charge_and_chop_completes_production_immediately() {
    use c6_sim::BuilderAction::*;
    use c6_state::ProductionItem;
    let ids = stock_rules().1;
    let (mut sim, (city, chopper, farmer)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 14);
        let mut p = w.player_mut(A).unwrap();
        p.techs.insert(ids.mining.index());
        p.techs.insert(ids.pottery.index());
        drop(p);
        w.set_feature(plot(1), c6_rules::Feature::Woods);
        w.set_resource(plot(3), ids.wheat);
        (
            city,
            spawn(w, A, ids.builder, 1),
            spawn(w, A, ids.builder, 3),
        )
    });
    let item = ProductionItem::Unit(ids.scout);
    sim.execute(A, Command::SetProduction { city, item })
        .unwrap();
    let command = |builder, action| Command::BuilderAction { builder, action };
    let saved = sim.snapshot();
    assert!(sim.execute(A, command(chopper, HarvestResource)).is_err());
    assert_eq!(&saved, sim.state());
    let reward = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .builder_action_yields(chopper, RemoveFeature)
        .unwrap();
    let report = sim.execute(A, command(chopper, RemoveFeature)).unwrap();
    let cost = sim.rules().unit(ids.scout).cost * 100;
    let c = sim.state().cities().get(city).unwrap();
    if reward.production >= cost {
        assert!(
            report
                .events
                .contains(&GameEvent::ProductionCompleted { city, item })
        );
        assert_eq!(c.production_overflow, reward.production - cost);
    } else {
        assert_eq!(c.active_order().unwrap().progress, reward.production);
    }
    assert_eq!(
        sim.state().board().feature(plot(1)),
        c6_rules::Feature::None
    );
    sim.execute(A, command(farmer, HarvestResource)).unwrap();
    assert_eq!(sim.state().cities().get(city).unwrap().population, 2);
    assert_eq!(sim.state().board().resource(plot(3)), None);
    for uid in [chopper, farmer] {
        let u = sim.state().units().get(uid).unwrap();
        assert_eq!(u.charges, sim.rules().unit(ids.builder).charges - 1);
        assert!(u.movement.is_zero());
    }
}

#[test]
fn district_reservation_requires_completion_before_pillage_and_repair() {
    use c6_state::ProductionItem::*;
    let ids = stock_rules().1;
    let (mut sim, (city, raider)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 14);
        w.player_mut(A).unwrap().techs.insert(ids.writing.index());
        w.set_war(A, B, true);
        (city, spawn(w, B, ids.warrior, 3))
    });
    let item = District {
        kind: ids.campus,
        plot: plot(3),
    };
    sim.execute(A, Command::SetProduction { city, item })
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
        Command::QueueProduction {
            city,
            item: Unit(ids.scout),
        },
    )
    .unwrap();
    sim.execute(
        A,
        Command::MoveProduction {
            city,
            from: 1,
            to: 0,
        },
    )
    .unwrap();
    sim.execute(A, Command::CancelProduction { city, index: 0 })
        .unwrap();
    assert!(
        sim.validate(A, &Command::CancelProduction { city, index: 1 })
            .is_err()
    );
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    state.world_mut(&mut log).set_active_player(B);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let before = sim.snapshot();
    assert!(
        !PlayerView::from_simulator(&sim, B)
            .unwrap()
            .can_pillage(raider)
    );
    assert!(sim.execute(B, Command::Pillage { unit: raider }).is_err());
    assert_eq!(sim.state(), &before);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    let cost = w.state().cities().get(city).unwrap().queue[0].cost;
    assert_eq!(
        economy::credit_production(sim.rules(), &mut w, sim.runtime(), city, cost),
        Some(item)
    );
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(B, Command::Pillage { unit: raider }).unwrap();
    assert!(sim.state().districts().get(district).unwrap().pillaged);
    assert_eq!(sim.state().players().get(B).unwrap().science_overflow, 2500);
    let mut state = sim.snapshot();
    state.world_mut(&mut log).set_active_player(A);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(
        A,
        Command::SetProduction {
            city,
            item: RepairDistrict(district),
        },
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    let repair_cost = w.state().cities().get(city).unwrap().queue[0].cost;
    assert_eq!(
        economy::credit_production(sim.rules(), &mut w, sim.runtime(), city, repair_cost),
        Some(RepairDistrict(district))
    );
    let d = w.state().districts().get(district).unwrap();
    assert!(d.completed && !d.pillaged);
    assert_eq!(w.state().cities().get(city).unwrap().districts.len(), 2);
}

#[test]
fn lazy_actions_respect_ownership_and_visibility() {
    let ids = stock_rules().1;
    let (sim, (home, away, warrior, raider)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let away = found(w, B, 14);
        let warrior = spawn(w, A, ids.warrior, 3);
        let raider = spawn(w, B, ids.warrior, 4);
        spawn(w, B, ids.warrior, 13);
        w.set_war(A, B, true);
        (home, away, warrior, raider)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.iter_known_players().collect::<Vec<_>>(),
        [(B, PlayerKind::Major, true)]
    );
    assert!(view.iter_visible_foreign_cities().next().is_none());
    assert_eq!(
        view.iter_obligations().collect::<Vec<_>>(),
        [
            Obligation::ChooseTech,
            Obligation::ChooseCivic,
            Obligation::ChooseProduction(home)
        ]
    );
    assert!(view.iter_available_techs().next().is_some());
    assert!(view.iter_available_civics().next().is_some());
    assert!(
        view.iter_producible_items(home)
            .any(|it| it == c6_state::ProductionItem::Unit(ids.scout))
    );
    assert!(view.iter_producible_items(away).next().is_none());
    assert!(view.iter_legal_step_moves(raider).next().is_none());
    assert!(view.iter_legal_attacks(raider).next().is_none());
    assert_eq!(
        view.iter_visible_foreign_units()
            .map(|u| u.id)
            .collect::<Vec<_>>(),
        [raider]
    );
    assert_eq!(
        view.iter_legal_attacks(warrior)
            .map(|a| a.target_plot)
            .collect::<Vec<_>>(),
        [plot(4)]
    );
    for to in view.iter_legal_step_moves(warrior) {
        sim.validate(A, &Command::MoveUnit { unit: warrior, to })
            .unwrap();
    }
}

#[test]
fn sparse_fog_reads_legacy_dense_json_and_rejects_bad_indices() {
    let sim = Simulator::new_stock(c6_sim::MatchConfig::default());
    let player = sim.state().players().get(A).unwrap();
    let mut wire = serde_json::to_value(player).unwrap();
    let dense = serde_json::to_value(&player.remembered).unwrap();
    assert!(
        serde_json::to_vec(&wire["remembered"]).unwrap().len() * 10
            < serde_json::to_vec(&dense).unwrap().len()
    );
    wire["remembered"]["entries"][0][0] = serde_json::json!(player.remembered.len());
    assert!(serde_json::from_value::<Player>(wire.clone()).is_err());
    wire["remembered"] = dense;
    assert_eq!(serde_json::from_value::<Player>(wire).unwrap(), *player);
}

#[test]
fn power_pools_fuel_regionally_after_upkeep_and_shortages_affect_strength() {
    use c6_sim::combat::evaluate_unit_strength;
    use c6_state::ProductionItem::District;
    let (rules, ids) = stock_rules();
    for (plant, fuel) in [
        (ids.coal_plant, ids.coal),
        (ids.oil_plant, ids.oil),
        (ids.nuclear_plant, ids.uranium),
    ] {
        let (sim, (home, near, far, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let near = found(w, A, 8);
            let far = found(w, A, 14);
            found(w, B, 20);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                rules,
                w,
                &rt,
                home,
                District {
                    kind: ids.industrial_zone,
                    plot: plot(3),
                },
            );
            for city in [home, near, far] {
                w.add_city_building(city, ids.factory);
            }
            w.add_city_building(home, plant);
            let mut p = w.player_mut(A).unwrap();
            p.strategic_stock[ids.oil.index()] = 1;
            p.strategic_stock[fuel.index()] += 1;
            drop(p);
            (home, near, far, spawn(w, A, ids.infantry, 2))
        });
        let mut state = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let strength = |s: &GameState| {
            evaluate_unit_strength(
                rules,
                s,
                sim.runtime(),
                unit,
                true,
                AttackMode::Melee,
                None,
                plot(2),
                plot(3),
            )
        };
        let base = strength(w.state());
        let unpowered = economy::city_yields(rules, w.state(), home);
        economy::power::settle(rules, &mut w, A);
        assert_eq!(strength(w.state()), base);
        assert_eq!(
            w.state().players().get(A).unwrap().strategic_amount(fuel),
            0
        );
        assert_eq!(
            economy::city_yields(rules, w.state(), home).production,
            unpowered.production + 300
        );
        assert_eq!(w.state().cities().get(near).unwrap().power_supplied, 2);
        assert_eq!(w.state().cities().get(far).unwrap().power_supplied, 0);
        economy::power::settle(rules, &mut w, A);
        assert_eq!(strength(w.state()), base - 5);
        assert_eq!(economy::city_yields(rules, w.state(), home), unpowered);
    }
}

#[test]
fn era_thresholds_pressure_and_heroic_dedications() {
    use c6_rules::{Age, Dedication, Era};
    use c6_sim::progression::ages;
    let (sim, city) = scenario(&[PlayerKind::Major; 3], |w| {
        let city = found(w, A, 2);
        let rival = found(w, B, 7);
        w.set_met(A, B);
        w.edit_city(rival, |c| c.population = 2);
        found(w, C, 20);
        city
    });
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let pressure = |s: &GameState| {
        c6_sim::diplomacy::loyalty::loyalty_per_turn(sim.rules(), s, sim.runtime(), city)
    };
    assert_eq!(pressure(w.state()), 0);
    let (normal, golden) = ages::thresholds(w.state().players().get(A).unwrap());
    w.edit_age(B, |p| p.era_score = golden);
    w.edit_age(C, |p| p.era_score = normal);
    assert_eq!(
        ages::advance(&mut w, Era::Classical),
        [(A, Age::Dark), (B, Age::Golden), (C, Age::Normal)]
    );
    assert_eq!(pressure(w.state()), -7);
    assert!(ages::advance(&mut w, Era::Classical).is_empty());
    let threshold = ages::thresholds(w.state().players().get(A).unwrap()).1;
    w.edit_age(A, |p| p.era_score = threshold);
    ages::advance(&mut w, Era::Medieval);
    let mut sim = Simulator::from_snapshot(state);
    assert_eq!(sim.state().players().get(A).unwrap().ages.age, Age::Heroic);
    for dedication in [
        Dedication::FreeInquiry,
        Dedication::Monumentality,
        Dedication::PenBrushAndVoice,
    ] {
        let cmd = Command::ChooseDedication { dedication };
        sim.execute(A, cmd.clone()).unwrap();
        assert!(sim.validate(A, &cmd).is_err());
    }
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .available_dedications()
            .count(),
        0
    );
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    let tech = sim.stock_ids().mining;
    assert!(c6_sim::progression::boost_tech(
        sim.rules(),
        &mut w,
        A,
        tech
    ));
    assert_eq!(
        w.state().players().get(A).unwrap().tech_progress[tech.index()],
        1000
    );
}

#[test]
fn stock_buildings_enforce_alternative_prerequisites_and_wonders_check_terrain() {
    use c6_state::ProductionItem::{Building, District, Wonder};
    let (rules, ids) = stock_rules();
    assert_eq!(
        (
            rules.districts.len(),
            rules.buildings.len(),
            rules.wonders.len()
        ),
        (30, 72, 44)
    );
    let building = |key| rules.buildings.iter().find(|b| b.key == key).unwrap().kind;
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 14);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            rules,
            w,
            &rt,
            city,
            District {
                kind: ids.encampment,
                plot: plot(3),
            },
        );
        w.add_city_building(city, building("stable"));
        w.set_terrain(plot(1), Terrain::Desert, false);
        let mut p = w.player_mut(A).unwrap();
        for t in &rules.techs {
            p.techs.insert(t.kind.index());
        }
        city
    });
    let can = |item| {
        sim.validate(A, &Command::SetProduction { city, item })
            .is_ok()
    };
    assert!(!can(Building(ids.barracks)));
    assert!(can(Building(building("armory"))));
    assert!(!can(Building(building("ordu"))));
    let pyramids = Wonder {
        kind: ids.pyramids,
        plot: plot(1),
    };
    assert!(can(pyramids));
    assert!(!can(Wonder {
        kind: ids.pyramids,
        plot: plot(2)
    }));
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_producible_items(city)
            .any(|item| item == pyramids)
    );
}

#[test]
fn production_candidates_match_validation_including_unlocked_uniques() {
    use c6_state::ProductionItem::Unit;
    let (r, _) = stock_rules();
    let unique = r
        .units
        .iter()
        .find(|u| u.key == "sumerian_war_cart")
        .unwrap()
        .kind;
    for unlocked in [false, true] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            if unlocked {
                w.player_mut(A).unwrap().unique_units.insert(unique.index());
            }
            found(w, A, 2)
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let candidates = view.producible_items(city);
        assert_eq!(candidates.contains(&Unit(unique)), unlocked);
        for def in &r.units {
            let item = Unit(def.kind);
            let legal = economy::can_produce(r, sim.state(), city, item).is_ok();
            assert_eq!(
                candidates.iter().filter(|&&i| i == item).count(),
                usize::from(legal),
                "{}",
                def.key
            );
        }
    }
}

#[test]
fn overlapping_sight_survives_a_move_then_fades_identically_after_resume() {
    let (_, ids) = stock_rules();
    let (mut sim, (first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 21);
        (spawn(w, A, ids.warrior, 9), spawn(w, A, ids.warrior, 10))
    });
    let shared = plot(11);
    let command = |unit, x| Command::MoveUnit { unit, to: plot(x) };
    sim.execute(A, command(first, 8)).unwrap();
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .visible
            .contains(shared.index())
    );
    sim.execute(A, command(second, 9)).unwrap();
    let mut resumed = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    for game in [&mut sim, &mut resumed] {
        game.execute(A, command(first, 7)).unwrap();
        game.execute(A, command(second, 8)).unwrap();
        let player = game.state().players().get(A).unwrap();
        assert!(!player.visible.contains(shared.index()));
        assert!(player.discovered.contains(shared.index()));
    }
    assert_eq!(sim.state(), resumed.state());
}

#[test]
fn policy_filters_and_influence_follow_government_age_and_civic_unlocks() {
    use c6_rules::{Age, Era};
    use c6_sim::{diplomacy, progression};
    let (r, ids) = stock_rules();
    assert_eq!((r.governments.len(), r.policies.len()), (13, 145));
    let card = |key: &str| r.policies.iter().find(|p| p.key == key).unwrap().kind;
    let civic = |key: &str| r.civics.iter().find(|c| c.key == key).unwrap().kind;
    let gov = |key: &str| r.governments.iter().find(|g| g.key == key).unwrap().kind;
    let leader = card("charismatic_leader");
    let monasticism = card("monasticism");
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        w.set_world_era(Era::Classical);
        let mut p = w.player_mut(A).unwrap();
        p.ages.age = Age::Dark;
        p.government = gov("monarchy");
        p.influence_points = 14_500;
        p.civics.insert(ids.c_political_philosophy.index());
        p.civics.insert(civic("suffrage").index());
        p.active_policies = vec![leader, monasticism];
        p.current_civic = Some(civic("ideology"));
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let options = view.available_policies();
    assert!(options.contains(&leader) && options.contains(&monasticism));
    assert!(!options.contains(&ids.oligarchic_legacy));
    assert!(!options.contains(&card("new_deal")));
    for def in &r.policies {
        let cmd = Command::SetPolicies {
            policies: vec![def.kind],
        };
        assert_eq!(
            sim.validate(A, &cmd).is_ok(),
            options.contains(&def.kind),
            "{}",
            def.key
        );
    }
    let mut state = sim.snapshot();
    let mut deltas = DeltaLog::new();
    let mut w = state.world_mut(&mut deltas);
    diplomacy::settle_influence_with_rules(r, &mut w, A);
    let p = w.state().players().get(A).unwrap();
    assert_eq!(
        (p.envoys_available, p.influence_points, p.diplomatic_favor),
        (2, 200, 2)
    );
    progression::credit_culture(r, &mut w, A, 1_000_000);
    let p = w.state().players().get(A).unwrap();
    assert_eq!(p.active_policies, [monasticism]);
    assert!(!progression::policy_available(
        p,
        Era::Renaissance,
        r.policy(monasticism)
    ));
    assert!(!progression::policy_available(
        p,
        Era::Classical,
        r.policy(leader)
    ));
}

#[test]
fn government_plaza_legacy_needs_the_building_and_a_change_of_government() {
    use c6_state::ProductionItem;
    let (r, ids) = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 20);
        let mut p = w.player_mut(A).unwrap();
        p.civics.insert(ids.c_political_philosophy.index());
        p.government = ids.oligarchy;
        drop(p);
        let plaza = r
            .buildings
            .iter()
            .find(|b| b.key == "gov_tall")
            .unwrap()
            .kind;
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, home, ProductionItem::Building(plaza));
    });
    let policy = Command::SetPolicies {
        policies: vec![ids.oligarchic_legacy],
    };
    assert!(sim.validate(A, &policy).is_err());
    sim.execute(
        A,
        Command::SetGovernment {
            government: ids.classical_republic,
        },
    )
    .unwrap();
    sim.execute(A, policy).unwrap();
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .has_policy(ids.oligarchic_legacy)
    );
}

#[path = "phase4/combat.rs"]
mod combat;
#[path = "phase4/faith.rs"]
mod faith;
#[path = "phase4/layers.rs"]
mod layers;

#[path = "phase4/strikes.rs"]
mod strikes;

#[path = "phase4/deals.rs"]
mod deals;

#[path = "phase4/congress.rs"]
mod congress;

#[path = "phase4/treasury.rs"]
mod treasury;

#[path = "phase4/espionage.rs"]
mod espionage;

#[path = "phase4/air.rs"]
mod air;

#[path = "phase4/weapons.rs"]
mod weapons;

#[path = "phase4/movement.rs"]
mod movement;

#[path = "phase4/culture.rs"]
mod culture;

#[path = "phase4/map.rs"]
mod map;

#[path = "phase4/minors.rs"]
mod minors;

#[path = "phase4/leaders.rs"]
mod leaders;

#[path = "phase4/wonders.rs"]
mod wonders;

#[path = "phase4/navigation.rs"]
mod navigation;

#[path = "phase4/space.rs"]
mod space;

#[path = "phase4/sight.rs"]
mod sight;

#[path = "phase4/pillage.rs"]
mod pillage;
#[path = "phase4/policies.rs"]
mod policies;

#[path = "phase4/camps.rs"]
mod camps;
#[path = "phase4/raids.rs"]
mod raids;

#[test]
fn production_enumeration_matches_exhaustive_site_validation_in_territory_order() {
    use c6_state::ProductionItem::{District, Wonder};
    let (rules, ids) = stock_rules();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        w.edit_city(city, |c| c.population = 12);
        w.set_terrain(plot(2), Terrain::Coast, false);
        let mut p = w.player_mut(A).unwrap();
        for t in &rules.techs {
            p.techs.insert(t.kind.index());
        }
        for c in &rules.civics {
            p.civics.insert(c.kind.index());
        }
        city
    });
    for reserved in [false, true] {
        if reserved {
            let item = District {
                kind: ids.campus,
                plot: plot(4),
            };
            sim.execute(A, Command::SetProduction { city, item })
                .unwrap();
        }
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let c = sim.state().cities().get(city).unwrap();
        let valid = |item: &c6_state::ProductionItem| {
            economy::can_produce(rules, sim.state(), city, *item).is_ok()
        };
        let mut expected = Vec::new();
        for d in &rules.districts {
            expected.extend(
                c.territory
                    .iter()
                    .map(|&plot| District { kind: d.kind, plot })
                    .find(valid),
            );
        }
        assert_eq!(v.iter_district_sites(city).collect::<Vec<_>>(), expected);
        assert!(
            expected
                .iter()
                .any(|item| matches!(item,District{kind,..} if *kind==ids.campus))
        );
        for w in &rules.wonders {
            expected.extend(
                c.territory
                    .iter()
                    .map(|&plot| Wonder { kind: w.kind, plot })
                    .find(valid),
            );
        }
        let actual = v
            .iter_producible_items(city)
            .filter(|i| matches!(i, District { .. } | Wonder { .. }))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
        let other = PlayerView::from_simulator(&sim, B).unwrap();
        assert!(other.iter_district_sites(city).next().is_none());
        assert!(other.iter_city_construction(city).next().is_none());
    }
}

#[path = "phase4/trade.rs"]
mod trade;

#[path = "phase4/transfers.rs"]
mod transfers;

#[path = "phase4/dominance.rs"]
mod dominance;

#[path = "phase4/loyalty.rs"]
mod loyalty;

#[path = "phase4/district_cost.rs"]
mod district_cost;

#[path = "phase4/city_transfer.rs"]
mod city_transfer;
