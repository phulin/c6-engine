use super::*;
use c6_ai::NpcDriver;
use c6_rules::{CityState, CityStateCategory};
use c6_state::ProductionItem;

fn minor(setup: impl FnOnce(&mut WorldMut<'_>, CityId)) -> (Simulator, CityId) {
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let (_, i) = stock_rules();
            found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 11);
            w.edit_city(city, |c| c.queue.clear());
            {
                let mut p = w.player_mut(C).unwrap();
                p.set_current_tech(Some(i.rocketry));
                p.set_current_civic(Some(i.c_foreign_trade));
                p.set_gold(0);
            }
            w.set_active_player(C);
            setup(w, city);
            city
        },
    )
}

fn next(sim: &Simulator, driver: &mut NpcDriver) -> Command {
    driver.choose_command(
        &PlayerView::from_simulator(sim, C).unwrap(),
        &mut c6_core::Rng::from_seed(235),
    )
}
// Let CityBuild submit the development trees. At the next activation
// simulate a completed default build, preserving the observed sites.
fn submitted(sim: &Simulator, actor: PlayerId) -> (Simulator, NpcDriver) {
    let mut prior = Simulator::from_snapshot(sim.snapshot());
    let mut ai = NpcDriver::new();
    for _ in 0..16 {
        let cmd = ai.choose_command(
            &PlayerView::from_simulator(&prior, actor).unwrap(),
            &mut c6_core::Rng::from_seed(235),
        );
        match cmd {
            Command::City(CityOrder::SetProduction { .. } | CityOrder::SetCitizenFocus { .. }) => {
                prior.execute(actor, cmd).unwrap();
            }
            Command::City(CityOrder::PurchaseGold { .. }) => {
                panic!("new contracts are not available to Economic")
            }
            _ => break,
        }
    }
    let mut s = sim.snapshot();
    s.world_mut(&mut DeltaLog::new())
        .set_turn(sim.state().turn() + 1);
    (
        Simulator::from_snapshot(s).with_runtime_verification(true),
        ai,
    )
}

