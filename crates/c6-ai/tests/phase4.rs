use c6_core::{
    BuildingKind, CivicKind, DistrictKind, GovernmentKind, PolicyKind, ResourceKind, TechKind,
    WonderKind,
};
use c6_core::{CityId, MovementPoints, PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{AttackMode, Terrain, stock_rules};
use c6_sim::WorldMut;
use c6_sim::state::{Board, GameState, Player, PlayerKind, Unit, UnitOrders};
use c6_sim::{
    CaptureDisposition as Choice, Command, CommandError, Obligation, SimRuntime, Simulator,
    economy, lifecycle,
};
use c6_sim::{CityOrder, CombatOrder, MovementOrder, ProgressionOrder, UnitOrder};
use c6_view::PlayerView;

const A: PlayerId = PlayerId::new(0);
const B: PlayerId = PlayerId::new(1);
const C: PlayerId = PlayerId::new(2);

fn plot(x: u32) -> PlotId {
    PlotId::new(3 * 24 + x)
}

fn spawn(w: &mut WorldMut<'_>, owner: PlayerId, kind: UnitKind, x: u32) -> UnitId {
    spawn_at(w, owner, kind, plot(x))
}

fn spawn_at(w: &mut WorldMut<'_>, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let def = stock_rules().unit(kind);
    let mp = MovementPoints::from_whole(def.base_movement as u32);
    w.spawn_unit(Unit {
        id: UnitId::NONE,
        tribe: None,
        owner,
        kind,
        plot,
        hp: 100,
        movement: mp,
        movement_start: mp,
        has_moved: false,
        moved_into_zoc: false,
        attacks_remaining: 1,
        charges: def.charges,
        xp: 0,
        level: 0,
        promotions: Default::default(),
        last_trade_partner: c6_core::PlayerId::NONE,
        promotion_choices: None,
        formation: Default::default(),
        escort: None,
        fortified_turns: 0,
        embarked: false,
        fuel_penalty: 0,
        orders: UnitOrders::IDLE,
        avoid_capture: false,
        acted_this_turn: false,
        eligible_to_heal: true,
        religion: None,
    })
}

fn found(w: &mut WorldMut<'_>, owner: PlayerId, x: u32) -> CityId {
    let settler = spawn(w, owner, UnitKind::Settler, x);
    lifecycle::apply_found_city(w, owner, settler, plot(x), format!("City {x}"))
}

fn scenario<T>(
    players: &[PlayerKind],
    setup: impl FnOnce(&mut WorldMut<'_>) -> T,
) -> (Simulator, T) {
    scenario_at_speed(players, c6_rules::GameSpeed::Standard, setup)
}

fn scenario_at_speed<T>(
    players: &[PlayerKind],
    speed: c6_rules::GameSpeed,
    setup: impl FnOnce(&mut WorldMut<'_>) -> T,
) -> (Simulator, T) {
    scenario_with_content(players, speed, c6_rules::Content::INSTALLED, setup)
}

fn scenario_with_content<T>(
    players: &[PlayerKind],
    speed: c6_rules::GameSpeed,
    content: c6_rules::Content,
    setup: impl FnOnce(&mut WorldMut<'_>) -> T,
) -> (Simulator, T) {
    let mut state = GameState::new(
        Board::new(24, 8, false, Terrain::Grassland),
        c6_sim::GameSettings {
            turn_limit: 200,
            content,
            speed,
            ..Default::default()
        },
    );
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut log);
    for &kind in players {
        w.add_player(format!("{kind:?}"), kind, GovernmentKind::Chiefdom);
    }
    let out = setup(&mut w);
    c6_sim::visibility::refresh_all(&mut w);
    (Simulator::from_scenario(state), out)
}

/// In recovery fixtures A has deactivated. Complete the other fresh
/// seats before checking radiation, healing or garrison health.
fn finish_recovery_round(sim: &mut Simulator) {
    let turn = sim.state().turn();
    while sim.state().turn() == turn {
        let actor = sim.state().active_player();
        for obligation in sim.obligations(actor) {
            let command = match obligation {
                Obligation::ChooseTech => Command::Progression(ProgressionOrder::ChooseTech {
                    tech: TechKind::Mining,
                }),
                Obligation::ChooseCivic => Command::Progression(ProgressionOrder::ChooseCivic {
                    civic: CivicKind::CodeOfLaws,
                }),
                Obligation::ChooseProduction(city) => Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item: c6_sim::state::ProductionItem::Unit(UnitKind::Warrior),
                }),
                other => panic!("unexpected obligation {other:?}"),
            };
            sim.execute(actor, command).unwrap();
        }
        sim.execute(actor, Command::EndTurn).unwrap();
    }
}

fn attack(sim: &mut Simulator, unit: UnitId, x: u32) {
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: unit,
            plot: plot(x),
            mode: AttackMode::Melee,
        }),
    )
    .unwrap();
}

