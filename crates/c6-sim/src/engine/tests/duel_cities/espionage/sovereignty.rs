//! A negotiated city follows an owner-local component. An agent in transit
//! follows coordinates, while completed operations retain the old component.
use super::*;
use crate::diplomacy::deals::{self, Order as DealOrder};
use crate::state::diplomacy::{
    Attachment, CitySettlement, CityTerm, Payment, Promise, PromiseKind, Terms,
};

pub(super) fn found(w: &mut WorldMut<'_>, owner: PlayerId) -> CityId {
    let (r, ids) = stock_rules();
    let s = w.state();
    let home = s.cities().get(capital(s, owner)).unwrap().plot;
    let b = s.board();
    let plot = b
        .geometry()
        .neighborhood(home, 8)
        .find(|&p| {
            b.is_passable_land(p)
                && b.owner(p).is_none()
                && b.natural_wonder(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
                && s.cities()
                    .iter()
                    .all(|(_, c)| b.geometry().distance(c.plot, p) >= 4)
        })
        .unwrap();
    let unit = spawn_unit(r, w, owner, ids.settler, plot, None);
    lifecycle::can_found_city(r, w.state(), owner, unit).unwrap();
    lifecycle::apply_found_city(r, ids, w, owner, unit, plot, String::new())
}

fn reveal(w: &mut WorldMut<'_>, city: CityId) {
    contact(w, CHINA);
    let plot = w.state().cities().get(city).unwrap().plot;
    w.update_player_sight(ROME, |p, _, _| {
        p.discovered.insert(plot.index());
    });
}

fn occupy(w: &mut WorldMut<'_>, city: CityId) {
    w.edit_city(city, |c| {
        c.occupied = true;
        c.owner_before_occupation = Some(CHINA);
    });
}

#[test]
fn reacquisition_invalidates_sale_return_and_cession_even_in_the_same_slot() {
    let (r, ids) = stock_rules();
    for settlement in [
        None,
        Some(CitySettlement::Return),
        Some(CitySettlement::Cede),
    ] {
        let mut state = duel();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        contact(&mut w, CHINA);
        let city = found(&mut w, ROME);
        let terms = if let Some(settlement) = settlement {
            w.set_war(ROME, CHINA, true);
            w.set_turn(15);
            occupy(&mut w, city);
            Terms {
                peace: Some(vec![CityTerm {
                    city,
                    occupier: ROME,
                    settlement,
                }]),
                ..Default::default()
            }
        } else {
            Terms {
                give: Payment {
                    cities: vec![city],
                    ..Default::default()
                },
                ..Default::default()
            }
        };
        let offer = deals::prepare(
            r,
            ids,
            w.state(),
            ROME,
            DealOrder::Offer { to: CHINA, terms },
        )
        .unwrap();
        deals::apply(r, ids, &mut w, offer, &mut vec![]);
        let proposal = Box::new(w.state().diplomacy().deals()[0].clone());
        assert!(proposal.terms.attachments.contains(&Attachment::City {
            city,
            generation: 0
        }));
        let accept = DealOrder::AcceptOffer { proposal };
        assert!(deals::prepare(r, ids, w.state(), CHINA, accept.clone()).is_ok());
        let order = |s: &GameState| {
            s.players()
                .get(ROME)
                .unwrap()
                .cities_in_slot_order()
                .collect::<Vec<_>>()
        };
        let original = order(w.state());
        for _ in 0..2 {
            w.transfer_city(city, CHINA);
            w.transfer_city(city, ROME);
            if settlement.is_some() {
                occupy(&mut w, city);
            }
            assert_eq!(order(w.state()), original);
            let sim = loaded(w.state());
            for response in [accept.clone(), DealOrder::Accept { from: ROME }] {
                assert!(matches!(
                    deals::prepare(r, ids, sim.state(), CHINA, response),
                    Err("negotiated city no longer exists")
                ));
            }
        }
        let decline =
            deals::prepare(r, ids, w.state(), CHINA, DealOrder::Decline { from: ROME }).unwrap();
        deals::apply(r, ids, &mut w, decline, &mut vec![]);
        assert!(w.state().diplomacy().deals().is_empty());
    }
}

#[test]
fn replacement_on_same_plot_receives_traveler_but_no_sources_or_history() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = found(&mut w, CHINA);
    reveal(&mut w, city);
    let plot = w.state().cities().get(city).unwrap().plot;
    recruit(&mut w, ROME);
    w.add_spy_sources(ROME, CHINA, city, 50);
    let mut sim = loaded(w.state());
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let due = end(sim.state(), 0);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    lifecycle::ownership::remove(r, &mut w, city);
    let (diverted, _) = resolve(w.state(), due - 1, 0);
    assert_eq!(
        agent(diverted.state(), ROME, 0).station.unwrap().city,
        capital(w.state(), ROME)
    );
    for owner in [ROME, CHINA] {
        let mut state = loaded(w.state()).snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let unit = spawn_unit(r, &mut w, owner, ids.settler, plot, None);
        let new = lifecycle::apply_found_city(r, ids, &mut w, owner, unit, plot, String::new());
        assert_ne!(new, city);
        let (sim, _) = resolve(w.state(), due, 0);
        let post = agent(sim.state(), ROME, 0).station.unwrap();
        assert_eq!(
            post.city,
            if owner == CHINA {
                new
            } else {
                capital(w.state(), ROME)
            }
        );
        let intel = &sim.state().players().get(ROME).unwrap().espionage;
        assert_eq!(intel.sources_until(owner, new), 0);
        assert!(intel.missions().is_empty());
    }
}

