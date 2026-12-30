use super::*;
use c6_core::{DistrictKind, ResourceKind, TechKind};

pub(super) fn observe(w: &mut WorldMut<'_>, origin: CityId, port: CityId) -> trade::ForeignMarket {
    let plot = w.state().cities().get(port).unwrap().plot;
    w.update_player_sight(ROME, |p, _, _| {
        p.visible.insert(plot.index());
    });
    let market = trade::ForeignMarket::observe(w.rules(), w.state(), origin, port).unwrap();
    w.update_player_sight(ROME, |p, _, _| {
        p.visible.remove(plot.index());
    });
    serde_json::from_slice(&serde_json::to_vec(&market).unwrap()).unwrap()
}

#[test]
fn market_economy_reprices_observed_deposits_across_policy_and_resource_changes() {
    let r = stock_rules();
    let (mut s, origin, port, inland, trader) = crossing();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    unlock(&mut w);
    // Leave exactly two duplicate luxuries and one strategic in the port.
    for p in w.state().cities().get(port).unwrap().territory.clone() {
        w.set_resource(p, ResourceKind::NONE);
    }
    w.set_resource(row(9), ResourceKind::Wine);
    w.set_resource(row(10), ResourceKind::Wine);
    w.set_resource(row(11), ResourceKind::Iron);
    w.set_resource(row(13), ResourceKind::Silk);
    assert_eq!(w.state().board().city_owner(row(13)), Some(inland));
    w.player_facts_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::BronzeWorking.index());
    let first = observe(&mut w, origin, port);
    w.player_facts_mut(CHINA)
        .unwrap()
        .techs
        .insert(TechKind::BronzeWorking.index());
    policy(&mut w, ROME, "market_economy");
    let old = crate::economy::trade::Search::new(r, w.state(), ROME)
        .bid(origin, port, Some(&first))
        .unwrap();
    assert_eq!(
        old.forecast_q8.hundredths(),
        Yields::whole(0, 0, 8, 2, 2, 0)
    );
    assert_eq!(old.dispatched_q8.gold, 14 * 256);
    let refreshed = observe(&mut w, origin, port);
    w.set_resource(row(9), ResourceKind::NONE);
    policy(&mut w, ROME, "letters_of_marque");
    let priced = crate::economy::trade::Search::new(r, w.state(), ROME)
        .bid(origin, port, Some(&refreshed))
        .unwrap();
    assert_eq!(priced.dispatched_q8.gold, 15 * 128);
    assert_eq!(priced.forecast_q8.gold, 9 * 128);
    assert_eq!(priced.dispatched_q8.science, 256);
    assert_eq!(priced.received_q8.hundredths(), Yields::ZERO);
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    assert_eq!(
        trade::city_trade_route_yields(r, sim.state(), origin),
        Yields::whole(0, 0, 7, 1, 1, 0)
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.player_mut(ROME).unwrap().active_policies_mut().clear();
    policy(&mut w, ROME, "trade_confederation");
    let revised = crate::economy::trade::Search::new(r, w.state(), ROME)
        .bid(origin, port, Some(&refreshed))
        .unwrap();
    assert_eq!(
        revised.dispatched_q8.hundredths(),
        Yields::whole(0, 0, 12, 1, 1, 0)
    );
    assert_eq!(
        revised.dispatched_q8.hundredths(),
        trade::city_trade_route_yields(r, w.state(), origin)
    );
}

