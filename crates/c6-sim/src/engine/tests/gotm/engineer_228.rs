//! The retained path is a forecast. Its coordinates are observations,
//! never supplied to the engine as waypoints.
use super::*;
use crate::movement::search::MovementPolicy as Policy;
use crate::{MovementOrder, movement};
use c6_core::RouteTier;
use c6_core::{ResourceKind, UnitKind};

#[test]
#[ignore = "requires GOTM 228 collections with the engineer formation"]
fn gotm_228_engineer_path() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let (mut state, _) = before_parks(&d);
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    for (key, tier) in [("roads", RouteTier::Modern), ("rail", RouteTier::Railroad)] {
        for q in d[key].as_array().unwrap() {
            w.set_route(PlotId::new(num(q)), tier);
        }
    }
    let nodes = d["engineer_path"].as_array().unwrap();
    let start = PlotId::new(num(&nodes[0][0]));
    let destination = PlotId::new(num(&nodes.last().unwrap()[0]));
    let unit = spawn_unit(&mut w, actor, UnitKind::MilitaryEngineer, start, None);
    let balance = MovementPoints::from_q8(num(&nodes[0][2]));
    w.edit_unit(unit, |u| {
        u.movement = balance;
        u.has_moved = true;
    });
    let cannon = r
        .units
        .iter()
        .find(|u| u.key == "field_cannon")
        .unwrap()
        .kind;
    spawn_unit(
        &mut w,
        actor,
        cannon,
        PlotId::new(num(&d["alerts"][2]["plot"])),
        None,
    );
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    visibility::refresh_all(&mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime));

    let mut query = movement::SpatialQueries::new(r, &sim.state, &sim.runtime, actor);
    let path = query.ordered(unit, destination, Policy::PREVIEW).unwrap();
    let forecast: Vec<_> = path
        .iter()
        .map(|a| [a.plot.index() as u32, a.turn + 1, a.remaining.q8()])
        .collect();
    assert_eq!(serde_json::json!(forecast), serde_json::json!(&nodes[1..]));
    sim.execute(
        actor,
        Command::Movement(MovementOrder::AttackMove { unit, destination }),
    )
    .unwrap();
    let u = sim.state.units().get(unit).unwrap();
    assert_eq!(
        (u.plot, u.movement, u.standing_order),
        (
            start,
            balance,
            StandingOrder::MoveTo {
                destination,
                allow_attack: true
            }
        )
    );
    assert!(!movement::orders::ready_to_move(&sim.state, actor, unit));
    let steps = sim
        .state
        .world_with_rules(&sim.rules, &mut sim.runtime)
        .take_waypoints(unit);
    assert_eq!(steps.len(), nodes.len() - 1);
    for (step, row) in steps.iter().rev().zip(&nodes[1..]) {
        assert_eq!(
            (step.plot, step.turn),
            (PlotId::new(num(&row[0])), 202 + num(&row[1]))
        );
        assert!(!step.unseen && !step.tunnel);
    }
}

#[test]
#[ignore = "requires GOTM 228 collections with railroad moment 1643"]
fn gotm_228_railroad_endpoints() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let (mut state, _) = before_parks(&d);
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let record = &d["first_railroad"];
    let turn = num(&record["turn"]);
    let plot = PlotId::new(num(&record["plot"]));
    w.set_turn(turn);
    // Hold the surviving rail network fixed except for the recorded gap.
    // Neither the engineer nor the timing of other segments is known.
    for q in d["rail"].as_array().unwrap() {
        let at = PlotId::new(num(q));
        if at != plot {
            w.set_route(at, RouteTier::Railroad);
        }
    }
    for (center, name) in record["centers"].as_object().unwrap() {
        let at = PlotId::new(center.parse().unwrap());
        let id = w.state().city_at_plot(at).unwrap().0;
        w.edit_city(id, |c| c.name = name.as_str().unwrap().into());
    }
    let mut p = w.player_mut(actor).unwrap();
    p.insert_tech(c6_core::TechKind::SteamPower);
    for k in [ResourceKind::Iron, ResourceKind::Coal] {
        p.strategic_stock_mut()[k.index()] = 1;
    }
    let engineer = spawn_unit(&mut w, actor, UnitKind::MilitaryEngineer, plot, None);
    let before = w.state().players().get(actor).unwrap().ages.era_score;
    let build = crate::economy::routes::prepare(r, w.state(), actor, engineer).unwrap();
    build.apply(&mut w, actor);
    let s = w.state();
    let result = s.first_railroad(actor).unwrap();
    assert_eq!(
        (result.turn, result.plot, result.world_first),
        (turn, plot, true)
    );
    assert_eq!(serde_json::json!(result.cities), record["names"]);
    assert_eq!(
        s.players().get(actor).unwrap().ages.era_score - before,
        record["points"]
    );
}
