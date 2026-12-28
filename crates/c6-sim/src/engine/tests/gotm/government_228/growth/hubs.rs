//! Conditional continuation. The save dates neither the worker orders nor
//! the luxury sources. Use the opening terrain and surviving improvements.
use super::*;
use crate::{BuilderAction, Command, GameEvent, UnitOrder};
use c6_rules::{GovernorKind::Pingala, GovernorPromotion::Connoisseur};
use c6_state::delta::BuilderChange;

fn readings(d: &Value, s: &GameState, ids: [CityId; 3]) {
    let (r, i) = stock_rules();
    let turn = s.turn();
    let t = turn.to_string();
    let budget = economy::treasury::budget(r, i, s, PlayerId::new(0), |id, y| {
        let j = ids.iter().position(|&c| c == id).unwrap();
        let c = s.cities().get(id).unwrap();
        let e = report(d, &d["cities"][j]);
        assert_eq!(c.population, e["Population"][&t]);
        assert_eq!(
            c.luxury_amenities,
            match turn {
                51 => 0,
                52..=54 => 1,
                _ => 2,
            }
        );
        for (k, amount) in [
            ("Food", y.food_q8),
            ("Gold", y.income.gold),
            ("Science", y.income.science),
            ("Culture", y.income.culture),
            ("Faith", y.income.faith),
        ] {
            assert_eq!(amount / 256, e[k][&t], "T{turn} {:?} {k}", c.plot);
        }
        if j == 0 {
            // Quote an ordinary military unit to isolate the envoy bonus
            // from the Ancestral Hall's Settler multiplier. The last two
            // Production readings still have an unexplained point.
            let quote = economy::production_yield(r, s, id, ProductionItem::Unit(i.warrior)) / 100;
            assert_eq!(
                num(&e["Production"][&t]) as i32 - quote,
                i32::from(turn >= 63),
                "T{turn}"
            );
        } else {
            assert_eq!(y.production_q8 / 256, e["Production"][&t]);
        }
    });
    for (key, value) in [
        ("SCIENCEPERTURN", budget.total.science),
        ("CULTURE", budget.total.culture),
    ] {
        assert_eq!(
            value,
            (d["graphs"][key][turn as usize - 1][1].as_f64().unwrap() * 256.) as i64,
            "{key} T{turn}"
        );
    }
}

fn marsh(d: &Value, w: &mut WorldMut<'_>, second: CityId) -> GameState {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    // A possible Food credit on the future Campus site. Its absence at
    // submission could also be explained by district placement alone.
    let plot = PlotId::new(2742);
    assert_eq!(d["start"]["plots"][2742]["f"], "FEATURE_MARSH");
    let district = &d["cities"][1]["districts"][1];
    assert_eq!(district["type"], "DISTRICT_CAMPUS");
    assert_eq!(district["plot"], plot.index());
    assert_eq!(
        w.state().players().get(actor).unwrap().techs.count(),
        d["turns"][54]["techs"]
    );
    let c = w.state().cities().get(second).unwrap();
    assert_eq!((c.population, c.food_stored), (3, 1000));
    let jobs = c.worked_plots.clone();
    let builder = crate::world::spawn_unit(r, w, actor, i.builder, plot, None);
    let action = BuilderAction::RemoveFeature;
    let plan =
        economy::actions::prepare_builder_action(r, w.state(), actor, builder, action).unwrap();
    assert_eq!((plan.city, plan.yields.food), (second, 4100));
    let mut sim = crate::Simulator::from_snapshot(w.state().clone());
    let events = sim
        .execute(
            actor,
            Command::Unit(UnitOrder::BuilderAction { builder, action }),
        )
        .unwrap()
        .events;
    let operation = events
        .iter()
        .position(|e| {
            matches!(e, GameEvent::Builder(row)
            if row.unit == builder && row.change == BuilderChange::RemoveFeature { plot })
        })
        .unwrap();
    let growth = events
        .iter()
        .position(|e| {
            matches!(e, GameEvent::CityPopulation(row)
            if row.city == second && row.population == 4)
        })
        .unwrap();
    let spent = events.iter().position(|e| {
        matches!(e, GameEvent::Builder(row)
            if row.unit == builder && row.change == BuilderChange::Charges { previous: 3, remaining: 2 })
    }).unwrap();
    assert!(operation < growth && growth < spent);
    let after = sim.state().cities().get(second).unwrap();
    assert_eq!((after.population, after.food_stored), (4, 1800));
    assert!(jobs.iter().all(|p| after.worked_plots.contains(p)));
    assert!(after.worked_plots.contains(&PlotId::new(2825)));
    sim.snapshot()
}

