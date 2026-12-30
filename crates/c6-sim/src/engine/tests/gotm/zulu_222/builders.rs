//! The save gives closing balances and placement. Supply construction
//! orders and one additional charge to test the two operation exits.
use super::*;
use crate::state::{PolicyPlacement, PolicyPosition, reports::BuilderChange};
use c6_core::{ImprovementKind, TechKind, UnitKind};

#[test]
#[ignore = "requires GOTM 222 pair and ratings with the Builder balances"]
fn gotm_222_final_builder_operations() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let rows = ratings["builders"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    assert!(
        ratings["policies"]["slots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|card| card["key"] == "logistics")
    );
    for (slot, center, site, improvement, remaining) in [
        (8, 2408, 2556, ImprovementKind::Mine, 2),
        (24, 2111, 2182, ImprovementKind::Mine, 0),
        (27, 2180, 2181, ImprovementKind::LumberMill, 4),
    ] {
        let saved = rows.iter().find(|v| v["slot"] == slot).unwrap();
        assert_eq!(saved["formation_plot"], site);
        assert_eq!(saved["charges"], remaining);
        let plot = PlotId::new(site);
        let tile = &pair["end"]["plots"][plot.index()];
        assert_eq!(tile["o"], actor.index());
        assert_eq!(tile["oc"], pair["end"]["plots"][center]["oc"]);
        assert_eq!(
            tile["im"],
            format!(
                "IMPROVEMENT_{}",
                r.improvement(improvement).key.to_ascii_uppercase()
            )
        );
        let mut state = load_map(&pair, "end", Leader::Shaka);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let city = crate::lifecycle::apply_found_city(
            &mut w,
            actor,
            UnitId::NONE,
            PlotId::new(center as u32),
            String::new(),
        );
        if w.state().board().owner(plot).is_none() {
            w.claim_plot_for_city(city, plot);
        }
        if slot == 8 {
            assert_eq!(tile["r"], "RESOURCE_IRON");
            w.set_resource(plot, c6_core::ResourceKind::Iron);
        }
        let p = w.player_mut(actor).unwrap();
        for tech in [
            TechKind::Mining,
            TechKind::BronzeWorking,
            TechKind::Construction,
        ] {
            p.techs.insert(tech.index());
        }
        p.set_policy_slots(&[PolicyPlacement {
            policy: r
                .policies
                .iter()
                .find(|p| p.key == "logistics")
                .unwrap()
                .kind,
            position: PolicyPosition {
                slot: c6_rules::PolicySlotKind::Military,
                index: 0,
            },
        }]);
        let builder = crate::world::spawn_unit(&mut w, actor, UnitKind::Builder, plot, None);
        let moves = crate::movement::max_movement(r, w.state(), builder);
        assert_eq!(moves, MovementPoints::from_whole(3));
        w.edit_unit(builder, |u| {
            u.charges = remaining + 1;
            u.movement = moves;
            u.movement_start = moves;
        });
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        let cmd = Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement,
        });
        let report = sim.execute(actor, cmd.clone()).unwrap();
        let changes: Vec<_> = report
            .events
            .iter()
            .filter_map(|event| match event {
                GameEvent::Builder(row) if row.unit == builder => Some(row.change),
                _ => None,
            })
            .collect();
        assert_eq!(
            changes,
            [
                BuilderChange::Improved { plot, improvement },
                BuilderChange::Charges {
                    previous: remaining + 1,
                    remaining
                },
            ]
        );
        assert_eq!(sim.state().board().improvement(plot), Some(improvement));
        assert!(sim.validate(actor, &cmd).is_err());
        let mut s = sim.snapshot();
        let p = s.players().get(actor).unwrap();
        if remaining > 0 {
            let u = s.units().get(builder).unwrap();
            assert_eq!(saved["plot"], u.plot.index());
            assert_eq!(saved["moved"], u.has_moved);
            assert_eq!(u.movement, MovementPoints::from_q8(num(&saved["moves_q8"])));
            assert_eq!(u.charges, remaining);
            assert_eq!(p.delayed_unit_types().count(), 0);
        } else {
            // DelayedDestroy skips FinishMoves. The save still has a
            // solo formation but no actual placement or sight.
            assert!(saved["plot"].is_null());
            assert_eq!(saved["visible"], 0);
            assert_eq!(saved["moved"], false);
            assert_eq!(moves, MovementPoints::from_q8(num(&saved["moves_q8"])));
            assert!(s.units().get(builder).is_none());
            assert!(sim.runtime().units_at(plot).next().is_none());
            assert_eq!(
                p.delayed_unit_types().collect::<Vec<_>>(),
                [UnitKind::Builder]
            );
            let mut pass = p.unit_turn_end();
            assert!(pass.next_instance(&s).is_none());
            s.world_mut(&mut context).finish_unit_turn(pass);
            assert_eq!(
                s.players().get(actor).unwrap().delayed_unit_types().count(),
                0
            );
        }
    }
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with original owners"]
fn gotm_222_final_builder_captures() {
    use crate::{movement, world::spawn_unit};
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let rows = ratings["builders"].as_array().unwrap();
    assert_eq!(rows.iter().filter(|v| v["original"] != 0).count(), 3);
    // Supply a capture at the final plot with the final charge balance.
    // The save doesn't timestamp these units or identify their captors.
    for (slot, seat, site, charges) in [(14, 4, 2384, 2), (27, 2, 2181, 4), (45, 4, 1958, 2)] {
        let saved = rows.iter().find(|v| v["slot"] == slot).unwrap();
        assert_eq!(saved["original"], seat);
        assert_eq!(saved["plot"], site);
        assert_eq!(saved["charges"], charges);
        let previous = PlayerId::new(seat);
        let plot = PlotId::new(site);
        let mut state = load_map(&pair, "end", Leader::Shaka);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_war(actor, previous, true);
        // Isolate the inherited grant by giving Sailing to the previous owner alone.
        w.player_mut(previous)
            .unwrap()
            .techs
            .insert(TechKind::Sailing.index());
        let old = spawn_unit(&mut w, previous, UnitKind::Builder, plot, None);
        w.edit_unit(old, |u| u.charges = charges);
        let guard = spawn_unit(&mut w, actor, UnitKind::Warrior, plot, None);
        let id = movement::capture::replace(&mut w, guard, old).unwrap();
        let sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        let s = sim.state();
        let u = s.units().get(id).unwrap();
        assert_eq!(s.captured_from(id), Some(previous));
        assert_eq!(saved["can_embark"], movement::can_embark(r, s, id));
        assert_eq!(u.charges, charges);
        assert_eq!(saved["moved"], u.has_moved);
        assert_eq!(u.movement, MovementPoints::from_q8(num(&saved["moves_q8"])));
        assert!(u.acted_this_turn && u.escort.is_none());
    }
}