#[test]
fn capture_blocks_victory_and_other_orders_until_resolved_even_after_resume() {
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        w.set_city_hp(city, 1);
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    let saved = sim.snapshot();
    assert_eq!(saved.victory(), None);
    assert_eq!(saved.cities().get(city).unwrap().loyalty, 50);
    let mut sim = Simulator::from_snapshot(
        serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap(),
    );
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.iter_obligations().collect::<Vec<_>>(),
        sim.obligations(A)
    );
    assert_eq!(
        sim.execute(A, Command::EndTurn),
        Err(CommandError::PendingObligation(Obligation::ResolveCapture(
            city
        )))
    );
    // Even a protected capital accepts explicit Destroy directives.
    for disposition in [Choice::Raze, Choice::Liberate, Choice::LiberatePrevious] {
        let mut branch = Simulator::from_snapshot(saved.clone());
        branch
            .execute(
                A,
                Command::City(CityOrder::ResolveCapture { city, disposition }),
            )
            .unwrap();
        assert_eq!(
            branch.state().cities().get(city).map(|c| c.owner),
            (disposition != Choice::Raze).then_some(B)
        );
        assert!(branch.state().pending_capture().is_none());
    }
    assert_eq!(sim.state(), &saved);
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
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
        w.set_alive(C, false);
        w.set_city_hp(city, 1);
        w.set_city_is_original_capital(city, false);
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    let mut branch = Simulator::from_snapshot(sim.snapshot());
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Liberate,
        }),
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
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: Choice::Raze,
            }),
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
            PlayerKind::FreeCities,
        ],
        |w| {
            found(w, A, 21);
            let cities = [found(w, B, 6), found(w, B, 14)];
            let big = found(w, C, 10);
            w.set_met(B, C);
            found(w, PlayerId::new(3), 2);
            w.set_city_population(big, 30);
            for city in cities {
                w.set_city_loyalty(city, 1);
            }
            cities
        },
    );
    sim.execute(A, Command::EndTurn).unwrap();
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
    let base = economy::city_yields(sim.state(), city);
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
        let mut log = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut log);
        w.set_city_loyalty(city, level);
        let mut expected = base.scale_percent(pct);
        expected.food = base.food;
        // The Palace and one citizen produce 256 + 76 culture ticks.
        // At 75% that leaves 249 ticks, displayed as 0.97 culture.
        let culture_ticks = 332 * (100 + pct) / 100;
        expected.culture = culture_ticks * 100 / 256;
        assert_eq!(economy::city_yields(w.state(), city), expected);
        economy::settle_city_activation(&mut w, city);
        assert_eq!(w.state().cities().get(city).unwrap().food_stored, growth);
    }
}

#[test]
fn swap_is_atomic_and_charges_each_directed_cost() {
    let (mut sim, (first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 14);
        w.set_feature(plot(4), c6_rules::Feature::Woods);
        (
            spawn(w, A, UnitKind::Warrior, 3),
            spawn(w, A, UnitKind::Warrior, 4),
        )
    });
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_swap_units(first, second)
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::SwapUnits {
            unit: first,
            to: plot(4),
        }),
    )
    .unwrap();
    let units = sim.state().units();
    assert_eq!(units.get(first).unwrap().movement, MovementPoints::ZERO);
    assert_eq!(units.get(second).unwrap().movement, MovementPoints::ONE);
    assert_eq!(sim.state().units_at(plot(4)).next(), Some(first));
    let mut saved = sim.snapshot();
    assert!(
        !sim.submit_operation(
            A,
            Command::Movement(MovementOrder::SwapUnits {
                unit: second,
                to: plot(4)
            })
        )
        .unwrap()
    );
    // The second unit has spent one point. Its blocked swap remains
    // pending, without reversing the first swap or paying again.
    saved.world_mut(&mut SimRuntime::setup()).set_unit_orders(
        second,
        UnitOrders::pending(c6_sim::state::UnitOperation::Swap { to: plot(4) }),
    );
    assert_eq!(&saved, sim.state());
}

