//! Four persistent Alert nodes on the closing map. Only the aircraft
//! retains a running operation after several rounds without a sighting.
use super::*;
use crate::state::{MomentKey, air::Base};
use crate::{MovementOrder, combat::air, economy, movement::orders};
use c6_core::{ResourceKind, UnitKind};
use c6_rules::MilitaryFormation::{Army, Corps, Single};

const A: PlayerId = PlayerId::new(0);

#[test]
#[ignore = "requires GOTM 228 collections with operation queues"]
fn gotm_228_alerts_and_first_aircraft() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let (mut state, _) = before_parks(&d);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = w.state().city_at_plot(PlotId::new(2916)).unwrap().0;
    let hangar = r.buildings.iter().find(|b| b.key == "hangar").unwrap().kind;
    w.add_city_building(city, hangar);
    let mut p = w.player_mut(A).unwrap();
    p.set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    p.insert_tech(c6_core::TechKind::Flight);
    // Supply one construction payment and two subsequent activations.
    // Seat 6 already holds the world first for Oil on turn 193.
    p.strategic_stock_mut()[ResourceKind::Oil.index()] = 3;
    let rows = d["alerts"].as_array().unwrap();
    let mut roster = Vec::new();
    for row in &rows[..3] {
        let name = &row["name"];
        let kind = r.units.iter().find(|k| name == &k.key).unwrap().kind;
        let id = spawn_unit(&mut w, A, kind, PlotId::new(num(&row["plot"])), None);
        let inventory = d["treasury"]["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u[0] == *name)
            .unwrap();
        w.edit_unit(id, |u| {
            u.formation = [Single, Corps, Army][num(&inventory[2]) as usize]
        });
        roster.push(id);
    }
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let mut events = Vec::new();
    let alert = |sim: &mut Simulator, unit| {
        sim.execute(A, Command::Movement(MovementOrder::Alert { unit }))
            .unwrap();
    };
    // Isolate the two automation passes needed to reach sentry for
    // each ground unit. Supply closing ranks and locations throughout.
    for (&unit, row) in roster.iter().zip(rows) {
        sim.world_mut().set_turn(num(&row["turn"]));
        alert(&mut sim, unit);
        assert_eq!(sim.state.units().get(unit).unwrap().fortified_turns, 1);
        sim.finish_unit_orders(A);
        events.extend(sim.runtime_mut().take_events());
        let u = sim.state.units().get(unit).unwrap();
        assert_eq!(
            (u.fortified_turns, u.standing_order),
            (2, StandingOrder::Alert)
        );
    }
    let mut w = sim.world_mut();
    w.set_turn(num(&rows[3]["turn"]));
    w.remember_moment(
        PlayerId::new(6),
        MomentKey::StrategicUnit(ResourceKind::Oil),
    );
    let before = w.state().players().get(A).unwrap().ages.era_score;
    let kind = r.units.iter().find(|u| u.key == "biplane").unwrap().kind;
    let item = ProductionItem::Unit(kind);
    economy::can_produce(r, w.state(), city, item).unwrap();
    economy::complete_item(&mut w, city, item);
    let plane = w.state().flights()[0].unit;
    roster.push(plane);
    let p = w.state().players().get(A).unwrap();
    assert_eq!(p.ages.era_score - before, 6);
    assert_eq!(p.strategic_amount(ResourceKind::Oil), 2);
    assert_eq!(air::aerodrome_capacity(r, w.state(), city), Some((1, 3)));
    let origin = PlotId::new(num(&rows[3]["plot"]));
    let base = Base::Aerodrome(w.state().board().district(origin).unwrap());
    // Publish the independently completed order before entering the command loop.
    sim.continue_activation(A);
    events.extend(sim.runtime_mut().take_events());
    alert(&mut sim, plane);
    for turn in [202, 203] {
        sim.finish_unit_orders(A);
        events.extend(sim.runtime_mut().take_events());
        let mut w = sim.world_mut();
        w.set_turn(turn);
        economy::power::military_upkeep(&mut w, A);
        combat::history::snapshot(&mut w, A);
        sim.continue_activation(A);
        events.extend(sim.runtime_mut().take_events());
    }
    let s = sim.state();
    let p = s.players().get(A).unwrap();
    assert_eq!(p.strategic_amount(ResourceKind::Oil), 0);
    let f = &d["flight"];
    assert_eq!(p.air_military_strength, f["power"]);
    for (id, row) in roster.into_iter().zip(rows) {
        let u = s.units().get(id).unwrap();
        assert!(
            u.is_on_alert() && orders::can_cancel(s, A, id) && !orders::ready_to_move(s, A, id)
        );
        assert_eq!(orders::can_wake(s, A, id), row["sentry"]);
        assert_eq!(u.fortified_turns, row["defense"]);
        assert_eq!(u.movement.q8(), row["moves"]);
        assert_eq!(u.attacks_remaining, row["attacks"]);
    }
    let flight = s.flight(plane).unwrap();
    assert_eq!((flight.base, flight.patrol), (base, None));
    let u = s.units().get(plane).unwrap();
    assert_eq!(u.plot, origin);
    assert_eq!(u.xp, f["xp"]);
    assert_eq!(
        crate::progression::experience::multiplier_q8(r, s, u, false),
        f["multiplier"]
    );
    assert_eq!(
        combat::attack_range(
            crate::World::from_parts(r, s, sim.runtime()),
            u,
            AttackMode::Ranged
        ),
        f["reach"]
    );
    let mut seen = Vec::new();
    visibility::projected_sight(r, s, A, plane, origin, |plot| {
        seen.push([
            s.board().geometry().distance(origin, plot),
            plot.index() as u32,
        ]);
    });
    assert_eq!(serde_json::to_value(seen).unwrap(), f["seen"]);
    let sites = air::patrol_targets(r, s, A, plane).collect::<Vec<_>>();
    assert_eq!(
        sites,
        s.board()
            .geometry()
            .neighborhood(origin, 6)
            .filter(|p| sites.contains(p))
            .collect::<Vec<_>>()
    );
    assert!(sites.contains(&origin));
    assert!(!orders::can_move_to(r, s, A, plane, PlotId::new(2749)));
    assert!(air::rebase_targets(r, s, A, plane).any(|b| b == Base::Center(city)));
    sim.runtime().verify_matches_rebuild(s).unwrap();
}