#[test]
fn transfer_clears_both_sides_posts_and_queue_but_retains_private_observations() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = found(&mut w, CHINA);
    reveal(&mut w, city);
    recruit(&mut w, ROME);
    recruit(&mut w, CHINA);
    let mut sim = loaded(w.state());
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    sim.execute(ROME, operate(0, Mission::ListeningPost))
        .unwrap();
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    sim.execute(ROME, operate(0, Mission::ListeningPost))
        .unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.edit_spies(CHINA, |v| {
        v[0].as_mut().unwrap().station.as_mut().unwrap().city = city
    });
    spies::apply(
        r,
        ids,
        &mut w,
        CHINA,
        Order::Operate {
            spy: 0,
            mission: Mission::Counterspy,
        },
        &mut vec![],
    );
    w.edit_city(city, |c| {
        c.queue.push(ProductionOrder {
            item: ProductionItem::Unit(ids.spy),
            cost: 10000,
            progress: 9000,
            fraction: 0,
        })
    });
    diplomacy::intelligence::deactivate(r, &mut w, ROME);
    let contact = w.state().intelligence().contact(ROME, CHINA).unwrap();
    assert_eq!(contact.level, 1);
    let plot = w.state().cities().get(city).unwrap().plot;
    for owner in [ROME, CHINA] {
        lifecycle::ownership::transfer(r, &mut w, city, owner, 100);
    }
    let (after, events) = resolve(w.state(), end(sim.state(), 0), 0);
    let s = after.state();
    assert!(events.is_empty());
    for owner in [ROME, CHINA] {
        let post = agent(s, owner, 0).station.unwrap();
        assert_eq!(post.city, capital(s, owner));
        assert_eq!(post.assignment, None);
    }
    assert!(s.cities().get(city).unwrap().queue.is_empty());
    assert!(
        !s.players()
            .get(ROME)
            .unwrap()
            .visible
            .contains(plot.index())
    );
    assert_eq!(diplomacy::intelligence::visibility(r, s, ROME, CHINA), 0);
    assert_eq!(s.intelligence().contact(ROME, CHINA), Some(contact));
    let history = s.players().get(ROME).unwrap().espionage.missions();
    assert_eq!(history.len(), 1);
    assert_eq!(
        (history[0].plot, history[0].ownership_generation),
        (plot, 0)
    );
    assert_eq!(s.cities().get(city).unwrap().ownership_generation, 2);
    assert!(
        s.players()
            .get(CHINA)
            .unwrap()
            .espionage
            .missions()
            .is_empty()
    );
}