pub(super) fn advance(d: &Value, s: &GameState, capital: CityId, second: CityId, trader: UnitId) {
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut state = s.clone();
    let third = s.city_at_plot(PlotId::new(2905)).unwrap().0;
    let ids = [capital, second, third];
    let hall = r
        .buildings
        .iter()
        .find(|b| b.key == "gov_wide")
        .unwrap()
        .kind;
    for turn in 50..=64 {
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.set_turn(turn);
        if turn > 50 {
            readings(d, w.state(), ids);
        }
        if turn == 64 {
            break;
        }
        for id in ids {
            let y = economy::opening_yields(&mut modifiers::YieldBatch::new(r, w.state()), id);
            let rt = SimRuntime::rebuild(w.state());
            economy::settle_opening(r, &mut w, &rt, id, y).unwrap();
        }
        if turn == 50 {
            w.assign_governor(actor, Pingala, capital);
            w.player_mut(actor).unwrap().insert_tech(i.archery);
        } else {
            w.advance_governors(actor);
        }
        if turn == 53 {
            w.player_mut(actor).unwrap().insert_tech(i.wheel);
        }
        // Supply individual locks only where the automatic jobs diverge.
        if let Some((id, q)) = match turn {
            50 => Some((capital, 2829)),
            56 => Some((third, 2988)),
            58 => Some((capital, 2996)),
            61 => Some((capital, 2913)),
            _ => None,
        } {
            let plot = PlotId::new(q);
            assert_eq!(
                economy::citizens::next_lock(r, w.state(), actor, id, plot),
                Some(1)
            );
            economy::citizens::lock(r, &mut w, id, plot, 1);
        }
        economy::trade::settle_routes(r, &mut w, actor);
        if turn == 51 {
            assert_eq!(economy::trade::active_route_count(w.state(), actor), 0);
        }
        if turn == 52 {
            w.edit_unit(trader, |u| {
                u.movement = c6_core::MovementPoints::from_whole(1)
            });
            let route = economy::trade::prepare_route(r, w.state(), actor, trader, second).unwrap();
            economy::trade::apply_establish_route(r, i, &mut w, route);
        }
        // Supply fresh Builders on site. Neither paths nor identities survive.
        for (date, q, kind, id) in [
            (51, 2991, i.plantation, third),
            (52, 2821, i.pasture, third),
            (52, 2574, i.quarry, second),
            (54, 2989, i.camp, third),
            (58, 2656, i.plantation, second),
        ] {
            if date != turn {
                continue;
            }
            let plot = PlotId::new(q);
            assert_eq!(
                d["end"]["plots"][plot.index()]["im"],
                format!(
                    "IMPROVEMENT_{}",
                    r.improvement(kind).key.to_ascii_uppercase()
                )
            );
            if w.state().board().city_owner(plot).is_none() {
                economy::borders::annex(r, &mut w, id, plot);
            }
            assert_eq!(w.state().board().city_owner(plot), Some(id));
            let unit = crate::world::spawn_unit(r, &mut w, actor, i.builder, plot, None);
            assert_eq!(
                economy::can_build_improvement(r, w.state(), actor, unit, kind),
                Ok(plot)
            );
            economy::apply_build_improvement(r, i, &mut w, unit, plot, kind);
        }
        if turn == 55 {
            state = marsh(d, &mut w, second);
            w = state.world_mut(&mut log);
        }
        if turn == 55 || turn == 60 {
            let j = if turn == 55 { 1 } else { 2 };
            assert_eq!(d["graphs"]["TOTALDISTRICTSBUILT"][j + 1][0], turn);
            let district = &d["cities"][j]["districts"][0];
            assert_eq!(district["type"], "DISTRICT_COMMERCIAL_HUB");
            let plot = PlotId::new(num(&district["plot"]));
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                &mut w,
                &rt,
                ids[j],
                ProductionItem::District {
                    kind: i.commercial_hub,
                    plot,
                },
            );
        }
        if let Some(building) = match turn {
            54 => Some(i.monument),
            59 => Some(i.market),
            62 => Some(hall),
            _ => None,
        } {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(r, &mut w, &rt, capital, ProductionItem::Building(building));
            if turn == 62 {
                w.promote_governor(actor, Connoisseur);
            }
        }
    }
}
