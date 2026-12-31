use super::*;
use c6_ai::NpcDriver;
use c6_core::{CivicKind, DistrictKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{CityState, CityStateCategory};
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::state::ProductionItem;

fn minor(setup: impl FnOnce(&mut WorldMut<'_>, CityId)) -> (Simulator, CityId) {
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 11);
            w.clear_city_queue(city);
            {
                w.set_current_tech(C, Some(TechKind::Rocketry));
                w.set_current_civic(C, Some(CivicKind::ForeignTrade));
                w.set_gold(C, 0);
            }
            w.set_active_player(C);
            setup(w, city);
            city
        },
    )
}

fn next(sim: &Simulator, driver: &mut NpcDriver) -> Command {
    let decision = driver.decide_from_view(&PlayerView::from_simulator(sim, C).unwrap());
    assert!(!decision.has_draws(), "{decision:?}");
    decision.command().clone()
}
// Let CityBuild submit the development trees. At the next activation
// simulate a completed default build, preserving the observed sites.
fn submitted(sim: &Simulator, actor: PlayerId) -> (Simulator, NpcDriver) {
    let mut prior = Simulator::from_snapshot(sim.snapshot());
    let mut ai = NpcDriver::new();
    for _ in 0..16 {
        let decision = ai.decide_from_view(&PlayerView::from_simulator(&prior, actor).unwrap());
        match decision.command() {
            Command::City(
                CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    ..
                }
                | CityOrder::SetCitizenFocus { .. },
            ) => {
                prior.execute_decision(actor, decision).unwrap();
            }
            Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                ..
            }) => {
                panic!("new contracts are not available to Economic")
            }
            _ => break,
        }
    }
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_turn(sim.state().turn() + 1);
    (Simulator::from_snapshot(s), ai)
}

#[test]
fn worker_contract_uses_an_open_task_or_existing_builder_and_survives_checkpoint() {
    for rich in [false, true] {
        let (sim, city) = minor(|w, _| {
            w.set_resource(plot(12), ResourceKind::Wheat);
            if rich {
                w.set_gold(C, 100000);
            }
        });
        let (mut sim, mut driver) = submitted(&sim, C);
        let item = ProductionItem::Unit(UnitKind::Builder);
        let expected = if rich {
            CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                city,
                item,
            }
        } else {
            CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item,
            }
        };
        // Equal priorities preserve submission order. The Build City
        // Building request precedes the improvement's builder request.
        if rich {
            let first = next(&sim, &mut driver);
            assert!(
                matches!(first, Command::City(CityOrder::Purchase {currency:c6_sim::economy::Currency::Gold,city:id, item:ProductionItem::Unit(k)}) if id==city && sim.rules().unit(k).is_combat())
            );
            sim.execute(C, first).unwrap();
            driver = NpcDriver::from_state(
                bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
            );
        }
        let cmd = next(&sim, &mut driver);
        assert_eq!(cmd, Command::City(expected));
        sim.execute(C, cmd).unwrap();
        let bytes = serde_json::to_vec(driver.state()).unwrap();
        let mut restored = NpcDriver::from_state(serde_json::from_slice(&bytes).unwrap());
        let after = next(&sim, &mut driver);
        assert_eq!(after, next(&sim, &mut restored));
        assert_eq!(driver.state(), restored.state());
        assert!(
            !matches!(after, Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),item:k,..}|CityOrder::Purchase {currency:c6_sim::economy::Currency::Gold,item:k,..}) if k==item)
        );
        sim.execute(C, after).unwrap();
    }
}

#[test]
fn scientific_minor_builds_its_own_specialty_and_skips_other_categories() {
    let (sim, city) = minor(|w, city| {
        let plots: Vec<_> = w.state().board().geometry().city_plots(plot(11)).collect();
        for p in plots {
            if w.state().board().owner(p).is_none() {
                w.claim_plot_for_city(city, p);
            }
        }
        spawn(w, C, UnitKind::Builder, 11);
        w.set_city_state_identity(
            C,
            CityState::ALL
                .into_iter()
                .find(|s| s.category() == CityStateCategory::Scientific),
        );
        w.grant_tech(C, TechKind::Writing);
        w.grant_tech(C, TechKind::BronzeWorking);
    });
    let (mut sim, mut driver) = submitted(&sim, C);
    let cmd = next(&sim, &mut driver);
    assert!(
        matches!(&cmd,Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),city:id,item:ProductionItem::District{kind,..}}) if *id==city && *kind==DistrictKind::Campus),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}