#[test]
fn expiry_in_foreign_territory_keeps_the_route_and_renewal_prices_the_completed_post() {
    let r = stock_rules();
    let (mut s, origin, port, _, trader) = crossing();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    unlock(&mut w);
    policy(&mut w, ROME, "wisselbanken");
    let start = w.state().turn();
    w.player_facts_mut(CHINA)
        .unwrap()
        .civics
        .insert(r.border_civic.unwrap().index());
    w.add_deal(Deal {
        from: ROME,
        to: CHINA,
        terms: Terms {
            alliance: Some(Alliance::Economic),
            ..Default::default()
        },
        active: true,
        expires: start + 15,
    });
    let market = observe(&mut w, origin, port);
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    let mut s = sim.snapshot();
    for step in 2..=34 {
        let mut w = s.world_mut(&mut context);
        w.set_turn(start + step - 1);
        crate::diplomacy::deals::settle(&mut w);
        trade::settle_routes(&mut w, ROME);
        let s = w.state();
        let alliance = step <= 16;
        let offer = crate::economy::trade::Search::new(r, s, ROME)
            .bid(origin, port, Some(&market))
            .unwrap();
        let bonus = if alliance {
            Yields::whole(2, 2, 4, 0, 0, 0)
        } else {
            Yields::ZERO
        };
        assert_eq!(offer.received_q8.hundredths(), bonus);
        assert_eq!(trade::city_trade_route_yields(r, s, port), bonus);
        assert_eq!(
            offer.dispatched_q8.hundredths().gold,
            if alliance {
                1600
            } else if step == 34 {
                1300
            } else {
                1200
            }
        );
        assert_eq!(
            s.units().get(trader).unwrap().plot,
            row((37 + 17 - step.abs_diff(17)) % 44)
        );
        assert_eq!(s.trade_routes().is_empty(), step == 34);
        if step == 17 {
            assert_eq!(s.units().get(trader).unwrap().plot, row(10));
            assert!(!s.diplomacy().has_open_borders(CHINA, ROME));
        }
    }
    let mut s = checkpoint(&s).snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_turn(start + 34);
    w.edit_unit(trader, |u| u.movement = u.movement_start);
    visibility::refresh_all(&mut w);
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    assert_eq!(
        trade::city_trade_route_yields(r, sim.state(), origin).gold,
        1300
    );
    sim.execute(
        ROME,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: CHINA }),
    )
    .unwrap();
    let s = sim.state();
    assert!(s.trade_routes().is_empty());
    assert!(
        crate::economy::trade::Search::new(r, s, ROME)
            .bid(origin, port, Some(&market))
            .is_none()
    );
    assert_eq!(s.units().get(trader).unwrap().plot, row(37));
    assert!(
        s.cities()
            .get(port)
            .unwrap()
            .trading_posts
            .contains(ROME.index())
    );
}

#[test]
fn center_resurvey_retires_old_terms_but_a_lost_post_stops_refueling_at_once() {
    let r = stock_rules();
    for visible in [false, true] {
        let (mut s, origin, port, inland, _) = crossing();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        unlock(&mut w);
        trade::establish_post(&mut w, ROME, port);
        let market = observe(&mut w, origin, port);
        assert!(trade::Search::new(r, w.state(), ROME).connected(origin, inland));
        w.transfer_city(port, PlayerId::new(2));
        // The terms are those of the last survey. The post went with
        // the transfer, and the live path sees that.
        assert_eq!(
            crate::economy::trade::Search::new(r, w.state(), ROME)
                .bid(origin, port, Some(&market))
                .unwrap()
                .dispatched_q8
                .hundredths()
                .gold,
            1200
        );
        assert!(!trade::Search::new(r, w.state(), ROME).connected(origin, inland));
        if visible {
            w.update_player_sight(ROME, |p, _, _| {
                p.visible.insert(row(10).index());
            });
            survey(&mut w, std::iter::once(row(10)));
            assert!(
                crate::economy::trade::Search::new(r, w.state(), ROME)
                    .bid(origin, port, Some(&market))
                    .is_none()
            );
            w.update_player_sight(ROME, |p, _, _| {
                p.visible.remove(row(10).index());
            });
        } else {
            visibility::survey_world(&mut w, ROME);
        }
        let sim = checkpoint(w.state());
        let s = sim.state();
        if !visible {
            // A satellite reveals unexplored territory only. The center
            // was already charted before the unseen transfer.
            assert_eq!(
                crate::economy::trade::Search::new(r, s, ROME)
                    .bid(origin, port, Some(&market))
                    .unwrap()
                    .dispatched_q8
                    .hundredths()
                    .gold,
                1200
            );
            assert!(
                s.players()
                    .get(ROME)
                    .unwrap()
                    .trading_post_reports
                    .contains(&(port, row(10)))
            );
            continue;
        }
        assert!(
            crate::economy::trade::Search::new(r, s, ROME)
                .bid(origin, port, Some(&market))
                .is_none()
        );
        assert!(
            !s.players()
                .get(ROME)
                .unwrap()
                .trading_post_reports
                .contains(&(port, row(10)))
        );
        // A hidden center has no live bid until we observe the new owner.
        assert!(
            trade::Search::new(r, s, ROME)
                .bid(origin, port, None)
                .is_none()
        );
        let refreshed = observe(&mut w, origin, port);
        assert_eq!(
            trade::Search::new(r, w.state(), ROME)
                .bid(origin, port, Some(&refreshed))
                .unwrap()
                .dispatched_q8
                .hundredths()
                .gold,
            1200
        );
    }
}