#[test]
fn harvest_spends_one_charge_and_chop_completes_production_immediately() {
    use c6_sim::BuilderAction::*;
    use c6_sim::state::ProductionItem;
    let (mut sim, (city, chopper, farmer)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 14);
        w.grant_tech(A, TechKind::Mining);
        w.grant_tech(A, TechKind::Pottery);
        w.set_feature(plot(1), c6_rules::Feature::Woods);
        w.set_resource(plot(3), ResourceKind::Wheat);
        (
            city,
            spawn(w, A, UnitKind::Builder, 1),
            spawn(w, A, UnitKind::Builder, 3),
        )
    });
    let item = ProductionItem::Unit(UnitKind::Scout);
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            city,
            item,
        }),
    )
    .unwrap();
    let command = |builder, action| Command::Unit(UnitOrder::BuilderAction { builder, action });
    let saved = sim.snapshot();
    assert!(
        !sim.submit_operation(A, command(chopper, HarvestResource))
            .unwrap()
    );
    assert_eq!(&saved, sim.state());
    let reward = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .builder_action_yields(chopper, RemoveFeature)
        .unwrap();
    sim.execute(A, command(chopper, RemoveFeature)).unwrap();
    let cost = sim.rules().unit(UnitKind::Scout).cost * 100;
    let c = sim.state().cities().get(city).unwrap();
    if reward.production >= cost {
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
        assert_eq!(u.charges, sim.rules().unit(UnitKind::Builder).charges - 1);
        assert!(u.movement.is_zero());
    }
}

#[test]
fn lazy_actions_respect_ownership_and_visibility() {
    let (sim, (home, away, warrior, raider)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let away = found(w, B, 14);
        let warrior = spawn(w, A, UnitKind::Warrior, 3);
        let raider = spawn(w, B, UnitKind::Warrior, 4);
        spawn(w, B, UnitKind::Warrior, 13);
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
            .any(|it| it == c6_sim::state::ProductionItem::Unit(UnitKind::Scout))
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
        sim.validate(
            A,
            &Command::Movement(MovementOrder::MoveUnit { unit: warrior, to }),
        )
        .unwrap();
    }
}

#[test]
fn sparse_fog_reads_legacy_dense_json_and_rejects_bad_indices() {
    let sim = Simulator::new_stock(c6_sim::MatchConfig::default()).unwrap();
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
    use c6_sim::state::ProductionItem::District;
    for (plant, fuel) in [
        (BuildingKind::CoalPowerPlant, ResourceKind::Coal),
        (BuildingKind::OilPowerPlant, ResourceKind::Oil),
        (BuildingKind::NuclearPowerPlant, ResourceKind::Uranium),
    ] {
        let (sim, (home, near, far, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let near = found(w, A, 8);
            let far = found(w, A, 14);
            found(w, B, 20);
            economy::complete_item(
                w,
                home,
                District {
                    kind: DistrictKind::IndustrialZone,
                    plot: plot(3),
                },
            );
            for city in [home, near, far] {
                w.add_city_building(city, BuildingKind::Factory);
            }
            w.add_city_building(home, plant);
            w.set_strategic_stock(A, ResourceKind::Oil, 1);
            w.change_resource_stock(A, fuel, 1);
            (home, near, far, spawn(w, A, UnitKind::Infantry, 2))
        });
        let mut state = sim.snapshot();
        let mut log = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut log);
        let strength = |s: &GameState| {
            evaluate_unit_strength(s, unit, true, AttackMode::Melee, None, plot(2), plot(3))
        };
        let base = strength(w.state());
        let unpowered = economy::city_yields(w.state(), home);
        economy::power::settle(&mut w, A);
        assert_eq!(strength(w.state()), base);
        assert_eq!(
            w.state().players().get(A).unwrap().strategic_amount(fuel),
            0
        );
        assert_eq!(
            economy::city_yields(w.state(), home).production,
            unpowered.production + 300
        );
        assert_eq!(w.state().cities().get(near).unwrap().power_supplied, 2);
        assert_eq!(w.state().cities().get(far).unwrap().power_supplied, 0);
        economy::power::settle(&mut w, A);
        assert_eq!(strength(w.state()), base - 20);
        assert_eq!(economy::city_yields(w.state(), home), unpowered);
    }
}