#[test]
fn visible_attack_spends_from_full_balance_without_an_empty_queue() {
    let (mut sim, city) = minor(|w, city| {
        w.set_met(C, A);
        w.set_war(C, A, true);
        spawn(w, A, UnitKind::Knight, 12);
        w.damage_city_hp(city, 20);
        w.append_city_order(
            city,
            c6_sim::state::ProductionOrder {
                item: ProductionItem::Building(c6_core::BuildingKind::Monument),
                cost: 6000,
                progress: 200,
                fraction: 0,
            },
        );
        w.set_gold(C, 16000);
    });
    let mut ai = NpcDriver::new();
    let clear = next(&sim, &mut ai);
    assert_eq!(
        clear,
        Command::City(CityOrder::CancelProduction { city, index: 0 })
    );
    sim.execute(C, clear).unwrap();
    let fill = next(&sim, &mut ai);
    assert!(
        matches!(fill, Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),city:id,..}) if id==city)
    );
    sim.execute(C, fill).unwrap();
    let cmd = next(&sim, &mut ai);
    assert!(
        matches!(&cmd,Command::City(CityOrder::Purchase {currency:c6_sim::economy::Currency::Gold,city:id,item:ProductionItem::Unit(k)}) if *id==city && stock_rules().unit(*k).is_combat()),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(sim.state().cities().get(city).unwrap().queue[0].progress, 0);
}

#[test]
fn upgrade_uses_first_positive_tie_and_cannot_repeat_after_restoring() {
    let mut units = Vec::new();
    let (mut sim, _) = minor(|w, _| {
        units.push(spawn(w, C, UnitKind::Slinger, 11));
        units.push(spawn(w, C, UnitKind::Slinger, 12));
        w.grant_tech(C, TechKind::Archery);
        w.set_gold(C, 50_000);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let (kind, cost) = v.upgrade_quote(units[0]).unwrap();
    assert_eq!(kind, UnitKind::Archer);
    assert_eq!(cost, 1500);
    assert_eq!(v.upgrade_quote(units[1]), Some((kind, cost)));
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .upgrade_quote(units[0]),
        None
    );
    let mut driver = NpcDriver::new();
    let queue = next(&sim, &mut driver);
    assert!(matches!(
        queue,
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            ..
        })
    ));
    sim.execute(C, queue).unwrap();
    let cmd = next(&sim, &mut driver);
    assert_eq!(
        cmd,
        Command::Unit(UnitOrder::UpgradeUnit { unit: units[0] })
    );
    sim.execute(C, cmd).unwrap();
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(v.player().gold, 50_000 - cost);
    assert!(v.own_unit(units[0]).is_none());
    assert!(v.owned_units().any(|(_, u)| u.kind == kind));
    assert!(v.upgrade_quote(units[1]).is_some());
    let bytes = serde_json::to_vec(driver.state()).unwrap();
    let mut restored = NpcDriver::from_state(serde_json::from_slice(&bytes).unwrap());
    let after = next(&sim, &mut restored);
    assert_eq!(after, next(&sim, &mut driver));
    assert!(!matches!(
        after,
        Command::Unit(UnitOrder::UpgradeUnit { .. })
    ));
    sim.execute(C, after).unwrap();
}

