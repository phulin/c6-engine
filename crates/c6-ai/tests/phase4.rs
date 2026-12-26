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
        let p = w.player_mut(A).unwrap();
        p.techs.insert(ids.mining.index());
        p.techs.insert(ids.pottery.index());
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
fn unfinished_district_reserves_one_plot_and_repairs_before_resuming() {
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
    sim.execute(B, Command::Pillage { unit: raider }).unwrap();
    assert!(sim.state().districts().get(district).unwrap().pillaged);
    assert!(sim.state().players().get(B).unwrap().science_overflow > 0);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    let c = w.state().cities().get(city).unwrap();
    let cost = c.queue[1].cost;
    assert_eq!(c.queue[0].cost, cost / 4);
    assert_eq!(
        economy::credit_production(sim.rules(), &mut w, sim.runtime(), city, cost / 4),
        Some(RepairDistrict(district))
    );
    assert_eq!(
        economy::credit_production(sim.rules(), &mut w, sim.runtime(), city, cost),
        Some(item)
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
    assert_eq!(view.iter_known_players().collect::<Vec<_>>(), [(B, PlayerKind::Major, true)]);
    assert!(view.iter_visible_foreign_cities().next().is_none());
    assert_eq!(
        view.iter_obligations().collect::<Vec<_>>(),
        [Obligation::ChooseTech, Obligation::ChooseCivic, Obligation::ChooseProduction(home)]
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
            let p = w.player_mut(A).unwrap();
            p.strategic_stock[ids.oil.index()] = 1;
            p.strategic_stock[fuel.index()] += 1;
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
    w.edit_age(A, |p| p.era_score = ages::thresholds(p).1);
    ages::advance(&mut w, Era::Medieval);
    let mut sim = Simulator::from_snapshot(state);
    assert_eq!(sim.state().players().get(A).unwrap().age, Age::Heroic);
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
        let p = w.player_mut(A).unwrap();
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
    let unique = r.units.iter().find(|u| u.key == "sumerian_war_cart").unwrap().kind;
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
            assert_eq!(candidates.iter().filter(|&&i| i == item).count(), usize::from(legal), "{}", def.key);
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
    assert!(sim.state().players().get(A).unwrap().visible.contains(shared.index()));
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
        let p = w.player_mut(A).unwrap();
        p.age = Age::Dark;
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
        let cmd = Command::SetPolicies { policies: vec![def.kind] };
        assert_eq!(sim.validate(A, &cmd).is_ok(), options.contains(&def.kind), "{}", def.key);
    }
    let mut state = sim.snapshot();
    let mut deltas = DeltaLog::new();
    let mut w = state.world_mut(&mut deltas);
    diplomacy::settle_influence_with_rules(r, &mut w, A);
    let p = w.state().players().get(A).unwrap();
    assert_eq!((p.envoys_available, p.influence_points, p.diplomatic_favor), (2, 200, 2));
    progression::credit_culture(r, &mut w, A, 1_000_000);
    let p = w.state().players().get(A).unwrap();
    assert_eq!(p.active_policies, [monasticism]);
    assert!(!progression::policy_available(p, Era::Renaissance, r.policy(monasticism)));
    assert!(!progression::policy_available(p, Era::Classical, r.policy(leader)));
}

#[test]
fn government_plaza_legacy_needs_the_building_and_a_change_of_government() {
    use c6_state::ProductionItem;
    let (r, ids) = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 20);
        let p = w.player_mut(A).unwrap();
        p.civics.insert(ids.c_political_philosophy.index());
        p.government = ids.oligarchy;
        let plaza = r.buildings.iter().find(|b| b.key == "gov_tall").unwrap().kind;
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, home, ProductionItem::Building(plaza));
    });
    let policy = Command::SetPolicies { policies: vec![ids.oligarchic_legacy] };
    assert!(sim.validate(A, &policy).is_err());
    sim.execute(A, Command::SetGovernment { government: ids.classical_republic }).unwrap();
    sim.execute(A, policy).unwrap();
    assert!(sim.state().players().get(A).unwrap().has_policy(ids.oligarchic_legacy));
}