#[test]
fn fuel_penalties_use_whole_percent_then_q8_and_only_charge_serving_major_units() {
    let (sim, (army, minor)) = scenario(&[PlayerKind::Major, PlayerKind::CityState], |w| {
        let army = (1..=5)
            .map(|x| spawn(w, A, UnitKind::Infantry, x))
            .collect::<Vec<_>>();
        let minor = spawn(w, B, UnitKind::Infantry, 15);
        w.set_strategic_stock(A, ResourceKind::Oil, 4);
        w.set_strategic_stock(B, ResourceKind::Oil, 1);
        (army, minor)
    });
    let mut s = sim.snapshot();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    economy::power::settle(&mut w, B);
    assert_eq!(
        w.state()
            .players()
            .get(B)
            .unwrap()
            .strategic_amount(ResourceKind::Oil),
        1
    );
    assert_eq!(w.state().units().get(minor).unwrap().fuel_penalty, 0);
    economy::power::settle(&mut w, A);
    for &id in &army {
        assert_eq!(w.state().units().get(id).unwrap().fuel_penalty, 3);
    }
    let fresh = spawn(&mut w, A, UnitKind::Infantry, 6);
    assert_eq!(w.state().units().get(fresh).unwrap().fuel_penalty, 0);
    w.set_strategic_stock(A, ResourceKind::Oil, 6);
    economy::power::settle(&mut w, A);
    assert!(
        army.iter()
            .all(|&id| w.state().units().get(id).unwrap().fuel_penalty == 0)
    );
    assert!(
        !w.state()
            .players()
            .get(A)
            .unwrap()
            .shortages
            .contains(ResourceKind::Oil.index())
    );
}

#[path = "phase4/command_replay.rs"]
mod command_replay;
#[path = "phase4/diplomatic_speed.rs"]
mod diplomatic_speed;
#[path = "phase4/game_speed.rs"]
mod game_speed;
#[path = "phase4/world_eras.rs"]
mod world_eras;