#[test]
fn upgrade_cannot_draw_from_unrelated_accounts_even_with_full_treasury_price() {
    let (sim, _) = minor(|w, _| {
        spawn(w, C, UnitKind::Slinger, 11);
        w.grant_tech(C, TechKind::Archery);
        w.set_gold(C, 1500);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let unit = v
        .owned_units()
        .find(|(_, u)| u.kind == UnitKind::Slinger)
        .unwrap()
        .0;
    assert_eq!(v.upgrade_quote(unit), Some((UnitKind::Archer, 1500)));
    assert!(!matches!(
        next(&sim, &mut NpcDriver::new()),
        Command::Unit(UnitOrder::UpgradeUnit { .. })
    ));
}

#[test]
fn specialty_preserves_the_farm_when_an_open_site_is_available() {
    let (sim, city) = minor(|w, city| {
        let plots: Vec<_> = w.state().board().geometry().city_plots(plot(11)).collect();
        for p in plots {
            if w.state().board().owner(p).is_none() {
                w.claim_plot_for_city(city, p);
            }
        }
        spawn(w, C, UnitKind::Builder, 11);
        w.set_improvement(plot(12), c6_core::ImprovementKind::Farm);
        w.set_city_state_identity(
            C,
            CityState::ALL
                .into_iter()
                .find(|s| s.category() == CityStateCategory::Scientific),
        );
        w.grant_tech(C, TechKind::Writing);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.district_site_valid(city, DistrictKind::Campus, plot(12)));
    assert_eq!(
        v.district_site_housing(DistrictKind::Aqueduct, plot(12)),
        Some(2)
    );
    assert_eq!(
        v.district_site_housing(DistrictKind::Bath, plot(12)),
        Some(4)
    );
    assert!(!v.district_site_valid(city, DistrictKind::Campus, plot(11)));
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .district_site_valid(city, DistrictKind::Campus, plot(12))
    );
    let (mut sim, mut driver) = submitted(&sim, C);
    let cmd = next(&sim, &mut driver);
    assert!(
        matches!(&cmd,Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),item:ProductionItem::District{kind,plot:p},..}) if *kind==DistrictKind::Campus&&*p!=plot(12)),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn minor_threat_cancels_development_from_tail_preserving_military_builds() {
    let (mut sim, city) = minor(|w, city| {
        w.set_met(C, A);
        w.set_war(C, A, true);
        spawn(w, A, UnitKind::Knight, 12);
        w.damage_city_hp(city, 20);
        for k in [UnitKind::Builder, UnitKind::Warrior] {
            w.append_city_order(
                city,
                c6_sim::state::ProductionOrder {
                    item: ProductionItem::Unit(k),
                    cost: 5000,
                    progress: 0,
                    fraction: 0,
                },
            );
        }
    });
    let mut ai = NpcDriver::new();
    for index in [1, 0] {
        let command = next(&sim, &mut ai);
        assert_eq!(
            command,
            Command::City(CityOrder::CancelProduction { city, index })
        );
        sim.execute(C, command).unwrap();
    }
    let order = next(&sim, &mut ai);
    assert!(
        matches!(order,Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),item:ProductionItem::Unit(k),..})if stock_rules().unit(k).is_combat()),
        "{order:?}"
    );
    sim.execute(C, order).unwrap();
    assert!(!matches!(
        next(&sim, &mut ai),
        Command::City(CityOrder::CancelProduction { .. })
    ));
}

#[test]
fn minor_and_free_cities_cannot_buy_visible_neutral_resource_plots() {
    for kind in [PlayerKind::CityState, PlayerKind::FreeCities] {
        let (mut sim, city) = scenario(&[PlayerKind::Major, PlayerKind::Major, kind], |w| {
            found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 11);
            w.set_active_player(C);
            w.set_gold(C, 100000);
            w.set_resource(plot(13), ResourceKind::Wheat);
            spawn(w, C, UnitKind::Warrior, 12);
            city
        });
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(view.is_visible(plot(13)));
        assert_eq!(
            view.is_visible(plot(13))
                .then(|| c6_sim::economy::plot_purchase_cost(sim.state(), C, city, plot(13)))
                .flatten(),
            None
        );
        assert!(
            sim.execute(
                C,
                Command::City(CityOrder::PurchasePlot {
                    city,
                    plot: plot(13)
                })
            )
            .is_err()
        );
        assert_eq!(sim.state().board().owner(plot(13)), None);
    }
}

