//! Single-threaded, warm searches on a fixed 84x54 board. Run in release mode.
use c6_core::UnitKind;
use c6_core::{MovementPoints, PlayerId, PlotId, RouteTier, UnitId};
use c6_rules::{Feature, Terrain, stock_rules};
use c6_sim::state::{Board, GameState, Player, PlayerKind, StandingOrder, Unit};
use c6_sim::{SimRuntime, movement};
use std::{hint::black_box, time::Instant};

fn measure(label: &str, iterations: u32, mut query: impl FnMut(u32) -> usize) {
    black_box(query(0));
    let start = Instant::now();
    let mut total = 0;
    for i in 0..iterations {
        total += black_box(query(i));
    }
    println!(
        "{label:22} {:10.0} ns/query  checksum {total}",
        start.elapsed().as_nanos() as f64 / iterations as f64
    );
}

fn main() {
    let rules = stock_rules();
    let mut state = GameState::new(
        1,
        1,
        200,
        Board::new(84, 54, false, Terrain::Grassland),
        rules.wonders.len(),
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for i in 0..2 {
        w.add_player(Player::new(
            PlayerId::NONE,
            i.to_string(),
            PlayerKind::Major,
            84 * 54,
            rules.techs.len(),
            rules.civics.len(),
            rules.units.len(),
            rules.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
    }
    let plot = |x, y| PlotId::new(y * 84 + x);
    for y in 0..54 {
        for x in 0..84 {
            let p = plot(x, y);
            if x == 64 {
                w.set_terrain(p, Terrain::Mountain, false);
            } else if (x * 7 + y * 3) % 13 < 3 {
                w.set_feature(p, Feature::Woods);
            }
        }
    }
    let mp = MovementPoints::from_whole(4);
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    w.set_war(a, b, true);
    let mut spawn = |owner, x, y| {
        w.spawn_unit(Unit {
            id: UnitId::NONE,
            tribe: None,
            owner,
            kind: UnitKind::Horseman,
            plot: plot(x, y),
            hp: 100,
            movement: mp,
            movement_start: mp,
            has_moved: false,
            moved_into_zoc: false,
            attacks_remaining: 1,
            charges: 0,
            xp: 0,
            level: 0,
            promotions: Default::default(),
            promotion_choices: None,
            formation: Default::default(),
            escort: None,
            fortified_turns: 0,
            embarked: false,
            fuel_penalty: 0,
            standing_order: StandingOrder::None,
            avoid_capture: false,
            acted_this_turn: false,
            eligible_to_heal: true,
            religion: None,
        })
    };
    let unit = spawn(a, 10, 27);
    for x in (13..60).step_by(6) {
        spawn(b, x, 26 + x % 5);
    }
    scouts(state.clone(), a);
    escort(state.clone(), unit);
    let mut rt = SimRuntime::rebuild(&state);
    measure("reach", 10000, |_| {
        movement::reachable_plots(rules, &state, &mut rt, unit).len()
    });
    for (label, x) in [("near", 17), ("far", 54), ("disconnected", 70)] {
        measure(label, 200, |i| {
            movement::find_path(
                rules,
                &state,
                &mut rt,
                unit,
                plot(x, 20 + i % 15),
                false,
                10000,
            )
            .map_or(0, |p| p.len())
        });
    }
    let mut w = state.world_mut(&mut context);
    for x in 10..60 {
        w.set_route(plot(x, 27), RouteTier::Railroad);
    }
    let mut rt = SimRuntime::rebuild(&state);
    measure("rail", 200, |i| {
        movement::find_path(
            rules,
            &state,
            &mut rt,
            unit,
            plot(53, 24 + i % 7),
            false,
            10000,
        )
        .map_or(0, |p| p.len())
    });
}

/// Four scouts share one observer and one search batch per activation.
/// The mountain column at x=64 isolates the final strip of land.
fn scouts(mut state: GameState, actor: PlayerId) {
    let rules = stock_rules();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let mut scout = *w.state().units().iter().next().unwrap().1;
    for i in 0..w.state().units().slot_count() {
        w.remove_unit(UnitId::new(i as u32));
    }
    scout.kind = UnitKind::Scout;
    scout.movement = MovementPoints::from_whole(3);
    scout.movement_start = scout.movement;
    let units = [9, 20, 33, 44].map(|y| {
        scout.plot = PlotId::new(y * 84 + 36);
        scout.id = UnitId::NONE;
        w.spawn_unit(scout)
    });
    let mut scratch = movement::SpatialScratch::default();
    for (label, columns) in [
        ("scouts / near", 42),
        ("scouts / far", 60),
        ("scouts / isolated", 72),
        ("scouts / explored", 84),
    ] {
        let mut w = state.world_mut(&mut context);
        for y in 0..54 {
            for x in 0..columns {
                let p = PlotId::new(y * 84 + x);
                let m = c6_sim::visibility::snapshot_plot_for_player(rules, w.state(), actor, p);
                w.remember_plot(actor, p, m);
            }
        }
        let rt = SimRuntime::rebuild(&state);
        measure(label, 100, |_| {
            let mut q = movement::SpatialQueries::with_scratch(
                rules,
                &state,
                &rt,
                actor,
                std::mem::take(&mut scratch),
            );
            let mut sum = 0;
            for id in units {
                sum += q.frontier(id).map_or(0, |route| route.len() + 1);
            }
            scratch = q.into_scratch(None);
            sum
        });
    }
}

/// Compare solo and linked searches against the same terrain and opponents.
/// The builder limits this formation to two movement points per turn.
fn escort(mut state: GameState, unit: UnitId) {
    let rules = stock_rules();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let mut builder = *w.state().units().get(unit).unwrap();
    builder.id = UnitId::NONE;
    builder.kind = UnitKind::Builder;
    builder.movement = MovementPoints::from_whole(2);
    builder.movement_start = builder.movement;
    let other = w.spawn_unit(builder);
    w.link_escort(unit, other);
    let mut rt = SimRuntime::rebuild(&state);
    measure("escort / reach", 2000, |_| {
        movement::reachable_plots(rules, &state, &mut rt, unit).len()
    });
    measure("escort / far", 200, |i| {
        movement::find_path(
            rules,
            &state,
            &mut rt,
            unit,
            PlotId::new((20 + i % 15) * 84 + 54),
            false,
            10000,
        )
        .map_or(0, |p| p.len())
    });
}
