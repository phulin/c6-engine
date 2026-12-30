//! Notification v5 targets local slot 42. Experience v7 and the unit
//! record identify its pending level independently of the notification.
use super::*;

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_jong_promotion_notice() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let pair: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = stock_rules();
    let mut state = load_map(&pair, "end", Leader::Gitarja);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    w.player_mut(actor)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    w.set_turn(147);
    w.set_active_player(actor);
    crate::lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(3733),
        String::new(),
    );
    assert_eq!(
        pair["totals"]["UnitsTrainedByType"]["UNIT_INDONESIAN_JONG"],
        17
    );
    let kind = r
        .units
        .iter()
        .find(|d| d.key == "indonesian_jong")
        .unwrap()
        .kind;
    let promotion = |key: &str| r.promotions.iter().find(|p| p.key == key).unwrap().kind;
    let ship = crate::world::spawn_unit(r, &mut w, actor, kind, PlotId::new(2712), None);
    let other = crate::world::spawn_unit(r, &mut w, actor, kind, PlotId::new(2629), None);
    // The control supplies a final XP credit. Its size and source are unknown.
    w.edit_unit(ship, |u| {
        u.level = 1;
        u.xp = 44;
        u.promotions.insert(promotion("line_of_battle").index());
        u.movement = MovementPoints::ZERO;
    });
    w.edit_unit(other, |u| {
        u.level = 2;
        u.xp = 87;
    });
    crate::progression::experience::change(&mut w, ship, 3);
    assert_eq!(w.state().units().get(ship).unwrap().xp, 45);
    assert!(w.state().promotion_notice(actor).next().is_none());
    let mut sim = Simulator::from_snapshot(state);
    sim.continue_activation(actor, &mut vec![]);
    assert!(sim.state().promotion_notice(actor).eq([ship]));
    let state = serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    assert!(sim.state().promotion_notice(actor).eq([ship]));
    // No selection is recorded. Exercise a legal second promotion.
    sim.execute(
        actor,
        Command::Unit(UnitOrder::PromoteUnit {
            unit: ship,
            promotion: promotion("preparatory_fire"),
        }),
    )
    .unwrap();
    assert!(sim.state().promotion_notice(actor).next().is_none());
    assert_eq!(sim.state().units().get(ship).unwrap().level, 2);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}