#[test]
fn interception_and_escape_capture_enforce_promises_only_after_the_answer_at_peace() {
    let (_, ids) = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, CHINA);
    recruit(&mut w, ROME);
    let mut sim = loaded(w.state());
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    sim.execute(ROME, operate(0, Mission::FomentUnrest))
        .unwrap();
    let due = end(sim.state(), 0);
    let kind = PromiseKind::Espionage;
    for (accepted, broken, delay, war, points) in [
        (true, false, 1, false, 100),
        (true, true, 1, false, 50),
        (false, false, 1, false, 25),
        (true, false, 0, false, 0),
        (true, false, 1, true, 0),
    ] {
        let mut state = sim.snapshot();
        let mut w = state.world_mut(&mut context);
        if war {
            w.set_war(ROME, CHINA, true);
        }
        let mut status = w.state().diplomacy().promise(CHINA, ROME, kind);
        status.promise = Some(Promise {
            turn: due - delay,
            accepted,
            broken,
            reported: false,
            repeat_pending: false,
            expired: false,
        });
        w.set_promise(CHINA, ROME, kind, status);
        for escape in [false, true] {
            // Unmodified Foment Unrest needs 13. Six captures, eight forces escape.
            let (mut branch, _) = resolve(&state, due, if escape { 35 } else { 10 });
            if escape {
                let mut pending = branch.snapshot();
                *pending.world_mut(&mut context).gameplay_rng() = seed(135, 1);
                branch = loaded(&pending);
                branch
                    .execute(
                        ROME,
                        Command::Espionage(Order::Escape {
                            spy: 0,
                            route: ids.city_center,
                        }),
                    )
                    .unwrap();
            }
            assert_eq!(agent(branch.state(), ROME, 0).captured_by, Some(CHINA));
            let d = branch.state().diplomacy();
            assert_eq!(d.get(ROME, CHINA).grievances, points);
            use crate::state::diplomacy::GrievanceReason::*;
            let mut charges = d.grievance_log(ROME, CHINA);
            if points > 0 {
                let e = charges.next().unwrap();
                assert_eq!((e.turn, e.amount), (due, points));
                assert_eq!(
                    e.reason,
                    if accepted {
                        PromiseBroken
                    } else {
                        BehaviorContinued
                    }
                );
            }
            assert!(charges.next().is_none());
            let h = d.promise(CHINA, ROME, kind);
            assert_eq!(h.incursion, (!war).then_some(due));
            assert_eq!(h.promise.unwrap().broken, points > 0);
        }
    }
}

#[test]
fn lost_mission_district_clears_pending_loot_and_escape_order() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, CHINA);
    recruit(&mut w, ROME);
    let s = w.state();
    let center = s.cities().get(city).unwrap().plot;
    let b = s.board();
    let plot = b
        .geometry()
        .neighborhood(center, 1)
        .find(|&p| b.is_passable_land(p) && b.district(p).is_none())
        .unwrap();
    economy::complete_item(
        r,
        &mut w,
        city,
        ProductionItem::District {
            kind: ids.commercial_hub,
            plot,
        },
    );
    let district = w.state().board().district(plot).unwrap();
    let mut sim = loaded(w.state());
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    sim.execute(ROME, operate(0, Mission::SiphonFunds)).unwrap();
    let (sim, _) = resolve(sim.state(), end(sim.state(), 0), 135);
    assert!(agent(sim.state(), ROME, 0).escape.is_some());
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    economy::district_loss::submerged(r, &mut w, district);
    let mut sim = loaded(w.state());
    assert!(agent(sim.state(), ROME, 0).escape.is_none());
    assert!(
        spies::escape_routes(r, sim.state(), ROME, 0)
            .next()
            .is_none()
    );
    sim.execute(ROME, operate(0, Mission::ListeningPost))
        .unwrap();
}

#[test]
fn unfinished_campus_removed_by_type_ends_tech_theft_before_rebuilding() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, CHINA);
    recruit(&mut w, ROME);
    w.player_mut(CHINA).unwrap().insert_tech(ids.writing);
    let center = w.state().cities().get(city).unwrap().plot;
    let b = w.state().board();
    let plot = b
        .geometry()
        .neighborhood(center, 1)
        .find(|&p| b.is_passable_land(p) && b.district(p).is_none())
        .unwrap();
    let item = ProductionItem::District {
        kind: ids.campus,
        plot,
    };
    economy::complete_item(r, &mut w, city, item);
    let campus = w.state().board().district(plot).unwrap();
    w.edit_district(campus, |d| d.completed = false);
    let mut sim = loaded(w.state());
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    let command = operate(0, Mission::StealTechBoost);
    sim.execute(ROME, command.clone()).unwrap();
    let due = end(sim.state(), 0);
    // At fourteen a twelve is an exposed success.
    let (pending, _) = resolve(sim.state(), due, 135);
    assert!(agent(pending.state(), ROME, 0).escape.is_some());
    for branch in [sim, pending] {
        let mut state = loaded(branch.state()).snapshot();
        let mut w = state.world_mut(&mut context);
        let d = *w.state().districts().get(campus).unwrap();
        economy::district_loss::remove_orders(r, &mut w, d);
        let spy = agent(w.state(), ROME, 0);
        assert_eq!(spy.escape, None);
        assert_eq!(spy.station.unwrap().assignment, None);
        assert!(
            spies::validate(
                r,
                w.state(),
                ROME,
                Order::Operate {
                    spy: 0,
                    mission: Mission::StealTechBoost
                }
            )
            .is_err()
        );
        economy::complete_item(r, &mut w, city, item);
        let (sim, events) = resolve(w.state(), due + 1, 215);
        assert!(events.is_empty());
        assert!(sim.validate(ROME, &command).is_ok());
    }
}
