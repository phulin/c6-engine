//! Branch at the second city's T71 activation. The other two edges
//! retain their latest dispatch and counters, not the first departure.
use super::*;
use crate::movement::{self, MoveError};
use c6_core::{CityId, Yields};
use c6_rules::{CompiledRules, StockIds};

pub(super) fn check(
    r: &CompiledRules,
    i: StockIds,
    state: GameState,
    towns: &[CityId],
    trader: UnitId,
    pair: &Value,
) {
    assert_eq!(pair["builder_grant"], serde_json::json!([72, 3319]));
    for controls in [(false, false), (true, false), (true, true)] {
        branch(r, i, state.clone(), towns, trader, pair, controls);
    }
}

fn branch(
    r: &CompiledRules,
    i: StockIds,
    mut state: GameState,
    towns: &[CityId],
    trader: UnitId,
    pair: &Value,
    (improved, extra_luxury): (bool, bool),
) {
    let mut builder = UnitId::NONE;
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let a = PlayerId::new(0);
    let p = PlotId::new;
    let edges = [
        &pair["return_route"],
        &pair["other_domestic"][0],
        &pair["other_domestic"][1],
    ];
    let paths = edges.map(|edge| {
        edge[5]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| p(num(v)))
            .collect::<Vec<_>>()
    });
    let starts = [74usize, 71, 72];
    let mut traders = [trader; 3];
    w.update_player_sight(a, |s, b, _| {
        for q in paths.iter().flatten() {
            s.discovered.insert(q.index());
        }
        // Territory at 3403 reveals its neighboring Fish.
        s.discovered.insert(3487);
        s.remembered[3487].resource = b.resource(p(3487)).unwrap();
        s.remembered[3487].terrain = b.terrain(p(3487));
    });
    for t in 71..=80 {
        w.set_turn(t as u32);
        for (k, &id) in towns[1..].iter().enumerate() {
            if t == 71 && k == 0 {
                continue;
            }

            let history = report(pair, &pair["cities"][k + 1]);
            let income = economy::trade::city_trade_route_yields(r, w.state(), id);
            assert_eq!(
                income,
                if t > starts[k] {
                    Yields::whole(4, 5, 0, 0, 0, 0)
                } else {
                    Yields::ZERO
                }
            );
            if t > starts[k] {
                let unit = traders[k];
                let moves = movement::max_movement(r, w.state(), unit);
                w.edit_unit(unit, |u| u.movement = moves);
                let rt = SimRuntime::rebuild(w.state());
                let step = t - starts[k];
                let leg = paths[k].len() - 1;
                let at = |step: usize| paths[k][leg - leg.abs_diff(step)];
                assert_eq!(w.state().units().get(unit).unwrap().plot, at(step));
                assert!(matches!(
                    movement::prepare_step(r, w.state(), &rt, a, unit, at(step + 1)),
                    Err(MoveError::CannotMoveTo)
                ));
            }
            let c = w.state().cities().get(id).unwrap();
            let turn = t.to_string();
            match k {
                0 => {
                    if t >= 73 {
                        assert!(c.worked_plots.contains(&p(3569)));
                        assert!(c.worked_plots.contains(&p(3570)));
                        assert_eq!(history["Population"][&turn], c.population);
                        if t <= 78 || extra_luxury {
                            dark::seventh(r, w.state(), id, history, t);
                        } else if improved {
                            assert_eq!(economy::city_net_amenities(r, w.state(), id), 4);
                            assert_eq!(
                                economy::city_output_whole(r, w.state(), id),
                                [23, 16, 6, 3, 5, 2]
                            );
                        }
                    }
                }
                1 => {
                    dark::sample(r, w.state(), id, history, t);
                    assert_eq!(c.worked_plots.contains(&p(3742)), t >= 78);
                }
                _ => {
                    // Leave improvement orders unknown. Measure the deficit with
                    // the two unimproved resources, including half growth at four.
                    if improved {
                        assert_eq!(
                            economy::city_housing(r, w.state(), id),
                            if t >= 76 { 6 } else { 5 }
                        );
                        if t < 80 || extra_luxury {
                            dark::sample(r, w.state(), id, history, t);
                        } else {
                            assert_eq!(c.population, 5);
                            assert_eq!(economy::city_net_amenities(r, w.state(), id), -1);
                            assert_eq!(
                                economy::city_output_whole(r, w.state(), id),
                                [18, 12, 6, 2, 3, 2]
                            );
                        }
                    } else if t <= 73 {
                        dark::sample(r, w.state(), id, history, t);
                    } else {
                        let [food, _, gold, ..] = economy::city_output_whole(r, w.state(), id);
                        if t < 80 {
                            assert_eq!(history["Food"][&turn], food + 1);
                            assert_eq!(history["Gold"][&turn], gold + if t >= 76 { 2 } else { 0 });
                            assert_eq!(history["Population"][&turn], c.population);
                        } else {
                            assert_eq!((c.population, c.food_stored), (4, 2400));
                            assert_eq!(history["Population"]["80"], 5);
                        }
                        assert!(c.worked_plots.contains(&p(3152)));
                        assert_eq!(c.worked_plots.contains(&p(3234)), t >= 75);
                    }
                }
            }
            let rt = SimRuntime::rebuild(w.state());
            let done = economy::settle_city_activation(r, &mut w, &rt, id);
            assert_eq!(
                done,
                (t == 74 && k != 0).then(|| dark::harbor(i, [0, 3741, 3403][k]))
            );
        }
        if improved && t == 73 {
            progression::grant_technology(r, &mut w, a, i.construction);
        }
        if improved && t == 75 {
            progression::grant_technology(r, &mut w, a, i.writing);
        }
        if improved && t == 78 {
            assert_eq!(
                pair["entertainment"],
                serde_json::json!([
                    "DISTRICT_ENTERTAINMENT_COMPLEX",
                    "BUILDING_ARENA",
                    "BUILDING_COLOSSEUM"
                ])
            );
            // Sensitivity check only. Neither the source nor the date
            // of an extra Amenity can be inferred from whole yields.
            if extra_luxury {
                w.player_mut(a)
                    .unwrap()
                    .free_luxuries_mut()
                    .push((i.silk, 1));
                economy::allocate_luxuries(r, &mut w, a);
            }
            let second = towns[1];
            assert_eq!(pair["cities"][1]["districts"][1]["plot"], 3820);
            assert_eq!(pair["cities"][1]["wonders"][0]["plot"], 3737);
            if w.state().board().city_owner(p(3820)).is_none() {
                w.claim_plot_for_city(second, p(3820));
            }
            let before = economy::city_net_amenities(r, w.state(), second);
            for item in [
                ProductionItem::District {
                    kind: i.entertainment_complex,
                    plot: p(3820),
                },
                ProductionItem::Building(i.arena),
            ] {
                economy::can_produce(r, w.state(), second, item).unwrap();
                let rt = SimRuntime::rebuild(w.state());
                economy::complete_item(r, &mut w, &rt, second, item);
            }
            assert_eq!(
                economy::city_net_amenities(r, w.state(), second),
                before + 4
            );
            assert!(
                w.state()
                    .players()
                    .get(a)
                    .unwrap()
                    .tech_boosts
                    .contains(i.mathematics.index())
            );
            let kind = r
                .wonders
                .iter()
                .find(|d| d.key == "colosseum")
                .unwrap()
                .kind;
            order(
                &mut w,
                second,
                ProductionItem::Wonder {
                    kind,
                    plot: p(3737),
                },
            );
        }
        if improved && t == 79 {
            let fourth = towns[3];
            let c = w.state().cities().get(fourth).unwrap();
            assert!(c.worked_plots.contains(&p(3404)));
            assert!(!c.worked_plots.contains(&p(3320)));
            let before = economy::city_output_whole(r, w.state(), fourth);
            assert_eq!(pair["cities"][3]["districts"][1]["plot"], 3404);
            order(
                &mut w,
                fourth,
                ProductionItem::District {
                    kind: i.campus,
                    plot: p(3404),
                },
            );
            let c = w.state().cities().get(fourth).unwrap();
            assert!(!c.worked_plots.contains(&p(3404)));
            assert!(c.worked_plots.contains(&p(3320)));
            let after = economy::city_output_whole(r, w.state(), fourth);
            assert_eq!(after[0], before[0] - 1);
            assert_eq!(after[2], before[2] + 1);
        }
        if t == 73 {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                &mut w,
                &rt,
                towns[0],
                ProductionItem::Building(i.lighthouse),
            );
        }
        if t == 72 {
            assert!(economy::construction::grant_in_city(
                r, &mut w, towns[3], i.builder
            ));
            builder = *w.state().players().get(a).unwrap().units.last().unwrap();
            assert_eq!(w.state().units().get(builder).unwrap().plot, p(3319));
        }
        // Supply the three sites as controls. Neither the Builder's itinerary
        // nor the acquisition dates survive in the improvement roster.
        if improved && matches!(t, 73 | 75 | 79) {
            let (plot, kind) = if t == 73 {
                (p(3152), i.fishing_boats)
            } else if t == 79 {
                (p(3318), i.lumber_mill)
            } else {
                (p(3234), i.plantation)
            };
            w.move_unit(builder, plot);
            w.edit_unit(builder, |u| u.embarked = t == 73);
            let moves = movement::max_movement(r, w.state(), builder);
            w.edit_unit(builder, |u| u.movement = moves);
            assert_eq!(
                economy::can_build_improvement(r, w.state(), a, builder, kind),
                Ok(plot)
            );
            economy::apply_build_improvement(r, i, &mut w, builder, plot, kind);
            if t == 79 {
                let mass = r
                    .techs
                    .iter()
                    .find(|def| def.key == "mass_production")
                    .unwrap()
                    .kind;
                assert!(
                    w.state()
                        .players()
                        .get(a)
                        .unwrap()
                        .tech_boosts
                        .contains(mass.index())
                );
            }
        }
        if let Some(k) = starts.iter().position(|&s| s == t) {
            // Supply idle units locally without inventing production or transfer dates.
            if k != 0 {
                traders[k] = world::spawn_unit(r, &mut w, a, i.trader, paths[k][0], None);
            }
            let unit = traders[k];
            let moves = movement::max_movement(r, w.state(), unit);
            w.edit_unit(unit, |u| u.movement = moves);
            let route = economy::trade::prepare_route(r, w.state(), a, unit, towns[0]).unwrap();
            assert_eq!(route.path, paths[k]);
            economy::trade::apply_establish_route(r, i, &mut w, route);
        }
        economy::trade::settle_routes(r, &mut w, a);
    }
    if extra_luxury {
        // The two extra Marshes survive with these owners. Test their
        // yields without prescribing a purchase date or an assignment.
        for (k, site, old) in [(1, 3400, 3569), (3, 3237, 3320)] {
            assert_eq!(pair["end"]["plots"][site]["oc"], pair["cities"][k]["id"]);
            let mut trial = w.state().clone();
            let mut log = DeltaLog::new();
            let mut alt = trial.world_mut(&mut log);
            alt.claim_plot_for_city(towns[k], p(site as u32));
            let y = |q| economy::plot_yields(r, alt.state(), p(q), Some(a));
            assert_eq!(y(site as u32), Yields::whole(3, 2, 0, 0, 0, 0));
            assert_eq!(
                y(old),
                if k == 1 {
                    Yields::whole(2, 0, 0, 0, 0, 0)
                } else {
                    Yields::whole(1, 0, 1, 0, 0, 0)
                }
            );
            let history = report(pair, &pair["cities"][k]);
            assert_eq!(history["Food"]["81"], if k == 1 { 24 } else { 20 });
            assert_eq!(history["Production"]["81"], if k == 1 { 21 } else { 16 });
        }
        republic(r, i, &mut w, towns[1], pair);
        economy::compare_construction_tables(r, w.state(), towns[1], &pair["construction_q8"]);
    }
    if improved {
        // Freeze these holdings for the Currency check. The city center
        // itself extracts Silver in addition to the two Mines.
        w.set_turn(88);
        assert_eq!(pair["start"]["plots"][3824]["r"], "RESOURCE_SILVER");
        let kind = r.industry.as_ref().unwrap().kind;
        for known in [false, true] {
            if known {
                progression::grant_technology(r, &mut w, a, i.currency);
            }
            for site in [p(3234), p(3908)] {
                let forecast = |action| {
                    economy::projected_improvement_site(r, w.state(), a, site, kind, action, true)
                };
                assert_eq!(forecast(None).is_ok(), known);
                assert_eq!(
                    forecast(Some(crate::BuilderAction::RemoveImprovement)).is_ok(),
                    known && site == p(3908)
                );
            }
        }
        // The queue records at submission give the local contribution.
        // Subtract all other active production effects in the control.
        use crate::modifiers::{self, EvalContext};
        let bonus = |s: &GameState, unit| {
            let mut ctx = EvalContext::for_city(a, towns[3]);
            ctx.target_unit_kind = Some(unit);
            modifiers::production_bonus_q8(r, s, c6_rules::Channel::UnitProductionPercent, &ctx)
        };
        let before = r
            .units
            .iter()
            .map(|u| bonus(w.state(), u.kind))
            .collect::<Vec<_>>();
        let site = p(3234);
        let builder = world::spawn_unit(r, &mut w, a, i.builder, site, None);
        assert_eq!(
            economy::can_build_improvement(r, w.state(), a, builder, kind),
            Ok(site)
        );
        economy::apply_build_improvement(r, i, &mut w, builder, site, kind);
        for (u, prior) in r.units.iter().zip(before) {
            assert_eq!(
                pair["industry_unit_q8"][u.collection_index as usize],
                bonus(w.state(), u.kind) - prior,
                "{}",
                u.key
            );
        }
    }
}