#[test]
fn human_alert_updates_at_closing_and_rechecks_a_held_start() {
    let r = stock_rules();
    let (mut state, actor, _) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    human_and_rival(&mut w, actor);
    let unit = spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(41), None);
    let held = spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(43), None);
    w.edit_unit(held, |u| u.movement = MovementPoints::ZERO);
    let rt = crate::SimRuntime::rebuild(&state);
    visibility::refresh_all(&mut state.world_with_rules(r, &mut context));
    // Isolate order processing from victory checks on the tiny map.
    for id in [unit, held] {
        assert!(orders::can_alert(
            crate::World::from_parts(r, &state, &rt),
            actor,
            id
        ));
        state
            .world_mut(&mut context)
            .edit_unit(id, |u| orders::alert(r, u));
    }
    let mut sim = Simulator::from_snapshot(state);
    let mut events = vec![];
    sim.finish_unit_orders(actor);
    events.extend(sim.runtime_mut().take_events());
    assert_eq!(sim.state().units().get(unit).unwrap().fortified_turns, 2);
    assert_eq!(sim.state().units().get(held).unwrap().fortified_turns, 0);
    sim.continue_activation(actor);
    events.extend(sim.runtime_mut().take_events());
    assert!(!orders::can_wake(sim.state(), actor, unit));
    assert!(!orders::can_wake(sim.state(), actor, held));
    assert!(orders::can_cancel(sim.state(), actor, held));
    assert_eq!(sim.state().units().get(held).unwrap().fortified_turns, 0);
    let mut state = sim.snapshot();
    spawn_unit(
        &mut state.world_with_rules(r, &mut context),
        actor,
        UnitKind::Warrior,
        PlotId::new(43),
        None,
    );
    visibility::refresh_all(&mut state.world_with_rules(r, &mut context));
    let mut sim = Simulator::from_snapshot(state);
    sim.finish_unit_orders(actor);
    events.extend(sim.runtime_mut().take_events());
    assert!(orders::can_wake(sim.state(), actor, unit));
    assert!(orders::ready_to_move(sim.state(), actor, held));
    assert_eq!(sim.state().units().get(held).unwrap().fortified_turns, 0);
}

#[test]
fn human_air_alert_rechecks_enemy_before_handing_off_the_turn() {
    let r = stock_rules();
    let (mut state, actor, city) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let rival = human_and_rival(&mut w, actor);
    let kind = r.units.iter().find(|u| u.key == "biplane").unwrap().kind;
    let plane = spawn_unit(&mut w, actor, kind, PlotId::new(40), None);
    w.base_aircraft(plane, Base::Center(city));
    let target = PlotId::new(44);
    spawn_unit(&mut w, rival, UnitKind::Warrior, target, None);
    w.set_terrain(PlotId::new(42), Terrain::Mountain, false);
    visibility::refresh_all(&mut state.world_with_rules(r, &mut context));
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        actor,
        Command::Movement(MovementOrder::Alert { unit: plane }),
    )
    .unwrap();
    assert!(combat::plot_order(sim.world(), actor, plane, target, true).is_err());
    sim.world_mut().set_war(actor, rival, true);
    assert!(
        combat::plot_order(sim.world(), actor, plane, target, true)
            .unwrap()
            .is_some()
    );
    sim.finish_unit_orders(actor);
    assert!(orders::ready_to_move(sim.state(), actor, plane));
    let u = sim.state().units().get(plane).unwrap();
    assert_eq!(
        (u.attacks_remaining, u.movement.q8(), u.fortified_turns),
        (1, 1536, 0)
    );
}