#[test]
fn stock_buildings_enforce_alternative_prerequisites_and_wonders_check_terrain() {
    use c6_sim::state::ProductionItem::{Building, District, Wonder};
    let rules = stock_rules();
    assert_eq!(
        (
            rules.districts.len(),
            rules.buildings.len(),
            rules.wonders.len()
        ),
        (35, 82, 53)
    );
    let hippodrome = rules
        .districts
        .iter()
        .find(|d| d.key == "hippodrome")
        .unwrap();
    assert_eq!(
        hippodrome.replaces,
        Some(DistrictKind::EntertainmentComplex)
    );
    let building = |key| rules.buildings.iter().find(|b| b.key == key).unwrap().kind;
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 14);
        economy::complete_item(
            w,
            city,
            District {
                kind: DistrictKind::Encampment,
                plot: plot(3),
            },
        );
        w.add_city_building(city, building("stable"));
        w.set_terrain(plot(1), Terrain::Desert, false);
        for t in &rules.techs {
            w.grant_tech(A, t.kind);
        }
        city
    });
    let can = |item| {
        sim.validate(
            A,
            &Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item,
            }),
        )
        .is_ok()
    };
    assert!(!can(Building(BuildingKind::Barracks)));
    assert!(can(Building(building("armory"))));
    assert!(!can(Building(building("ordu"))));
    let pyramids = Wonder {
        kind: WonderKind::Pyramids,
        plot: plot(1),
    };
    assert!(can(pyramids));
    assert!(!can(Wonder {
        kind: WonderKind::Pyramids,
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
    use c6_sim::state::ProductionItem::Unit;
    let r = stock_rules();
    let unique = r
        .units
        .iter()
        .find(|u| u.key == "sumerian_war_cart")
        .unwrap()
        .kind;
    for unlocked in [false, true] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            if unlocked {
                w.grant_unique_unit_index(A, unique.index());
            }
            found(w, A, 2)
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let candidates = view.iter_producible_items(city).collect::<Vec<_>>();
        assert_eq!(candidates.contains(&Unit(unique)), unlocked);
        for def in &r.units {
            let item = Unit(def.kind);
            let legal = economy::can_produce(sim.state(), city, item).is_ok();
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
    let (mut sim, (first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 21);
        (
            spawn(w, A, UnitKind::Warrior, 9),
            spawn(w, A, UnitKind::Warrior, 10),
        )
    });
    let shared = plot(11);
    let command = |unit, x| Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) });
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
    let mut resumed = Simulator::from_snapshot(sim.snapshot());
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
    let r = stock_rules();
    assert_eq!((r.governments.len(), r.policies.len()), (13, 145));
    let card = |key: &str| r.policies.iter().find(|p| p.key == key).unwrap().kind;
    let civic = |key: &str| r.civics.iter().find(|c| c.key == key).unwrap().kind;
    let gov = |key: &str| r.governments.iter().find(|g| g.key == key).unwrap().kind;
    let leader = card("charismatic_leader");
    let monasticism = card("monasticism");
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        spawn(w, B, UnitKind::Settler, 20);
        w.set_world_era(Era::Classical);
        w.set_age(A, Age::Dark);
        w.set_government(A, gov("monarchy"));
        w.set_influence_points(A, 14_500);
        w.grant_civic(A, CivicKind::PoliticalPhilosophy);
        w.grant_civic(A, civic("suffrage"));
        w.set_active_policies(A, vec![leader, monasticism]);
        w.set_current_civic(A, Some(civic("ideology")));
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let options = view.available_policies();
    assert!(options.contains(&leader) && options.contains(&monasticism));
    assert!(!options.contains(&PolicyKind::OligarchicLegacy));
    assert!(!options.contains(&card("new_deal")));
    for def in &r.policies {
        let cmd = Command::Progression(ProgressionOrder::SetPolicies {
            policies: vec![def.kind],
        });
        assert_eq!(
            sim.validate(A, &cmd).is_ok(),
            options.contains(&def.kind),
            "{}",
            def.key
        );
    }
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    diplomacy::settle_influence(&mut w, A);
    let p = w.state().players().get(A).unwrap();
    assert_eq!(
        (p.envoys_available, p.influence_points, p.diplomatic_favor),
        // Monarchy applies its +50% after Charismatic Leader.
        (2, 550, 2)
    );
    assert_eq!(
        progression::credit_culture(&mut w, A, 1_000_000),
        Some(civic("ideology"))
    );
    // The civic marks the card obsolete. The next culture phase removes it.
    assert_eq!(
        w.state().players().get(A).unwrap().active_policies,
        [leader, monasticism]
    );
    w.set_active_player(B);
    let mut resumed = Simulator::from_snapshot(state);
    resumed.execute(B, Command::EndTurn).unwrap();
    let p = resumed.state().players().get(A).unwrap();
    assert_eq!(p.active_policies, [monasticism]);
    assert!(!progression::policy_available(
        p,
        Era::Renaissance,
        r.policy(monasticism)
    ));
    // ObsoletePolicies is a sweep, not a permanent ban on slotting.
    assert!(progression::policy_available(
        p,
        Era::Classical,
        r.policy(leader)
    ));
    resumed
        .execute(
            A,
            Command::Progression(ProgressionOrder::EditPolicySlots {
                clear: vec![],
                add: vec![c6_sim::state::PolicyPlacement {
                    position: c6_sim::state::PolicyPosition {
                        slot: c6_rules::PolicySlotKind::Diplomatic,
                        index: 0,
                    },
                    policy: leader,
                }],
            }),
        )
        .unwrap();
    assert!(
        resumed
            .state()
            .players()
            .get(A)
            .unwrap()
            .active_policies
            .contains(&leader)
    );
}

#[test]
fn government_plaza_legacy_needs_the_building_and_a_change_of_government() {
    use c6_sim::state::ProductionItem;
    let r = stock_rules();
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 20);
        w.set_policy_unlocked_this_turn(A, true);
        w.grant_civic(A, CivicKind::PoliticalPhilosophy);
        w.set_government(A, GovernmentKind::Oligarchy);
        let plaza = r
            .buildings
            .iter()
            .find(|b| b.key == "gov_tall")
            .unwrap()
            .kind;
        economy::complete_item(w, home, ProductionItem::Building(plaza));
    });
    let policy = Command::Progression(ProgressionOrder::SetPolicies {
        policies: vec![PolicyKind::OligarchicLegacy],
    });
    assert!(sim.validate(A, &policy).is_err());
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::SetGovernment {
            government: GovernmentKind::ClassicalRepublic,
        }),
    )
    .unwrap();
    sim.execute(A, policy).unwrap();
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .has_policy(PolicyKind::OligarchicLegacy)
    );
}

