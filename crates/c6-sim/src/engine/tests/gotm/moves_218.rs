//! The only surviving Move To nodes are already in progress. Restore
//! their last recorded positions without inventing their earlier legs.
use super::*;
use crate::{MovementOrder, movement};

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_five_moves_survive_readiness_even_with_an_occupied_site() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let pair: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = stock_rules();
    let mut state = load_map(&pair, "end", Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let actor = PlayerId::new(0);
    let p = PlotId::new;
    w.set_turn(147);
    w.set_active_player(actor);
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    for name in [
        "shipbuilding",
        "cartography",
        "square_rigging",
        "steam_power",
    ] {
        let tech = r.techs.iter().find(|d| d.key == name).unwrap().kind;
        w.player_mut(actor).unwrap().insert_tech(tech);
    }
    for (owner, at) in [(actor, 3733), (PlayerId::new(1), 2482)] {
        crate::lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            owner,
            UnitId::NONE,
            p(at),
            String::new(),
        );
    }
    let alcazar = r
        .improvements
        .iter()
        .find(|d| d.key == "alcazar")
        .unwrap()
        .kind;
    for at in [3433, 3635] {
        assert_eq!(pair["end"]["plots"][at]["im"], "IMPROVEMENT_ALCAZAR");
        w.set_improvement(p(at as u32), alcazar);
    }
    let knight = r.units.iter().find(|d| d.key == "knight").unwrap().kind;
    // Slot order and flags from naval_218.py. The 0x10 permission was
    // retained on all five nodes, including the civilian orders.
    let orders = [
        (r.archaeology.unwrap().archaeologist, 3152, 2736, 5, 0),
        (ids.builder, 3433, 3515, 2, 2),
        (ids.builder, 3314, 3481, 5, 0),
        (ids.builder, 3647, 3730, 2, 0),
        (knight, 3635, 3636, 4, 2),
    ]
    .map(|(kind, at, goal, moves, defense)| {
        let id = crate::world::spawn_unit(r, &mut w, actor, kind, p(at), None);
        movement::placement::finish_placement(r, &mut w, id);
        let order = StandingOrder::MoveTo {
            destination: p(goal),
            allow_attack: true,
        };
        let embarked = w.state().board().terrain(p(at)).is_water();
        w.edit_unit(id, |u| {
            u.embarked = embarked;
            u.movement = MovementPoints::ZERO;
            u.standing_order = order;
        });
        (id, p(at), order, MovementPoints::from_whole(moves), defense)
    });
    assert_eq!(pair["end"]["plots"][2736]["r"], "RESOURCE_ANTIQUITY_SITE");
    crate::world::spawn_unit(r, &mut w, actor, ids.builder, p(2736), None);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    // A checkpoint already includes current sight, including Builder 58.
    // Initialize that layer explicitly for this partial reconstruction.
    visibility::refresh_all(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        &mut sim.runtime,
    );
    sim.runtime
        .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
    assert!(
        sim.state()
            .players()
            .get(actor)
            .unwrap()
            .visible
            .contains(2736)
    );
    sim.continue_activation(actor, &mut vec![]);
    for (id, plot, order, moves, defense) in orders {
        let u = sim.state().units().get(id).unwrap();
        assert_eq!(
            (u.plot, u.standing_order, u.movement, u.fortified_turns),
            (plot, order, moves, defense)
        );
        assert!(movement::orders::can_cancel(sim.state(), actor, id));
        assert!(!movement::orders::ready_to_move(sim.state(), actor, id));
    }
    // Controlled continuations after the save. Keep the Builder on
    // the site and contrast cancellation with an unobstructed final edge.
    let archaeologist = orders[0].0;
    let rider = orders[4].0;
    let mut cancel = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    cancel
        .execute(
            actor,
            Command::Movement(MovementOrder::Cancel { unit: rider }),
        )
        .unwrap();
    assert!(movement::orders::ready_to_move(
        cancel.state(),
        actor,
        rider
    ));
    for (game, at, defense) in [(&mut sim, 3636, 0), (&mut cancel, 3635, 2)] {
        game.execute(actor, Command::ForceEndTurn).unwrap();
        let rider = game.state().units().get(rider).unwrap();
        assert_eq!(
            (rider.plot, rider.fortified_turns, rider.standing_order),
            (p(at), defense, StandingOrder::None)
        );
        let blocked = game.state().units().get(archaeologist).unwrap();
        assert_eq!(
            (blocked.plot, blocked.standing_order),
            (p(3152), StandingOrder::None)
        );
    }
}