#[test]
fn minor_deferred_campus_reserves_a_site_separate_from_worker_goal() {
    let (sim, city) = minor(|w, _| {
        spawn(w, C, UnitKind::Builder, 11);
        w.set_city_state_identity(
            C,
            CityState::ALL
                .into_iter()
                .find(|s| s.category() == CityStateCategory::Scientific),
        );
        w.grant_tech(C, TechKind::Pottery);
        w.set_current_tech(C, Some(TechKind::Writing));
        w.set_tech_progress(C, TechKind::Writing.index(), 4900);
    });
    let (_, mut ai) = submitted(&sim, C);
    let command = next(&sim, &mut ai);
    assert!(!matches!(
        command,
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            item: ProductionItem::District { .. },
            ..
        })
    ));
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let development = &ai.state().seats[C.index()].development;
    let goals = development.district_goals(&v);
    assert_eq!(goals.len(), 1);
    let (kind, site, _) = goals[0];
    assert_eq!(kind, DistrictKind::Campus);
    assert!(v.district_forecast_cost(city, kind, site).is_some());
    assert!(
        v.production_cost(city, ProductionItem::District { kind, plot: site })
            .is_none()
    );
    let workers = development.worker_goals(&v);
    assert_eq!(workers.len(), 1);
    assert_ne!(workers[0].1, site);
}

#[test]
fn economic_cursor_survives_interleaved_minor_purchases_refills_strikes_and_end_turn() {
    const D: PlayerId = PlayerId::new(3);
    let (mut sim, (capital, next_city, worker_city, invader)) = scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
            PlayerKind::CityState,
        ],
        |w| {
            found(w, A, 2);
            found(w, B, 22);
            let capital = found(w, C, 7);
            let next_city = found(w, C, 12);
            let worker_city = found(w, D, 17);
            w.set_met(C, A);
            w.set_war(C, A, true);
            let invader = spawn(w, A, UnitKind::Knight, 8);
            w.set_resource(plot(18), ResourceKind::Wheat);
            for city in [capital, next_city, worker_city] {
                w.clear_city_queue(city);
            }
            w.damage_city_hp(capital, 20);
            w.set_city_walls(capital, 100, 100);
            w.set_city_strikes(capital, 1);
            for k in [UnitKind::Builder, UnitKind::Warrior] {
                w.append_city_order(
                    capital,
                    c6_sim::state::ProductionOrder {
                        item: ProductionItem::Unit(k),
                        cost: 5000,
                        progress: 0,
                        fraction: 0,
                    },
                );
            }
            for (id, gold) in [(C, 16000), (D, 50000)] {
                w.set_current_tech(id, Some(TechKind::Rocketry));
                w.set_current_civic(id, Some(CivicKind::ForeignTrade));
                w.set_gold(id, gold);
            }
            w.set_active_player(C);
            (capital, next_city, worker_city, invader)
        },
    );
    let mut driver = NpcDriver::new();

    let mut choose = |sim: &Simulator, actor: PlayerId| {
        let v = PlayerView::from_simulator(sim, actor).unwrap();
        let mut cloned = driver.clone();
        let bytes = bincode::serialize(driver.state()).unwrap();
        let mut restored = NpcDriver::from_state(bincode::deserialize(&bytes).unwrap());
        let decision = driver.decide_from_view(&v);
        assert_eq!(decision, cloned.decide_from_view(&v));
        assert_eq!(decision, restored.decide_from_view(&v));
        assert_eq!(driver.state(), cloned.state());
        assert_eq!(driver.state(), restored.state());
        driver = restored;
        decision
    };
    let switch = |sim: &mut Simulator, actor| {
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_active_player(actor);
        *sim = Simulator::from_snapshot(state);
    };
    // Suspend the threatened city in RemoveAll, then interrupt the
    // peaceful city immediately after it queues its default build.
    let decision = choose(&sim, C);
    let command = decision.command().clone();
    assert_eq!(
        command,
        Command::City(CityOrder::CancelProduction {
            city: capital,
            index: 1
        })
    );
    sim.execute_decision(C, decision).unwrap();
    switch(&mut sim, D);
    let decision = choose(&sim, D);
    let command = decision.command().clone();
    assert!(
        matches!(command, Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),city,..}) if city==worker_city)
    );
    sim.execute_decision(D, decision).unwrap();
    let mut bought = false;
    let mut refilled = Vec::new();
    let mut cancelled = vec![(capital, 1)];
    let mut shot = false;
    let mut ended = Vec::new();
    for actor in [C, D] {
        switch(&mut sim, actor);
        for _ in 0..32 {
            let decision = choose(&sim, actor);
            let command = decision.command().clone();
            match &command {
                Command::City(CityOrder::CancelProduction { city, index }) => {
                    if *city == capital {
                        assert!(!shot)
                    } else {
                        assert_eq!(*index, 0);
                        assert!(bought);
                        assert_eq!(refilled, [capital, next_city]);
                    }
                    cancelled.push((*city, *index));
                }
                Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item,
                }) => {
                    assert!(actor != C || !shot);
                    if actor == D {
                        assert_ne!(*item, ProductionItem::Unit(UnitKind::Builder));
                    }
                    refilled.push(*city);
                }
                Command::City(CityOrder::Purchase {
                    currency: c6_sim::economy::Currency::Gold,
                    city,
                    item,
                }) => {
                    assert_eq!((actor, *city), (C, capital));
                    assert_eq!(refilled, [capital, next_city]);
                    assert!(!bought);
                    assert!(item.unit().is_some_and(|k| sim.rules().unit(k).is_combat()));
                    bought = true;
                }
                Command::Combat(CombatOrder::Strike(StrikeSite::City(city), target)) => {
                    assert_eq!(refilled, [capital, next_city]);
                    assert_eq!((*city, *target), (capital, invader));
                    assert!(!shot);
                    shot = true;
                }
                Command::EndTurn => {
                    ended.push(actor);
                    assert_eq!(choose(&sim, actor), Command::EndTurn.into());
                    break;
                }
                _ => {}
            }
            sim.execute_decision(actor, decision).unwrap();
        }
    }
    assert_eq!(
        cancelled,
        [(capital, 1), (capital, 0), (next_city, 0), (worker_city, 0)]
    );
    assert_eq!(refilled, [capital, next_city]);
    assert!(bought);
    assert!(shot);
    assert_eq!(ended, [C, D]);
}