// Hold the T80 jobs and amenities constant. Only the government, Serfdom
// and Feudalism are dated. Re-enacting Urban Planning is a control.
fn republic(
    r: &CompiledRules,
    i: StockIds,
    w: &mut c6_state::WorldMut<'_>,
    city: CityId,
    pair: &Value,
) {
    use c6_state::{PolicyPlacement, PolicyPosition};
    use progression::government;
    let a = PlayerId::new(0);
    let history = report(pair, &pair["cities"][1]);
    for t in 81..=88 {
        w.set_turn(t);
        let turn = t.to_string();
        let before = t <= 86;
        assert_eq!(history["Production"][&turn], if before { 21 } else { 19 });
        assert_eq!(history["Population"][&turn], if t == 81 { 7 } else { 8 });
        let income = economy::trade::city_trade_route_yields(r, w.state(), city);
        assert_eq!(
            income,
            if before {
                Yields::whole(4, 5, 0, 0, 0, 0)
            } else {
                Yields::whole(2, 3, 0, 0, 0, 0)
            }
        );
        let [food, production, ..] = economy::city_output_whole(r, w.state(), city);
        assert_eq!(
            (food, production),
            if before { (23, 18) } else { (21, 15) },
            "T{t}"
        );
        if t == 86 {
            let card = r.policies.iter().find(|d| d.key == "serfdom").unwrap();
            progression::grant_civic(r, w, a, card.prereq_civic.unwrap());
            government::can_adopt_government(r, w.state(), a, i.classical_republic).unwrap();
            government::adopt(r, w, a, i.classical_republic);
            let player = w.state().players().get(a).unwrap();
            let clear = government::placements(r, w.state(), player)
                .iter()
                .map(|p| p.position)
                .collect::<Vec<_>>();
            let slots = [i.urban_planning, card.kind].map(|policy| PolicyPlacement {
                policy,
                position: PolicyPosition {
                    slot: c6_rules::PolicySlotKind::Economic,
                    index: u8::from(policy == card.kind),
                },
            });
            government::prepare(
                r,
                w.state(),
                player,
                government::Loadout::Edit(&clear, &slots),
            )
            .unwrap()
            .unwrap()
            .apply(r, w, a);
        }
    }
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_occupied_trader_keeps_movement_for_its_itinerary() {
    use crate::MovementOrder;
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_218_OPENING").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = load_map(&pair, "end", Leader::Gitarja);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let a = PlayerId::new(0);
    let p = PlotId::new;
    w.set_turn(145);
    w.set_active_player(a);
    let [origin, destination] = [3733, 3653].map(|at| {
        crate::lifecycle::apply_found_city(r, i, &mut w, a, UnitId::NONE, p(at), String::new())
    });
    w.player_mut(a).unwrap().set_trade_capacity(14);
    let path = [3733, 3734, 3735, 3736, 3737, 3653].map(p);
    w.update_player_sight(a, |s, _, _| {
        for plot in path {
            s.discovered.insert(plot.index());
        }
    });
    w.remember_itinerary(origin, destination, path.to_vec());
    let unit = world::spawn_unit(r, &mut w, a, i.trader, path[0], None);
    let route = economy::trade::prepare_route(r, w.state(), a, unit, destination).unwrap();
    economy::trade::apply_establish_route(r, i, &mut w, route);
    w.set_turn(146);
    economy::trade::settle_routes(r, &mut w, a);
    w.set_turn(147);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.continue_activation(a, &mut vec![]);
    // naval_218.py matches slot 5's active operation, start turn and balance.
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(
        (u.plot, u.movement),
        (p(3735), MovementPoints::from_whole(2))
    );
    assert!(!movement::orders::ready_to_move(sim.state(), a, unit));
    let before = sim.snapshot();
    let to = p(3736);
    for order in [
        MovementOrder::MoveTo {
            unit,
            destination: to,
        },
        MovementOrder::MoveUnit { unit, to },
    ] {
        assert!(sim.execute(a, Command::Movement(order)).is_err());
        assert_eq!(sim.state(), &before);
    }
    sim.execute(a, Command::ForceEndTurn).unwrap();
    assert_eq!(sim.state().units().get(unit).unwrap().plot, to);
}