#[test]
fn human_move_rechecks_the_destination_after_tactical_orders() {
    let (r, ids) = stock_rules();
    let (mut state, actor, other) = human_seats();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let p = PlotId::new;
    for (owner, at) in [(actor, 27), (other, 69)] {
        crate::lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            owner,
            UnitId::NONE,
            p(at),
            String::new(),
        );
    }
    let mover = crate::world::spawn_unit(r, &mut w, actor, ids.builder, p(39), None);
    let blocker = crate::world::spawn_unit(r, &mut w, actor, ids.builder, p(43), None);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(
        actor,
        Command::Movement(MovementOrder::MoveTo {
            unit: mover,
            destination: p(42),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(mover).unwrap().plot, p(41));
    for seat in [actor, other] {
        sim.execute(seat, Command::ForceEndTurn).unwrap();
    }
    let u = sim.state().units().get(mover).unwrap();
    assert_eq!((u.plot, u.movement), (p(41), MovementPoints::from_whole(2)));
    assert!(u.has_pending_operation());
    sim.execute(
        actor,
        Command::Movement(MovementOrder::MoveUnit {
            unit: blocker,
            to: p(42),
        }),
    )
    .unwrap();
    sim.execute(actor, Command::ForceEndTurn).unwrap();
    let u = sim.state().units().get(mover).unwrap();
    assert_eq!((u.plot, u.standing_order), (p(41), StandingOrder::None));
}

#[test]
fn closing_move_uses_a_new_hill_road_only_after_the_traders_slot() {
    let (r, ids) = stock_rules();
    let p = PlotId::new;
    for trader_first in [false, true] {
        let (mut state, actor, other) = human_seats();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.set_turn(2);
        crate::lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            other,
            UnitId::NONE,
            p(81),
            String::new(),
        );
        let [origin, destination] = [38, 43].map(|at| {
            crate::lifecycle::apply_found_city(
                r,
                ids,
                &mut w,
                actor,
                UnitId::NONE,
                p(at),
                String::new(),
            )
        });
        w.set_terrain(p(40), Terrain::Grassland, true);
        w.set_route(p(39), c6_core::RouteTier::Ancient);
        let mut kinds = [ids.builder, ids.trader];
        if trader_first {
            kinds.reverse();
        }
        let units = kinds.map(|kind| crate::world::spawn_unit(r, &mut w, actor, kind, p(39), None));
        let mover = units[usize::from(trader_first)];
        let trader = units[usize::from(!trader_first)];
        w.add_trade_route(c6_state::TradeRoute {
            owner: actor,
            origin,
            destination,
            trader_unit: trader,
            path: (38..=43).map(p).collect(),
            started_turn: 1,
            turns_remaining: 29,
        });
        w.edit_unit(mover, |u| {
            u.movement = MovementPoints::from_whole(2);
            u.standing_order = StandingOrder::MoveTo {
                destination: p(40),
                allow_attack: true,
            };
        });
        let mut sim = Simulator::from_snapshot(state);
        visibility::refresh_all(
            r,
            &mut sim.state.world_mut(&mut sim.deltas),
            &mut sim.runtime,
        );
        sim.runtime
            .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
        sim.execute(actor, Command::ForceEndTurn).unwrap();
        assert_eq!(sim.state().units().get(trader).unwrap().plot, p(40));
        assert_eq!(
            sim.state().board().route(p(40)),
            c6_core::RouteTier::Ancient
        );
        let u = sim.state().units().get(mover).unwrap();
        assert_eq!((u.plot, u.standing_order), (p(40), StandingOrder::None));
        assert_eq!(u.movement, MovementPoints::from_whole(trader_first.into()));
        sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    }
}

fn human_seats() -> (GameState, PlayerId, PlayerId) {
    let (r, ids) = stock_rules();
    let mut state = GameState::new(
        1,
        1,
        500,
        Board::new(12, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let [actor, other] = [(); 2].map(|_| {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            96,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ))
    });
    w.set_active_player(actor);
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Prince));
    (state, actor, other)
}