#[test]
fn blocked_campus_first_requests_research_for_the_site_without_issuing_a_chop() {
    for resource in [false, true] {
        let (sim, city) = minor(|w, city| {
            for p in w.state().cities().get(city).unwrap().territory.clone() {
                if p != plot(11) && p != plot(12) {
                    w.set_terrain(p, Terrain::Mountain, false);
                }
            }
            if resource {
                w.set_resource(plot(12), ResourceKind::Cattle);
            } else {
                w.set_feature(plot(12), c6_rules::Feature::Woods);
            }
            w.set_terrain(plot(11), Terrain::Plains, true);
            w.set_city_state_identity(
                C,
                CityState::ALL
                    .into_iter()
                    .find(|s| s.category() == CityStateCategory::Scientific),
            );
            w.grant_tech(C, TechKind::Writing);
            w.grant_tech(C, TechKind::BronzeWorking);
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let item = ProductionItem::District {
            kind: DistrictKind::Campus,
            plot: plot(12),
        };
        assert!(
            v.district_forecast_cost(city, DistrictKind::Campus, plot(12))
                .is_some()
        );
        assert!(v.production_cost(city, item).is_none());
        let (_, mut ai) = submitted(&sim, C);
        let cmd = next(&sim, &mut ai);
        assert!(
            !matches!(cmd,Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),item:order,..}) if order==item)
        );
        let c = &ai.state().seats[C.index()].development;
        let goals = c.district_goals(&v);
        assert_eq!(goals.len(), 1);
        let tech = if resource {
            TechKind::AnimalHusbandry
        } else {
            TechKind::Mining
        };
        assert_eq!(
            c.clearance_goals(&v).collect::<Vec<_>>(),
            vec![(tech, goals[0].2)]
        );
    }
}

#[test]
fn discarded_idle_order_tries_once_per_city_in_each_visit_after_restore() {
    let (sim, first) = minor(|w, _| {
        w.set_resource(plot(12), ResourceKind::Wheat);
        let second = found(w, C, 16);
        w.clear_city_queue(second);
        w.set_resource(plot(17), ResourceKind::Wheat);
    });
    let mut driver = NpcDriver::new();
    assert!(
        matches!(next(&sim,&mut driver),Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),city,..}) if city==first)
    );
    // An immediate front rejection leaves the queue empty.
    let mut restored = NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(driver.state()).unwrap()).unwrap(),
    );
    let second = next(&sim, &mut restored);
    assert_eq!(second, next(&sim, &mut driver));
    assert!(
        matches!(second,Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),city,..}) if city!=first)
    );
    // CityBuild::DoTurn retries empty fronts once, in the same order.
    let last = sim.state().players().get(C).unwrap().cities[1];
    for city in [first, last] {
        let cmd = next(&sim, &mut restored);
        assert_eq!(cmd, next(&sim, &mut driver));
        assert!(
            matches!(cmd,Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),city:id,..}) if id==city)
        );
    }
    assert!(!matches!(
        next(&sim, &mut restored),
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            ..
        })
    ));
}