#[test]
fn promotions_check_any_parent_class_high_indices_and_snapshot_compatibility() {
    let (r, ids) = stock_rules();
    let promo = |key: &str| r.promotions.iter().find(|p| p.key == key).unwrap().kind;
    let band = r.units.iter().find(|u| u.key == "rock_band").unwrap().kind;
    let (mut sim, (warrior, rock)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 19);
        let warrior = spawn(w, A, ids.warrior, 5);
        let rock = spawn(w, A, band, 6);
        w.edit_unit(warrior, |u| {
            u.promotions.insert(ids.battlecry.index());
            u.level = 1;
            u.xp = 45;
        });
        w.edit_unit(rock, |u| u.xp = 15);
        (warrior, rock)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let options = view.legal_promotions(warrior);
    assert!(options.contains(&promo("commando")));
    assert!(!options.contains(&promo("amphibious")));
    for def in &r.promotions {
        let cmd = Command::PromoteUnit { unit: warrior, promotion: def.kind };
        assert_eq!(sim.validate(A, &cmd).is_ok(), options.contains(&def.kind));
    }
    let high = promo("surf_rock");
    assert!(high.index() >= 128);
    sim.execute(A, Command::PromoteUnit { unit: rock, promotion: high }).unwrap();
    sim.execute(A, Command::PromoteUnit { unit: warrior, promotion: promo("commando") }).unwrap();
    assert_eq!(c6_sim::movement::max_movement(r, sim.state(), warrior), MovementPoints::from_whole(3));
    let loaded: GameState = serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    assert!(loaded.units().get(rock).unwrap().has_promotion(high));
    let legacy: c6_core::BitMask192 = serde_json::from_str("9223372036854775809").unwrap();
    assert!(legacy.contains(0) && legacy.contains(63) && !legacy.contains(64));
}

#[test]
fn formations_require_civics_and_preserve_promotions_and_strength() {
    use c6_rules::MilitaryFormation;
    let (r, ids) = stock_rules();
    for (initial, next, bonus) in [
        (MilitaryFormation::Single, MilitaryFormation::Corps, 10),
        (MilitaryFormation::Corps, MilitaryFormation::Army, 17),
    ] {
        let (mut sim, (a,b)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w,A,2);
            found(w,B,20);
            let a = spawn(w,A,ids.warrior,6);
            let b = spawn(w,A,ids.warrior,7);
            w.edit_unit(a,|u| { u.formation = initial; u.promotions.insert(ids.battlecry.index()); });
            w.edit_unit(b,|u| { u.promotions.insert(ids.tortoise.index()); });
            (a,b)
        });
        let cmd = Command::MergeUnits {primary:a,reinforcement:b};
        let mut state = sim.snapshot();
        assert!(sim.execute(A, cmd.clone()).is_err());
        assert_eq!(sim.state(), &state);
        let unlock = r.civics.iter().find(|c| c.unlocks_formation == Some(next)).unwrap().kind;
        state.world_mut(&mut DeltaLog::new()).player_mut(A).unwrap().civics.insert(unlock.index());
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        assert!(PlayerView::from_simulator(&sim,A).unwrap().can_merge_units(a,b));
        sim.execute(A,cmd).unwrap();
        let unit = sim.state().units().get(a).unwrap();
        assert_eq!(unit.formation,next);
        assert!(unit.has_promotion(ids.battlecry) && unit.has_promotion(ids.tortoise));
        assert!(sim.state().units().get(b).is_none());
        let strength = c6_sim::combat::evaluate_unit_strength(r,sim.state(),sim.runtime(),a,
            true,AttackMode::Melee,None,plot(6),plot(7));
        assert_eq!(strength,20+bonus);
    }
}

#[test]
fn siege_support_is_class_and_wall_tier_specific_in_forecast_and_execution() {
    let (_,ids) = stock_rules();
    for (troops, support, walls, bypass, full) in [
        (ids.warrior,ids.battering_ram,100,false,true),
        (ids.warrior,ids.battering_ram,200,false,false),
        (ids.spearman,ids.siege_tower,200,true,false),
        (ids.warrior,ids.siege_tower,300,false,false),
        (ids.horseman,ids.siege_tower,100,false,false),
    ] {
        let (mut sim,(city,unit)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w,A,2);
            let city = found(w,B,8);
            w.edit_city(city, |c| { c.outer_hp = walls; c.outer_max_hp = walls; });
            w.set_war(A,B,true);
            spawn(w,A,support,7);
            (city, spawn(w,A,troops,7))
        });
        let before = sim.state().cities().get(city).unwrap().hp;
        let preview = PlayerView::from_simulator(&sim,A).unwrap().iter_legal_attacks(unit)
            .find(|a|a.target_plot == plot(8)).unwrap().forecast;
        assert_eq!(preview.wall_damage == 0,bypass);
        assert_eq!(preview.defender_damage > 1,bypass);
        let expected = |roll| {
            let raw = c6_sim::combat::compute_damage(preview.attacker_strength,
                preview.defender_strength, roll, before as i32);
            if bypass { 0 } else if full { raw } else { (raw * 15 / 100).max(1) }
        };
        assert_eq!(preview.wall_damage, expected(c6_sim::combat::COMBAT_FORECAST_ROLL));
        attack(&mut sim,unit,8);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.outer_hp == walls,bypass);
        assert_eq!(before-c.hp > 1,bypass);
        let actual = (walls - c.outer_hp) as i32;
        assert!((0..c6_sim::combat::COMBAT_MAX_EXTRA_DAMAGE as i32)
            .any(|roll| expected(roll).min(walls as i32) == actual));
    }
}

#[path = "phase4/faith.rs"]
mod faith;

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