#[path = "phase4/air.rs"]
mod air;
#[path = "phase4/alliances.rs"]
mod alliances;
#[path = "phase4/australia.rs"]
mod australia;
#[path = "phase4/aztec.rs"]
mod aztec;
#[path = "phase4/borders.rs"]
mod borders;
#[path = "phase4/camps.rs"]
mod camps;
#[path = "phase4/casus.rs"]
mod casus;
#[path = "phase4/china.rs"]
mod china;
#[path = "phase4/city_bonuses.rs"]
mod city_bonuses;
#[path = "phase4/coastal_raids.rs"]
mod coastal_raids;
#[path = "phase4/combat.rs"]
mod combat;
#[path = "phase4/congress.rs"]
mod congress;
#[path = "phase4/conquest.rs"]
mod conquest;
#[path = "phase4/culture.rs"]
mod culture;
#[path = "phase4/deals.rs"]
mod deals;
#[path = "phase4/duel_diplomacy.rs"]
mod duel_diplomacy;
#[path = "phase4/duel_war.rs"]
mod duel_war;
#[path = "phase4/envoys.rs"]
mod envoys;
#[path = "phase4/espionage.rs"]
mod espionage;
#[path = "phase4/faith.rs"]
mod faith;
#[path = "phase4/indonesia.rs"]
mod indonesia;
#[path = "phase4/khmer.rs"]
mod khmer;
#[path = "phase4/layers.rs"]
mod layers;
#[path = "phase4/leaders.rs"]
mod leaders;
#[path = "phase4/luxuries.rs"]
mod luxuries;
#[path = "phase4/macedon.rs"]
mod macedon;
#[path = "phase4/map.rs"]
mod map;
#[path = "phase4/minors.rs"]
mod minors;
#[path = "phase4/missions.rs"]
mod missions;
#[path = "phase4/movement.rs"]
mod movement;
#[path = "phase4/navigation.rs"]
mod navigation;
#[path = "phase4/pacts.rs"]
mod pacts;
#[path = "phase4/persia.rs"]
mod persia;
#[path = "phase4/pillage.rs"]
mod pillage;
#[path = "phase4/poland.rs"]
mod poland;
#[path = "phase4/policies.rs"]
mod policies;
#[path = "phase4/promises.rs"]
mod promises;
#[path = "phase4/raids.rs"]
mod raids;
#[path = "phase4/sight.rs"]
mod sight;
#[path = "phase4/space.rs"]
mod space;
#[path = "phase4/strikes.rs"]
mod strikes;
#[path = "phase4/treasury.rs"]
mod treasury;
#[path = "phase4/weapons.rs"]
mod weapons;
#[path = "phase4/wonders.rs"]
mod wonders;
#[path = "phase4/workers.rs"]
mod workers;

#[test]
fn production_enumeration_matches_exhaustive_district_territory_and_wonder_ring_order() {
    use c6_sim::state::ProductionItem::{District, Wonder};
    let rules = stock_rules();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        w.set_city_population(city, 12);
        w.set_terrain(plot(2), Terrain::Coast, false);
        for t in &rules.techs {
            w.grant_tech(A, t.kind);
        }
        for c in &rules.civics {
            w.grant_civic(A, c.kind);
        }
        city
    });
    for reserved in [false, true] {
        if reserved {
            let item = District {
                kind: DistrictKind::Campus,
                plot: plot(4),
            };
            sim.execute(
                A,
                Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item,
                }),
            )
            .unwrap();
        }
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let c = sim.state().cities().get(city).unwrap();
        let valid = |item: &c6_sim::state::ProductionItem| {
            economy::can_produce(sim.state(), city, *item).is_ok()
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
        assert_eq!(
            economy::district_sites(sim.state(), c, v.player()).collect::<Vec<_>>(),
            expected
        );
        assert!(
            expected
                .iter()
                .any(|item| matches!(item,District{kind,..} if *kind==DistrictKind::Campus))
        );
        for w in &rules.wonders {
            let kind = w.kind;
            let legal = sim
                .state()
                .board()
                .geometry()
                .city_plots(c.plot)
                .filter(|&plot| valid(&Wonder { kind, plot }));
            assert!(
                v.own_city(city)
                    .into_iter()
                    .flat_map(|c| c6_sim::economy::wonder_plots(sim.state(), c, v.player(), kind))
                    .eq(legal)
            );
            expected.extend(
                v.own_city(city)
                    .into_iter()
                    .flat_map(|c| c6_sim::economy::wonder_plots(sim.state(), c, v.player(), kind))
                    .next()
                    .map(|plot| Wonder { kind, plot }),
            );
        }
        let actual = v
            .iter_producible_items(city)
            .filter(|i| matches!(i, District { .. } | Wonder { .. }))
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
        let other = PlayerView::from_simulator(&sim, B).unwrap();
        assert!(other.iter_producible_items(city).next().is_none());
        assert!(other.iter_city_construction(city).next().is_none());
    }
}