#[test]
fn city_state_planners_reserve_the_category_district_on_a_legal_site() {
    use CityStateCategory::*;
    let r = stock_rules();
    let choices = [
        (Scientific, DistrictKind::Campus),
        (Religious, DistrictKind::HolySite),
        (Trade, DistrictKind::CommercialHub),
        (Cultural, DistrictKind::TheaterSquare),
        (Militaristic, DistrictKind::Encampment),
        (Industrial, DistrictKind::IndustrialZone),
    ];
    for (category, expected) in choices {
        let (sim, city) = minor(|w, city| {
            spawn(w, C, UnitKind::Builder, 11);
            w.claim_plot_for_city(city, plot(13));
            w.set_terrain(plot(10), Terrain::Plains, true);
            w.set_city_worked_plots(city, vec![plot(10)]);
            w.set_city_state_identity(
                C,
                CityState::ALL
                    .into_iter()
                    .find(|k| k.category() == category),
            );
            {
                for (_, kind) in choices {
                    let d = r.district(kind);
                    if let Some(t) = d.prereq_tech {
                        w.grant_tech(C, t);
                    }
                    if let Some(c) = d.prereq_civic {
                        w.grant_civic(C, c);
                    }
                }
            }
        });
        let (_, mut ai) = submitted(&sim, C);
        let _ = next(&sim, &mut ai);
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let goals = ai.state().seats[C.index()].development.district_goals(&v);
        assert_eq!(goals.len(), 1, "{category:?}");
        let (kind, site, _) = goals[0];
        assert_eq!(kind, expected);
        assert!(v.district_forecast_cost(city, kind, site).is_some());
        assert_eq!(
            v.production_cost(city, ProductionItem::District { kind, plot: site })
                .is_some(),
            !v.district_expansion_site(site)
        );
        if category == Militaristic {
            assert!(v.distance(site, plot(11)) > 1);
        }
    }
}

#[test]
fn pillaged_district_repair_is_a_site_contract_and_resumes_after_a_checkpoint() {
    for (identity, should_repair) in [(CityState::Geneva, true), (CityState::Jerusalem, false)] {
        let (sim, city) = minor(|w, city| {
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind: DistrictKind::Campus,
                    plot: plot(12),
                },
            );
            let d = w.state().board().district(plot(12)).unwrap();
            w.set_district_pillaged(d, true);
            spawn(w, C, UnitKind::Builder, 11);
            w.set_city_state_identity(C, Some(identity));
            w.grant_tech(C, TechKind::Writing);
        });
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        let d = view.own_district_at(plot(12)).unwrap();
        let repair = ProductionItem::RepairDistrict(d.id);
        assert!(view.production_cost(city, repair).is_some());
        assert_eq!(
            view.income_and_production().1[0]
                .district_capacity()
                .available(),
            0
        );
        let (mut sim, mut driver) = submitted(&sim, C);
        let command = next(&sim, &mut driver);
        let requests = driver.state().seats[C.index()]
            .development
            .district_goals(&view);
        assert_eq!(
            requests
                .iter()
                .any(|&(kind, site, _)| kind == DistrictKind::Campus && site == plot(12)),
            should_repair
        );
        assert_eq!(
            command
                == Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item: repair
                }),
            should_repair,
            "{command:?}"
        );
        sim.execute(C, command).unwrap();
        let bytes = bincode::serialize(driver.state()).unwrap();
        let mut cold = NpcDriver::from_state(bincode::deserialize(&bytes).unwrap());
        let copy = Simulator::from_snapshot(sim.snapshot());
        let resumed = next(&copy, &mut cold);
        assert_eq!(resumed, next(&sim, &mut driver));
        assert_eq!(cold.state(), driver.state());
    }
}