fn human_and_rival(w: &mut crate::WorldMut<'_>, actor: PlayerId) -> PlayerId {
    let r = stock_rules();
    let rival = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        81,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ));
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Prince));
    crate::lifecycle::apply_found_city(w, rival, UnitId::NONE, PlotId::new(0), String::new());
    rival
}

#[test]
#[ignore = "requires GOTM 228 collections with operation queues"]
fn gotm_228_heal_on_an_allied_aqueduct() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let h = &d["heal"];
    let host = PlayerId::new(num(&h["host"]));
    let site = PlotId::new(num(&h["plot"]));
    assert_eq!(d["end"]["plots"][site.index()]["saved_owner"], h["host"]);
    let alliance = d["alliances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["seat"] == h["host"])
        .unwrap();
    assert_eq!(alliance["kind"], "RESEARCH");
    let (mut state, _) = before_parks(&d);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        host,
        UnitId::NONE,
        PlotId::new(num(&h["center"])),
        String::new(),
    );
    w.transfer_territory(city, site);
    w.add_deal(crate::state::diplomacy::Deal {
        from: A,
        to: host,
        active: true,
        expires: num(&alliance["turn"]) + 30,
        terms: crate::state::diplomacy::Terms {
            alliance: Some(c6_rules::Alliance::Research),
            ..Default::default()
        },
    });
    let mut p = w.player_mut(A).unwrap();
    p.set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    p.strategic_stock_mut()[ResourceKind::Niter.index()] = num(&h["niter"]) as i32;
    let kind = r
        .units
        .iter()
        .find(|u| u.key == "line_infantry")
        .unwrap()
        .kind;
    let id = spawn_unit(&mut w, A, kind, site, None);
    w.edit_unit(id, |u| {
        u.formation = [Single, Corps, Army][num(&h["rank"]) as usize];
        u.hp = Unit::MAX_HP - num(&h["damage"]) as i16;
    });
    // Hold HP fixed while isolating the operation passes. The initial wound
    // and intervening payments are not recorded.
    w.set_turn(num(&h["turn"]));
    orders::fortify(&mut w, id, true);
    let mut sim = Simulator::from_snapshot(state);
    let mut events = Vec::new();
    for turn in num(&h["turn"]) + 1..=num(&d["end"]["turn"]) {
        sim.finish_unit_orders(A);
        events.extend(sim.runtime_mut().take_events());
        sim.world_mut().set_turn(turn);
        sim.continue_activation(A);
        events.extend(sim.runtime_mut().take_events());
    }
    let u = sim.state().units().get(id).unwrap();
    assert_eq!(u.standing_order, StandingOrder::FortifyUntilHealed);
    assert_eq!(u.fortified_turns, h["defense"]);
    assert_eq!(u.movement.q8(), h["moves"]);
    assert_eq!(u.attacks_remaining, h["attacks"]);
    assert_eq!(crate::engine::healing::rate(sim.world(), u), 15);
    assert_eq!(crate::engine::healing::recovery(sim.world(), u), 4);
}

#[test]
fn human_held_heal_rechecks_the_stack_at_closing_only() {
    let (mut state, actor, _) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    human_and_rival(&mut w, actor);
    let mut units = vec![];
    for plot in [41, 43, 45] {
        let id = spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(plot), None);
        w.edit_unit(id, |u| {
            u.hp = 70;
            if plot != 45 {
                u.movement = MovementPoints::ZERO;
            }
        });
        orders::fortify(&mut w, id, true);
        units.push(id);
    }
    let mut sim = Simulator::from_snapshot(state);
    sim.continue_activation(actor);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    for id in &units {
        assert!(orders::can_cancel(w.state(), actor, *id));
        assert!(!orders::can_wake(w.state(), actor, *id));
    }
    w.append_teleport(units[0], PlotId::new(40));
    for plot in [43, 45] {
        spawn_unit(&mut w, actor, UnitKind::Warrior, PlotId::new(plot), None);
    }
    let mut sim = Simulator::from_snapshot(state);
    sim.finish_unit_orders(actor);
    let w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    assert!(w.front_teleport(units[0]).is_some());
    for (id, defense) in units.into_iter().zip([1, 0, 2]) {
        let u = w.state().units().get(id).unwrap();
        assert_eq!(u.fortified_turns, defense);
        assert_eq!(u.has_pending_operation(), defense != 0);
    }
}