#[path = "phase4/archaeology.rs"]
mod archaeology;
#[path = "phase4/boosts.rs"]
mod boosts;
#[path = "phase4/buildings.rs"]
mod buildings;
#[path = "phase4/citizens.rs"]
mod citizens;
#[path = "phase4/city_transfer.rs"]
mod city_transfer;
#[path = "phase4/collections.rs"]
mod collections;
#[path = "phase4/dedications.rs"]
mod dedications;
#[path = "phase4/district_cost.rs"]
mod district_cost;
#[path = "phase4/dominance.rs"]
mod dominance;
#[path = "phase4/duel_outcome.rs"]
mod duel_outcome;
#[path = "phase4/engineering.rs"]
mod engineering;
#[path = "phase4/escorts.rs"]
mod escorts;
#[path = "phase4/exchanges.rs"]
mod exchanges;
#[path = "phase4/forestry.rs"]
mod forestry;
#[path = "phase4/future.rs"]
mod future;
#[path = "phase4/governors.rs"]
mod governors;
#[path = "phase4/great_people.rs"]
mod great_people;
#[path = "phase4/history.rs"]
mod history;
#[path = "phase4/loyalty.rs"]
mod loyalty;
#[path = "phase4/npc_production.rs"]
mod npc_production;
#[path = "phase4/npc_seats.rs"]
mod npc_seats;
#[path = "phase4/npc_trade.rs"]
mod npc_trade;
#[path = "phase4/opening.rs"]
mod opening;
#[path = "phase4/placement.rs"]
mod placement;
#[path = "phase4/player_writes.rs"]
mod player_writes;
#[path = "phase4/portugal.rs"]
mod portugal;
#[path = "phase4/preserve.rs"]
mod preserve;
#[path = "phase4/production.rs"]
mod production;
#[path = "phase4/roster.rs"]
mod roster;
#[path = "phase4/teams.rs"]
mod teams;
#[path = "phase4/trade.rs"]
mod trade;
#[path = "phase4/transfers.rs"]
mod transfers;
#[path = "phase4/upgrades.rs"]
mod upgrades;
#[path = "phase4/war_agreements.rs"]
mod war_agreements;
#[path = "phase4/wonder_sites.rs"]
mod wonder_sites;

#[path = "phase4/orders.rs"]
mod orders;

#[path = "support/drive.rs"]
mod offline;

fn votes(
    view: &PlayerView<'_>,
    issue: c6_sim::state::congress::Issue,
) -> impl Iterator<Item = c6_sim::state::congress::Vote> {
    use c6_sim::state::congress::{Resolution, Vote};
    let favor = view.player().diplomatic_favor;
    let speed = view.game_speed();
    let actor = view.actor();
    view.congress_targets(issue)
        .into_iter()
        .flat_map(move |target| {
            [true, false]
                .into_iter()
                .map(move |support| Resolution { target, support })
                .filter(move |choice| choice.allows_voter(actor))
                .flat_map(move |choice| {
                    (1..=u16::MAX)
                        .map(move |votes| Vote { choice, votes })
                        .take_while(move |v| v.cost(speed) <= favor)
                })
        })
}

#[path = "phase4/rules_audit.rs"]
mod rules_audit;