#[test]
fn worker_contract_uses_an_open_task_or_existing_builder_and_survives_checkpoint() {
    let (_, i) = stock_rules();
    for rich in [false, true] {
        let (sim, city) = minor(|w, _| {
            w.set_resource(plot(12), i.wheat);
            if rich {
                w.player_mut(C).unwrap().set_gold(100000);
            }
        });
        let (mut sim, mut driver) = submitted(&sim, C);
        let item = ProductionItem::Unit(i.builder);
        let expected = if rich {
            CityOrder::PurchaseGold { city, item }
        } else {
            CityOrder::SetProduction { city, item }
        };
        // Equal priorities preserve submission order. The Build City
        // Building request precedes the improvement's builder request.
        if rich {
            let first = next(&sim, &mut driver);
            assert!(
                matches!(first, Command::City(CityOrder::PurchaseGold {city:id, item:ProductionItem::Unit(k)}) if id==city && sim.rules().unit(k).is_combat())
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
            !matches!(after, Command::City(CityOrder::SetProduction{item:k,..}|CityOrder::PurchaseGold{item:k,..}) if k==item)
        );
        sim.execute(C, after).unwrap();
    }
}

#[test]
fn scientific_minor_builds_its_own_specialty_and_skips_other_categories() {
    let (_, i) = stock_rules();
    let (sim, city) = minor(|w, _| {
        spawn(w, C, i.builder, 11);
        let mut p = w.player_mut(C).unwrap();
        p.set_city_state(
            CityState::ALL
                .into_iter()
                .find(|s| s.category() == CityStateCategory::Scientific),
        );
        p.insert_tech(i.writing);
        p.insert_tech(i.bronze_working);
    });
    let (mut sim, mut driver) = submitted(&sim, C);
    let cmd = next(&sim, &mut driver);
    assert!(
        matches!(&cmd,Command::City(CityOrder::SetProduction{city:id,item:ProductionItem::District{kind,..}}) if *id==city && *kind==i.campus),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}
#[test]
fn visible_attack_spends_from_full_balance_without_an_empty_queue() {
    let (_, i) = stock_rules();
    let (mut sim, city) = minor(|w, city| {
        w.set_met(C, A);
        w.set_war(C, A, true);
        spawn(w, A, i.knight, 12);
        w.edit_city(city, |c| {
            c.hp -= 20;
            c.queue.push(c6_state::ProductionOrder {
                item: ProductionItem::Building(i.monument),
                cost: 6000,
                progress: 200,
                fraction: 0,
            });
        });
        w.player_mut(C).unwrap().set_gold(16000);
    });
    let mut ai = NpcDriver::new();
    let clear = next(&sim, &mut ai);
    assert_eq!(
        clear,
        Command::City(CityOrder::CancelProduction { city, index: 0 })
    );
    sim.execute(C, clear).unwrap();
    let fill = next(&sim, &mut ai);
    assert!(matches!(fill, Command::City(CityOrder::SetProduction {city:id,..}) if id==city));
    sim.execute(C, fill).unwrap();
    let cmd = next(&sim, &mut ai);
    assert!(
        matches!(&cmd,Command::City(CityOrder::PurchaseGold{city:id,item:ProductionItem::Unit(k)}) if *id==city && stock_rules().0.unit(*k).is_combat()),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(sim.state().cities().get(city).unwrap().queue[0].progress, 0);
}

#[test]
fn upgrade_uses_first_positive_tie_and_cannot_repeat_after_restoring() {
    let (_, i) = stock_rules();
    let mut units = Vec::new();
    let (mut sim, _) = minor(|w, _| {
        units.push(spawn(w, C, i.slinger, 11));
        units.push(spawn(w, C, i.slinger, 12));
        let mut p = w.player_mut(C).unwrap();
        p.insert_tech(i.archery);
        p.set_gold(50_000);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let (kind, cost) = v.upgrade_quote(units[0]).unwrap();
    assert_eq!(kind, i.archer);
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
        Command::City(CityOrder::SetProduction { .. })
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
    assert!(v.can_upgrade_unit(units[1]));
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
    let (_, i) = stock_rules();
    let (sim, _) = minor(|w, _| {
        spawn(w, C, i.slinger, 11);
        let mut p = w.player_mut(C).unwrap();
        p.insert_tech(i.archery);
        p.set_gold(1500);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let unit = v
        .owned_units()
        .find(|(_, u)| u.kind == i.slinger)
        .unwrap()
        .0;
    assert_eq!(v.upgrade_quote(unit), Some((i.archer, 1500)));
    assert!(!matches!(
        next(&sim, &mut NpcDriver::new()),
        Command::Unit(UnitOrder::UpgradeUnit { .. })
    ));
}

#[test]
fn specialty_preserves_the_farm_when_an_open_site_is_available() {
    let (_, i) = stock_rules();
    let (sim, city) = minor(|w, _| {
        spawn(w, C, i.builder, 11);
        w.set_improvement(plot(12), i.farm);
        let mut p = w.player_mut(C).unwrap();
        p.set_city_state(
            CityState::ALL
                .into_iter()
                .find(|s| s.category() == CityStateCategory::Scientific),
        );
        p.insert_tech(i.writing);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.district_site_valid(city, i.campus, plot(12)));
    assert!(!v.district_site_valid(city, i.campus, plot(11)));
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .district_site_valid(city, i.campus, plot(12))
    );
    let (mut sim, mut driver) = submitted(&sim, C);
    let cmd = next(&sim, &mut driver);
    assert!(
        matches!(&cmd,Command::City(CityOrder::SetProduction{item:ProductionItem::District{kind,plot:p},..}) if *kind==i.campus&&*p!=plot(12)),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn minor_threat_cancels_development_from_tail_preserving_military_builds() {
    let i = stock_rules().1;
    let (mut sim, city) = minor(|w, city| {
        w.set_met(C, A);
        w.set_war(C, A, true);
        spawn(w, A, i.knight, 12);
        w.edit_city(city, |c| {
            c.hp -= 20;
            for k in [i.builder, i.warrior] {
                c.queue.push(c6_state::ProductionOrder {
                    item: ProductionItem::Unit(k),
                    cost: 5000,
                    progress: 0,
                    fraction: 0,
                });
            }
        });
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
        matches!(order,Command::City(CityOrder::SetProduction{item:ProductionItem::Unit(k),..})if stock_rules().0.unit(k).is_combat()),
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
            w.player_mut(C).unwrap().set_gold(100000);
            w.set_resource(plot(13), stock_rules().1.wheat);
            spawn(w, C, stock_rules().1.warrior, 12);
            city
        });
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(view.is_visible(plot(13)));
        assert_eq!(view.plot_purchase_cost(city, plot(13)), None);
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
    let (_, i) = stock_rules();
    let (sim, city) = minor(|w, _| {
        spawn(w, C, i.builder, 11);
        let mut p = w.player_mut(C).unwrap();
        p.set_city_state(
            CityState::ALL
                .into_iter()
                .find(|s| s.category() == CityStateCategory::Scientific),
        );
        p.insert_tech(i.pottery);
        p.set_current_tech(Some(i.writing));
        p.tech_progress_mut()[i.writing.index()] = 4900;
    });
    let (_, mut ai) = submitted(&sim, C);
    let command = next(&sim, &mut ai);
    assert!(!matches!(
        command,
        Command::City(CityOrder::SetProduction {
            item: ProductionItem::District { .. },
            ..
        })
    ));
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let development = &ai.state().seats[C.index()].development;
    let goals = development.district_goals(&v);
    assert_eq!(goals.len(), 1);
    let (kind, site, _) = goals[0];
    assert_eq!(kind, i.campus);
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
    let (_, i) = stock_rules();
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
            let invader = spawn(w, A, i.knight, 8);
            w.set_resource(plot(18), i.wheat);
            for city in [capital, next_city, worker_city] {
                w.edit_city(city, |c| c.queue.clear());
            }
            w.edit_city(capital, |c| {
                c.hp -= 20;
                c.strikes_remaining = 1;
                c.outer_hp = 100;
                c.outer_max_hp = 100;
                for k in [i.builder, i.warrior] {
                    c.queue.push(c6_state::ProductionOrder {
                        item: ProductionItem::Unit(k),
                        cost: 5000,
                        progress: 0,
                        fraction: 0,
                    });
                }
            });
            for (id, gold) in [(C, 16000), (D, 50000)] {
                let mut p = w.player_mut(id).unwrap();
                p.set_current_tech(Some(i.rocketry));
                p.set_current_civic(Some(i.c_foreign_trade));
                p.set_gold(gold);
            }
            w.set_active_player(C);
            (capital, next_city, worker_city, invader)
        },
    );
    let mut driver = NpcDriver::new();
    let mut rng = c6_core::Rng::from_seed(235);
    let mut choose = |sim: &Simulator, actor: PlayerId| {
        let v = PlayerView::from_simulator(sim, actor).unwrap();
        let mut cloned = driver.clone();
        let bytes = bincode::serialize(driver.state()).unwrap();
        let mut restored = NpcDriver::from_state(bincode::deserialize(&bytes).unwrap());
        let (mut clone_rng, mut restored_rng) = (rng, rng);
        let command = driver.choose_command(&v, &mut rng);
        assert_eq!(command, cloned.choose_command(&v, &mut clone_rng));
        assert_eq!(command, restored.choose_command(&v, &mut restored_rng));
        assert_eq!(driver.state(), cloned.state());
        assert_eq!(driver.state(), restored.state());
        assert_eq!(rng, clone_rng);
        assert_eq!(rng, restored_rng);
        driver = restored;
        command
    };
    let switch = |sim: &mut Simulator, actor| {
        let mut state = sim.snapshot();
        state
            .world_mut(&mut DeltaLog::new())
            .set_active_player(actor);
        *sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    };
    // Suspend the threatened city in RemoveAll, then interrupt the
    // peaceful city immediately after it queues its default build.
    let command = choose(&sim, C);
    assert_eq!(
        command,
        Command::City(CityOrder::CancelProduction {
            city: capital,
            index: 1
        })
    );
    sim.execute(C, command).unwrap();
    switch(&mut sim, D);
    let command = choose(&sim, D);
    assert!(
        matches!(command, Command::City(CityOrder::SetProduction {city,..}) if city==worker_city)
    );
    sim.execute(D, command).unwrap();
    let mut bought = false;
    let mut refilled = Vec::new();
    let mut cancelled = vec![(capital, 1)];
    let mut shot = false;
    let mut ended = Vec::new();
    for actor in [C, D] {
        switch(&mut sim, actor);
        for _ in 0..32 {
            let command = choose(&sim, actor);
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
                Command::City(CityOrder::SetProduction { city, item }) => {
                    assert!(actor != C || !shot);
                    if actor == D {
                        assert_ne!(*item, ProductionItem::Unit(i.builder));
                    }
                    refilled.push(*city);
                }
                Command::City(CityOrder::PurchaseGold { city, item }) => {
                    assert_eq!((actor, *city), (C, capital));
                    assert_eq!(refilled, [capital, next_city]);
                    assert!(!bought);
                    assert!(item.unit().is_some_and(|k| sim.rules().unit(k).is_combat()));
                    bought = true;
                }
                Command::Combat(CombatOrder::CityStrike { city, target }) => {
                    assert_eq!(refilled, [capital, next_city]);
                    assert_eq!((*city, *target), (capital, invader));
                    assert!(!shot);
                    shot = true;
                }
                Command::EndTurn => {
                    ended.push(actor);
                    assert_eq!(choose(&sim, actor), Command::EndTurn);
                    break;
                }
                _ => {}
            }
            sim.execute(actor, command).unwrap();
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
    let (_, i) = stock_rules();
    for resource in [false, true] {
        let (sim, city) = minor(|w, city| {
            for p in w.state().cities().get(city).unwrap().territory.clone() {
                if p != plot(11) && p != plot(12) {
                    w.set_terrain(p, Terrain::Mountain, false);
                }
            }
            if resource {
                w.set_resource(plot(12), i.cattle);
            } else {
                w.set_feature(plot(12), c6_rules::Feature::Woods);
            }
            w.set_terrain(plot(11), Terrain::Plains, true);
            let mut p = w.player_mut(C).unwrap();
            p.set_city_state(
                CityState::ALL
                    .into_iter()
                    .find(|s| s.category() == CityStateCategory::Scientific),
            );
            p.insert_tech(i.writing);
            p.insert_tech(i.bronze_working);
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let item = ProductionItem::District {
            kind: i.campus,
            plot: plot(12),
        };
        assert!(v.district_forecast_cost(city, i.campus, plot(12)).is_some());
        assert!(v.production_cost(city, item).is_none());
        let (_, mut ai) = submitted(&sim, C);
        let cmd = next(&sim, &mut ai);
        assert!(
            !matches!(cmd,Command::City(CityOrder::SetProduction{item:order,..}) if order==item)
        );
        let c = &ai.state().seats[C.index()].development;
        let goals = c.district_goals(&v);
        assert_eq!(goals.len(), 1);
        let tech = if resource {
            i.animal_husbandry
        } else {
            i.mining
        };
        assert_eq!(
            c.clearance_goals(&v).collect::<Vec<_>>(),
            vec![(tech, goals[0].2)]
        );
    }
}

#[test]
fn discarded_idle_order_tries_once_per_city_in_each_visit_after_restore() {
    let (_, i) = stock_rules();
    let (sim, first) = minor(|w, _| {
        w.set_resource(plot(12), i.wheat);
        let second = found(w, C, 16);
        w.edit_city(second, |c| c.queue.clear());
        w.set_resource(plot(17), i.wheat);
    });
    let mut driver = NpcDriver::new();
    assert!(
        matches!(next(&sim,&mut driver),Command::City(CityOrder::SetProduction {city,..}) if city==first)
    );
    // An immediate front rejection leaves the queue empty.
    let mut restored = NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(driver.state()).unwrap()).unwrap(),
    );
    let second = next(&sim, &mut restored);
    assert_eq!(second, next(&sim, &mut driver));
    assert!(matches!(second,Command::City(CityOrder::SetProduction {city,..}) if city!=first));
    // CityBuild::DoTurn retries empty fronts once, in the same order.
    let last = sim.state().players().get(C).unwrap().cities[1];
    for city in [first, last] {
        let cmd = next(&sim, &mut restored);
        assert_eq!(cmd, next(&sim, &mut driver));
        assert!(matches!(cmd,Command::City(CityOrder::SetProduction {city:id,..}) if id==city));
    }
    assert!(!matches!(
        next(&sim, &mut restored),
        Command::City(CityOrder::SetProduction { .. })
    ));
}

#[test]
fn city_state_planners_reserve_the_category_district_on_a_legal_site() {
    use CityStateCategory::*;
    let (r, i) = stock_rules();
    let choices = [
        (Scientific, i.campus),
        (Religious, i.holy_site),
        (Trade, i.commercial_hub),
        (Cultural, i.theater_square),
        (Militaristic, i.encampment),
        (Industrial, i.industrial_zone),
    ];
    for (category, expected) in choices {
        let (sim, city) = minor(|w, city| {
            spawn(w, C, i.builder, 11);
            w.claim_plot_for_city(city, plot(13));
            w.set_terrain(plot(10), Terrain::Plains, true);
            w.edit_city(city, |c| c.worked_plots = vec![plot(10)]);
            let mut p = w.player_mut(C).unwrap();
            p.set_city_state(
                CityState::ALL
                    .into_iter()
                    .find(|k| k.category() == category),
            );
            for (_, kind) in choices {
                let d = r.district(kind);
                if let Some(t) = d.prereq_tech {
                    p.insert_tech(t);
                }
                if let Some(c) = d.prereq_civic {
                    p.insert_civic(c);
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
        assert!(
            v.production_cost(city, ProductionItem::District { kind, plot: site })
                .is_some()
        );
        if category == Militaristic {
            assert!(v.distance(site, plot(11)) > 1);
        }
    }
}

#[test]
fn pillaged_district_repair_is_a_site_contract_and_resumes_after_a_checkpoint() {
    let (r, i) = stock_rules();
    for (identity, should_repair) in [(CityState::Geneva, true), (CityState::Jerusalem, false)] {
        let (sim, city) = minor(|w, city| {
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind: i.campus,
                    plot: plot(12),
                },
            );
            let d = w.state().board().district(plot(12)).unwrap();
            w.edit_district(d, |d| d.pillaged = true);
            spawn(w, C, i.builder, 11);
            let mut p = w.player_mut(C).unwrap();
            p.set_city_state(Some(identity));
            p.insert_tech(i.writing);
        });
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        let d = view.own_district_at(plot(12)).unwrap();
        let repair = ProductionItem::RepairDistrict(d.id);
        assert!(view.production_cost(city, repair).is_some());
        assert_eq!(
            view.research_and_production().1[0]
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
                .any(|&(kind, site, _)| kind == i.campus && site == plot(12)),
            should_repair
        );
        assert_eq!(
            command == Command::City(CityOrder::SetProduction { city, item: repair }),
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
    let i = stock_rules().1;
    let (mut sim, (guard, partner, prohibited)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 3);
            found(w, B, 20);
            found(w, C, 13);
            let guard = spawn(w, A, i.archer, 4);
            let partner = spawn(w, A, i.builder, 4);
            w.link_escort(guard, partner);
            w.edit_unit(guard, |u| u.movement = MovementPoints::ZERO);
            let wounded = spawn(w, A, i.warrior, 6);
            w.edit_unit(wounded, |u| u.hp = 99);
            let prophet = spawn(w, A, i.great_prophet, 7);
            let foreign = spawn(w, B, i.scout, 19);
            let levy = spawn(w, A, i.scout, 12);
            w.add_levy(c6_state::diplomacy::Levy {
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
    let report = sim
        .execute(A, Command::Unit(UnitOrder::Delete { unit: guard }))
        .unwrap();
    assert!(
        report.events.iter().any(
            |e| matches!(e,GameEvent::UnitDisbanded{unit,player} if *unit==guard && *player==A)
        )
    );
    assert!(sim.state().units().get(guard).is_none());
    assert!(sim.state().units().get(partner).unwrap().escort.is_none());
}

#[test]
fn disband_maintenance_uses_roster_ties_and_stops_on_a_damaged_winner() {
    let i = stock_rules().1;
    for wounded in [false, true] {
        let mut guards = Vec::new();
        let (sim, _) = minor(|w, _| {
            w.player_mut(C).unwrap().set_gold(300);
            for x in [14, 11, 12] {
                guards.push(spawn(w, C, i.archer, x));
            }
            if wounded {
                w.edit_unit(guards[1], |u| u.hp = 99);
            }
        });
        let mut driver = NpcDriver::new();
        let _ = next(&sim, &mut driver);
        let mut s = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.set_turn(2);
        w.player_mut(C).unwrap().set_gold(100);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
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
    let i = stock_rules().1;
    for gold in [0, 50_000] {
        let mut ids = Vec::new();
        let (sim, _) = minor(|w, _| {
            for x in [11, 12] {
                ids.push(spawn(w, C, i.slinger, x));
            }
        });
        let mut driver = NpcDriver::new();
        let _ = next(&sim, &mut driver);
        let mut s = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        // Exercise the refit trigger after the two founding turns.
        w.set_turn(3);
        let mut p = w.player_mut(C).unwrap();
        p.insert_tech(i.archery);
        p.set_gold(gold);
        drop(p);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        let order = next(&sim, &mut driver);
        assert!(matches!(
            order,
            Command::City(CityOrder::SetProduction { .. })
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
    let i = stock_rules().1;
    let mut second = CityId::NONE;
    let (mut sim, city) = minor(|w, city| {
        second = found(w, C, 16);
        w.edit_city(second, |c| c.queue.clear());
        w.set_met(C, A);
        w.set_war(C, A, true);
        spawn(w, A, i.knight, 10);
        w.edit_city(city, |c| {
            c.hp -= 20;
            for k in [i.builder, i.warrior] {
                c.queue.push(c6_state::ProductionOrder {
                    item: ProductionItem::Unit(k),
                    cost: 5000,
                    progress: 0,
                    fraction: 0,
                });
            }
        });
    });
    let mut ai = NpcDriver::new();
    let command = next(&sim, &mut ai);
    assert_eq!(
        command,
        Command::City(CityOrder::CancelProduction { city, index: 1 })
    );
    sim.execute(C, command).unwrap();
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.transfer_city(city, A);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let mut cold = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let cmd = next(&sim, &mut cold);
    assert_eq!(cmd, next(&sim, &mut ai));
    assert!(
        matches!(cmd,Command::City(CityOrder::SetProduction{city:id,..}) if id==second),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn military_upgrade_selects_before_the_command_checks_remaining_movement() {
    let (_, i) = stock_rules();
    let mut ready = UnitId::NONE;
    let (mut sim, _) = minor(|w, _| {
        let spent = spawn(w, C, i.slinger, 11);
        ready = spawn(w, C, i.slinger, 12);
        w.edit_unit(spent, |u| u.movement = c6_core::MovementPoints::ZERO);
        let mut p = w.player_mut(C).unwrap();
        p.insert_tech(i.archery);
        p.set_gold(50_000);
    });
    let mut driver = NpcDriver::new();
    let order = next(&sim, &mut driver);
    assert!(matches!(
        order,
        Command::City(CityOrder::SetProduction { .. })
    ));
    sim.execute(C, order).unwrap();
    let mut copy = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
    );
    assert!(
        PlayerView::from_simulator(&sim, C)
            .unwrap()
            .can_upgrade_unit(ready)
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
    use c6_state::income::{CENT, TICK};
    let (_, i) = stock_rules();
    let (sim, city) = minor(|w, _| {
        w.set_resource(plot(12), i.wheat);
        w.player_mut(C).unwrap().set_gold(32_000);
    });
    let (prior, ai) = submitted(&sim, C);
    let Command::City(CityOrder::PurchaseGold { item, .. }) = next(&prior, &mut ai.clone()) else {
        panic!("expected the accepted combat unit request")
    };
    let price = PlayerView::from_simulator(&prior, C)
        .unwrap()
        .gold_purchase_cost(city, item)
        .unwrap();
    // B - price = 3 * (320 - B). The purchase leaves too little
    // for the later worker request, even with the reserve.
    let boundary = (3 * 32_000 + price) * CENT / 4;
    for offset in [0, TICK] {
        let mut s = prior.snapshot();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.player_mut(C).unwrap().set_gold_precise(boundary - offset);
        let archer = spawn(&mut w, C, i.archer, 12);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        let mut driver = ai.clone();
        let first = next(&sim, &mut driver);
        assert_eq!(first, Command::City(CityOrder::PurchaseGold { city, item }));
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
