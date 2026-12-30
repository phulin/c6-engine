use super::*;
use crate::{
    economy::actions::{apply_pillage, prepare_pillage},
    movement,
};
use c6_core::{MovementPoints as Mp, RouteTier};
use c6_rules::PlunderKind;

#[test]
#[ignore = "requires the prepared GOTM 218 save pair and actions_218.py output"]
fn gotm_218_pillage_occurrences_and_opening_progress() {
    let read = |name| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(name).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_218");
    let actions = read("C6_GOTM_218_ACTIONS");
    let pillages: Vec<_> = actions
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["kind"] == "PILLAGE")
        .collect();
    assert_eq!(pillages.len(), 53);
    let (r, _) = industries::enabled();
    for (index, turn, target, techs, civics) in [
        (0, 94, "DISTRICT_ROYAL_NAVY_DOCKYARD", 19, 12),
        (44, 141, "IMPROVEMENT_INDUSTRY", 40, 28),
    ] {
        let action = pillages[index];
        assert_eq!(action["target"], target);
        assert_eq!(action["turn"], turn);
        let row = &pair["turns"][turn - 1];
        assert_eq!(row["turn"], turn);
        assert_eq!(row["techs"], techs);
        assert_eq!(row["civics"], civics);
        let key = action["unit"]
            .as_str()
            .unwrap()
            .strip_prefix("UNIT_")
            .unwrap()
            .to_lowercase();
        let kind = r.units.iter().find(|d| d.key == key).unwrap().kind;
        // The archive identifies neither the unit instance nor the victim.
        // Use the opening counts only, independent of order within the turn.
        if turn == 141 {
            let site = &pair["end"]["plots"][1024];
            assert_eq!(site["im"], target);
            assert_eq!(site["r"], "RESOURCE_TEA");
            assert_eq!(site["p"], true);
        }
        exercise(turn, kind, techs, civics);
    }
}

fn exercise(turn: usize, kind: c6_core::UnitKind, techs: usize, civics: usize) {
    let (rules, ids) = industries::enabled();
    let r = &*rules;
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [a, b] = [0, 1].map(PlayerId::new);
    let p = PlotId::new;
    let naval = turn == 94;
    let site = p(if naval { 2796 } else { 1024 });
    let city_plot = p(if naval { 2880 } else { 1193 });
    let capital =
        lifecycle::apply_found_city(r, ids, &mut w, a, UnitId::NONE, p(3733), String::new());
    let city =
        lifecycle::apply_found_city(r, ids, &mut w, b, UnitId::NONE, city_plot, String::new());
    w.set_war(a, b, true);
    w.set_turn(turn as u32);
    if w.state().board().city_owner(site).is_none() {
        w.claim_plot_for_city(city, site);
    }
    let tea = r.resources.iter().find(|d| d.key == "tea").unwrap().kind;
    let supply = |s: &GameState| {
        economy::luxuries::supply(r, s, s.players().get(b).unwrap(), tea)
            .unwrap()
            .domestic
    };
    if naval {
        w.set_terrain(site, Terrain::Coast, false);
        let kind = r
            .districts
            .iter()
            .find(|d| d.key == "royal_navy_dockyard")
            .unwrap()
            .kind;
        economy::complete_item(
            r,
            &mut w,
            city,
            crate::state::ProductionItem::District { kind, plot: site },
        );
    } else {
        w.set_resource(site, tea);
        w.set_improvement(site, r.industry.as_ref().unwrap().kind);
        assert_eq!(supply(w.state()), 1);
        let chapel = r
            .buildings
            .iter()
            .find(|b| b.key == "gov_faith")
            .unwrap()
            .kind;
        w.add_city_building(capital, chapel);
        let raid = r.policies.iter().find(|d| d.key == "raid").unwrap().kind;
        w.player_mut(a).unwrap().active_policies_mut().push(raid);
    }
    {
        let mut player = w.player_mut(a).unwrap();
        for t in r.techs.iter().take(techs) {
            player.insert_tech(t.kind);
        }
        for c in r.civics.iter().take(civics) {
            player.insert_civic(c.kind);
        }
    }
    let partner = world::spawn_unit(
        r,
        &mut w,
        a,
        if naval {
            ids.great_admiral
        } else {
            ids.builder
        },
        site,
        None,
    );
    let unit = world::spawn_unit(r, &mut w, a, kind, site, None);
    for id in [partner, unit] {
        let max = movement::max_movement(r, w.state(), id);
        w.edit_unit(id, |u| {
            u.movement = max;
            u.movement_start = max;
            u.has_moved = false;
        });
    }
    movement::change_escort(r, &mut w, partner, Some(unit));
    let moves = |s: &GameState| [unit, partner].map(|id| s.units().get(id).unwrap().movement);
    let [before, unchanged] = moves(w.state());
    assert!(!w.state().units().get(partner).unwrap().has_moved);
    let plan = prepare_pillage(r, w.state(), a, unit).unwrap();
    assert_eq!(plan.plunder, PlunderKind::Gold);
    assert_eq!(
        (plan.amount, plan.bonus_faith),
        if naval { (158, 0) } else { (418, 15) }
    );
    let gold = w.state().players().get(a).unwrap().gold;
    apply_pillage(r, &mut w, a, plan);
    assert_eq!(
        w.state().players().get(a).unwrap().gold - gold,
        i64::from(plan.amount) * 100
    );
    assert_eq!(
        moves(w.state()),
        [before.spend(Mp::from_whole(3)), unchanged]
    );
    if naval {
        let id = w.state().board().district(site).unwrap();
        assert!(w.state().districts().get(id).unwrap().pillaged);
    } else {
        assert!(w.state().board().is_improvement_pillaged(site));
        assert_eq!(supply(w.state()), 0);
    }
    assert!(w.state().units().get(partner).unwrap().has_moved);
    // The original formation retains its moved flag after the pillager leaves.
    movement::change_escort(r, &mut w, unit, None);
    assert!(w.state().units().get(partner).unwrap().has_moved);
    assert_eq!(w.state().units().get(partner).unwrap().movement, unchanged);
}