#[test]
fn disband_checks_ownership_damage_prophet_levy_and_only_removes_the_issuer() {
    let (mut sim, (guard, partner, prohibited)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 3);
            found(w, B, 20);
            found(w, C, 13);
            let guard = spawn(w, A, UnitKind::Archer, 4);
            let partner = spawn(w, A, UnitKind::Builder, 4);
            w.link_escort(guard, partner);
            w.set_unit_movement(guard, MovementPoints::ZERO);
            let wounded = spawn(w, A, UnitKind::Warrior, 6);
            w.set_unit_hp(wounded, 99);
            let prophet = spawn(w, A, UnitKind::GreatProphet, 7);
            let foreign = spawn(w, B, UnitKind::Scout, 19);
            let levy = spawn(w, A, UnitKind::Scout, 12);
            w.add_levy(c6_sim::state::diplomacy::Levy {
                counter_active: true,
                commander: A,
                city_state: C,
                units: vec![levy],
                expires: 20,
            });
            (guard, partner, [wounded, prophet, foreign, levy])
        },
    );
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    for unit in prohibited {
        assert!(!v.can_delete(unit));
        assert!(
            sim.validate(A, &Command::Unit(UnitOrder::Delete { unit }))
                .is_err()
        );
    }
    assert!(v.can_delete(guard));
    sim.execute(A, Command::Unit(UnitOrder::Delete { unit: guard }))
        .unwrap();

    assert!(sim.state().units().get(guard).is_none());
    assert!(sim.state().units().get(partner).unwrap().escort.is_none());
}

#[test]
fn disband_maintenance_uses_roster_ties_and_stops_on_a_damaged_winner() {
    for wounded in [false, true] {
        let mut guards = Vec::new();
        let (sim, _) = minor(|w, _| {
            w.set_gold(C, 300);
            for x in [14, 11, 12] {
                guards.push(spawn(w, C, UnitKind::Archer, x));
            }
            if wounded {
                w.set_unit_hp(guards[1], 99);
            }
        });
        let mut driver = NpcDriver::new();
        let _ = next(&sim, &mut driver);
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_turn(2);
        w.set_gold(C, 100);
        let mut sim = Simulator::from_snapshot(s);
        let cmd = next(&sim, &mut driver);
        if wounded {
            assert!(!matches!(cmd, Command::Unit(UnitOrder::Delete { .. })));
            continue;
        }
        assert_eq!(cmd, Command::Unit(UnitOrder::Delete { unit: guards[1] }));
        sim.execute(C, cmd).unwrap();
        let mut resumed = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(driver.state()).unwrap()).unwrap(),
        );
        let second = next(&sim, &mut resumed);
        assert_eq!(second, Command::Unit(UnitOrder::Delete { unit: guards[2] }));
        sim.execute(C, second).unwrap();
        assert!(!matches!(
            next(&sim, &mut resumed),
            Command::Unit(UnitOrder::Delete { .. })
        ));
    }
}

#[test]
fn new_research_triggers_upgrade_tree_after_normal_military_opportunity() {
    for gold in [0, 50_000] {
        let mut ids = Vec::new();
        let (sim, _) = minor(|w, _| {
            for x in [11, 12] {
                ids.push(spawn(w, C, UnitKind::Slinger, x));
            }
        });
        let mut driver = NpcDriver::new();
        let _ = next(&sim, &mut driver);
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        // Exercise the refit trigger after the two founding turns.
        w.set_turn(3);
        w.grant_tech(C, TechKind::Archery);
        w.set_gold(C, gold);

        let mut sim = Simulator::from_snapshot(s);
        let order = next(&sim, &mut driver);
        assert!(matches!(
            order,
            Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                ..
            })
        ));
        sim.execute(C, order).unwrap();
        for unit in ids {
            let cmd = next(&sim, &mut driver);
            assert_eq!(
                cmd,
                Command::Unit(if gold == 0 {
                    UnitOrder::Delete { unit }
                } else {
                    UnitOrder::UpgradeUnit { unit }
                })
            );
            sim.execute(C, cmd).unwrap();
            driver = NpcDriver::from_state(
                serde_json::from_slice(&serde_json::to_vec(driver.state()).unwrap()).unwrap(),
            );
        }
    }
}