#[test]
fn reform_the_coinage_uses_last_survey_for_districts_and_current_age_for_gold() {
    use c6_rules::{Age, Dedication};
    let r = stock_rules();
    let (mut s, origin, port, _, _) = crossing();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    unlock(&mut w);
    let market = observe(&mut w, origin, port);
    let ordinary = crate::economy::trade::Search::new(r, w.state(), ROME)
        .bid(origin, port, Some(&market))
        .unwrap();
    // Complete a second specialty out of sight. A pillaged specialty still
    // qualifies. An unfinished district never enters either count.
    let center = w.state().cities().get(port).unwrap().districts[0];
    let mut district = *w.state().districts().get(center).unwrap();
    district.plot = row(9);
    district.kind = DistrictKind::Campus;
    district.pillaged = true;
    w.insert_district(district);
    district.plot = row(11);
    district.kind = DistrictKind::Encampment;
    district.pillaged = false;
    district.completed = false;
    w.insert_district(district);
    w.edit_age(ROME, |a| {
        a.age = Age::Golden;
        a.dedications.insert(Dedication::ReformTheCoinage as usize);
    });
    let fog = crate::economy::trade::Search::new(r, w.state(), ROME)
        .bid(origin, port, Some(&market))
        .unwrap();
    assert_eq!(fog.forecast_q8.gold - ordinary.forecast_q8.gold, 3 * 256);
    assert_eq!(
        fog.dispatched_q8.gold - ordinary.dispatched_q8.gold,
        3 * 256
    );
    assert_eq!(
        fog.dispatched_q8.hundredths().science,
        ordinary.dispatched_q8.hundredths().science
    );
    let refreshed = observe(&mut w, origin, port);
    let live = crate::economy::trade::Search::new(r, w.state(), ROME)
        .bid(origin, port, Some(&refreshed))
        .unwrap();
    assert_eq!(live.dispatched_q8.gold - fog.dispatched_q8.gold, 3 * 256);
    assert_eq!(
        live.dispatched_q8.hundredths(),
        trade::route_yields(r, w.state(), origin, port)
    );
    w.edit_age(ROME, |a| a.age = Age::Normal);
    let normal = crate::economy::trade::Search::new(r, w.state(), ROME)
        .bid(origin, port, Some(&refreshed))
        .unwrap();
    assert_eq!(normal.forecast_q8.gold, ordinary.forecast_q8.gold);
    assert_eq!(normal.dispatched_q8.gold, ordinary.dispatched_q8.gold);
    assert_eq!(
        normal.dispatched_q8.hundredths(),
        trade::route_yields(r, w.state(), origin, port)
    );
}