#[test]
fn route_pillage_rechecks_current_allowances_and_preserves_healing() {
    let (r, ids) = stock_rules();
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let owner = PlayerId::new(0);
    let plot = PlotId::new(1024);
    w.set_route(plot, RouteTier::Ancient);
    let unit = world::spawn_unit(r, &mut w, owner, ids.horseman, plot, None);
    let promotion = r
        .promotions
        .iter()
        .find(|d| d.key == "depredation")
        .unwrap()
        .kind;
    // An expired one-point bonus leaves five personal points and a live
    // maximum of four. Only the second debit puts the unit below it.
    w.edit_unit(unit, |u| {
        u.promotions.insert(promotion.index());
        u.movement = Mp::from_whole(5);
        u.movement_start = u.movement;
        u.acted_this_turn = false;
        u.has_moved = false;
    });
    for moved in [false, true] {
        w.set_route_pillaged(plot, false);
        let plan = economy::routes::pillage(r, w.state(), owner, unit).unwrap();
        plan.apply(r, &mut w);
        let u = w.state().units().get(unit).unwrap();
        assert_eq!(u.has_moved, moved);
        assert!(!u.acted_this_turn);
        assert_eq!(u.movement, Mp::from_whole(if moved { 3 } else { 4 }));
        assert_eq!(u.movement_start, Mp::from_whole(4));
    }
}

#[test]
#[ignore = "requires the prepared GOTM 218 save pair"]
fn gotm_218_pending_courser_heals_wait_for_automation() {
    use crate::{Command, MovementOrder, Simulator};
    use crate::state::StandingOrder;

    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, ids) = stock_rules();
    let kind = r.units.iter().find(|d| d.key == "courser").unwrap().kind;
    let mut s = world_for_pair();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [a, b] = [0, 1].map(PlayerId::new);
    w.set_turn(145);
    w.set_active_player(a);
    w.player_mut(a)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    for (owner, center) in [(a, 3733), (b, 2482), (a, 3591), (a, 1105)] {
        lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
    }
    // Only the queue push turns and submission values are recorded.
    // Use no strategic stock to isolate defense from hit point recovery.
    let [first, second] = [(3591, 87), (1105, 29)].map(|(plot, hp)| {
        let site = &pair["end"]["plots"][plot as usize];
        assert_eq!(
            (site["o"].as_u64(), site["placed"].as_bool()),
            (Some(0), Some(true))
        );
        let id = world::spawn_unit(r, &mut w, a, kind, PlotId::new(plot), None);
        w.edit_unit(id, |u| u.hp = hp);
        id
    });
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let heal = |unit| Command::Movement(MovementOrder::FortifyUntilHealed { unit });
    sim.execute(a, heal(first)).unwrap();
    for seat in [a, b] {
        sim.execute(seat, Command::ForceEndTurn).unwrap();
    }
    // Partial movement is one controlled way to leave the second counter at zero.
    let mut s = sim.snapshot();
    s.world_mut(&mut context)
        .edit_unit(second, |u| u.movement = Mp::ONE);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(a, heal(second)).unwrap();
    for seat in [a, b] {
        sim.execute(seat, Command::ForceEndTurn).unwrap();
    }
    assert_eq!(sim.state().turn(), 147);
    for (id, hp, turns) in [(first, 87, 2), (second, 29, 0)] {
        let u = sim.state().units().get(id).unwrap();
        assert_eq!(
            (u.hp, u.fortified_turns, u.movement),
            (hp, turns, Mp::from_whole(5))
        );
        assert_eq!(u.standing_order, StandingOrder::FortifyUntilHealed);
        assert!(!movement::orders::ready_to_move(sim.state(), a, id));
    }
    let mut cancel = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    cancel
        .execute(a, Command::Movement(MovementOrder::Cancel { unit: second }))
        .unwrap();
    for (game, defense) in [(&mut sim, 1), (&mut cancel, 0)] {
        game.execute(a, Command::ForceEndTurn).unwrap();
        assert_eq!(
            game.state().units().get(second).unwrap().fortified_turns,
            defense
        );
    }
}