#[test]
fn losing_the_reviewed_capital_does_not_skip_or_cancel_the_successor() {
    let mut second = CityId::NONE;
    let (mut sim, city) = minor(|w, city| {
        second = found(w, C, 16);
        w.clear_city_queue(second);
        w.set_met(C, A);
        w.set_war(C, A, true);
        spawn(w, A, UnitKind::Knight, 10);
        w.damage_city_hp(city, 20);
        for k in [UnitKind::Builder, UnitKind::Warrior] {
            w.append_city_order(
                city,
                c6_sim::state::ProductionOrder {
                    item: ProductionItem::Unit(k),
                    cost: 5000,
                    progress: 0,
                    fraction: 0,
                },
            );
        }
    });
    let mut ai = NpcDriver::new();
    let command = next(&sim, &mut ai);
    assert_eq!(
        command,
        Command::City(CityOrder::CancelProduction { city, index: 1 })
    );
    sim.execute(C, command).unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.transfer_city(city, A);
    c6_sim::visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(s);
    let mut cold = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let cmd = next(&sim, &mut cold);
    assert_eq!(cmd, next(&sim, &mut ai));
    assert!(
        matches!(cmd,Command::City(CityOrder::Produce {placement: c6_sim::state::QueuePlacement::Replace(0),city:id,..}) if id==second),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn military_upgrade_selects_before_the_command_checks_remaining_movement() {
    let mut ready = UnitId::NONE;
    let (mut sim, _) = minor(|w, _| {
        let spent = spawn(w, C, UnitKind::Slinger, 11);
        ready = spawn(w, C, UnitKind::Slinger, 12);
        w.set_unit_movement(spent, c6_core::MovementPoints::ZERO);
        w.grant_tech(C, TechKind::Archery);
        w.set_gold(C, 50_000);
    });
    let mut driver = NpcDriver::new();
    let order = next(&sim, &mut driver);
    assert!(matches!(
        order,
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            ..
        })
    ));
    sim.execute(C, order).unwrap();
    let mut copy = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
    );
    assert!(
        PlayerView::from_simulator(&sim, C)
            .unwrap()
            .upgrade_quote(ready)
            .is_some()
    );
    let command = next(&sim, &mut driver);
    assert_eq!(command, next(&sim, &mut copy));
    assert_eq!(driver.state(), copy.state());
    assert!(!matches!(
        command,
        Command::Unit(UnitOrder::UpgradeUnit { .. })
    ));
    sim.execute(C, command).unwrap();
}

#[test]
fn accepted_purchase_crosses_the_maintenance_threshold_by_one_tick() {
    use c6_sim::state::income::{CENT, TICK};
    let (sim, city) = minor(|w, _| {
        w.set_resource(plot(12), ResourceKind::Wheat);
        w.set_gold(C, 32_000);
    });
    let (prior, ai) = submitted(&sim, C);
    let Command::City(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Gold,
        item,
        ..
    }) = next(&prior, &mut ai.clone())
    else {
        panic!("expected the accepted combat unit request")
    };
    let price = PlayerView::from_simulator(&prior, C)
        .unwrap()
        .purchase_cost(city, item, c6_sim::economy::Currency::Gold)
        .unwrap();
    // B - price = 3 * (320 - B). The purchase leaves too little
    // for the later worker request, even with the reserve.
    let boundary = (3 * 32_000 + price) * CENT / 4;
    for offset in [0, TICK] {
        let mut s = prior.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_gold_precise(C, boundary - offset);
        let archer = spawn(&mut w, C, UnitKind::Archer, 12);
        let mut sim = Simulator::from_snapshot(s);
        let mut driver = ai.clone();
        let first = next(&sim, &mut driver);
        assert_eq!(
            first,
            Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                city,
                item
            })
        );
        sim.execute(C, first).unwrap();
        let mut restored = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
        );
        let cmd = next(&sim, &mut driver);
        assert_eq!(cmd, next(&sim, &mut restored));
        assert_eq!(driver.state(), restored.state());
        assert_eq!(
            cmd == Command::Unit(UnitOrder::Delete { unit: archer }),
            offset == TICK
        );
        sim.execute(C, cmd).unwrap();
    }
}