#[test]
fn full_heal_clears_the_shared_path_and_only_the_healers_queue() {
    let (mut state, actor, _) = grassland_city();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let site = PlotId::new(41);
    let unit = spawn_unit(&mut w, actor, UnitKind::Warrior, site, None);
    let escort = spawn_unit(&mut w, actor, UnitKind::Builder, site, None);
    w.link_escort(unit, escort);
    w.edit_unit(unit, |u| u.hp = 95);
    orders::fortify(&mut w, unit, true);
    let destination = PlotId::new(42);
    w.append_teleport(unit, destination);
    let order = StandingOrder::MoveTo {
        destination,
        allow_attack: false,
    };
    w.edit_unit(escort, |u| u.standing_order = order);
    w.set_waypoints(
        escort,
        vec![crate::state::game::Waypoint {
            plot: destination,
            turn: 2,
            unseen: false,
            tunnel: false,
        }],
    );
    w.edit_unit(unit, |u| u.hp = Unit::MAX_HP);
    assert!(w.front_teleport(unit).is_none());
    assert!(w.take_waypoints(escort).is_empty());
    assert_eq!(w.state().units().get(escort).unwrap().standing_order, order);
    assert!(orders::can_cancel(w.state(), actor, escort));
}

#[test]
#[ignore = "requires GOTM 228 unit and formation moments"]
fn gotm_228_unit_moments() {
    use c6_rules::Era::*;
    let eras = [
        Ancient,
        Classical,
        Medieval,
        Renaissance,
        Industrial,
        Modern,
        Atomic,
        Information,
        Future,
    ];
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let mut s = opening(&d, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut count = 0;
    let rows = d["unit_moments"].as_array().unwrap();
    for row in rows {
        let kind = r
            .units
            .iter()
            .find(|u| u.collection_index == num(&row["unit"]) as u8)
            .unwrap()
            .kind;
        let key = match row["label"].as_str().unwrap() {
            "strategic" => MomentKey::StrategicUnit(match num(&row["resource"]) {
                42 => ResourceKind::Horses,
                43 => ResourceKind::Iron,
                44 => ResourceKind::Niter,
                45 => ResourceKind::Oil,
                _ => unreachable!(),
            }),
            "sea" => MomentKey::FirstShip,
            "air" => MomentKey::FirstAircraft,
            "corps" => MomentKey::Formation {
                naval: false,
                rank: Corps,
            },
            "army" => MomentKey::Formation {
                naval: false,
                rank: Army,
            },
            _ => unreachable!(),
        };
        let actor = PlayerId::new(num(&row["seat"]));
        if actor != A {
            assert!(w.remember_moment(actor, key));
            continue;
        }
        w.set_turn(num(&row["turn"]));
        w.set_world_era(eras[num(&row["era"]) as usize]);
        // Read the personal era from the domain row before dispatching
        // either of the two simultaneous Biplane moments.
        if let Some(era) = rows
            .iter()
            .find(|item| item["turn"] == row["turn"] && item["personal"].is_number())
            .and_then(|item| item["personal"].as_u64())
        {
            w.player_mut(A).unwrap().set_era(eras[era as usize]);
        }
        // The history identifies the type, not the source of the unit.
        // Exercise the rank signal directly at a supplied location. The
        // Biplane's creation produces both of the last two entries.
        if let MomentKey::Formation { rank, .. } = key {
            let id = spawn_unit(&mut w, A, kind, PlotId::new(2912), None);
            combat::formations::set_rank(&mut w, id, rank);
        } else if key != MomentKey::FirstAircraft {
            crate::progression::ages::military::created(&mut w, A, kind);
            crate::progression::ages::military::created(&mut w, A, kind);
        }
        let item = w.state().unit_moments(A).nth(count).unwrap();
        assert_eq!((item.key, item.unit), (key, kind));
        assert_eq!(item.turn, row["turn"]);
        assert_eq!(item.world_era as u8, row["era"]);
        assert_eq!(
            item.player_era.map(|era| era as u64),
            row["personal"].as_u64()
        );
        assert_eq!(item.world_first, row["first"]);
        assert_eq!(item.era_score, row["score"]);
        count += 1;
    }
    assert_eq!(count, 8);
    assert_eq!(s.unit_moments(A).count(), count);
    let loaded: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert!(loaded.unit_moments(A).eq(s.unit_moments(A)));
}
