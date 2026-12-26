use super::*;
use c6_core::ReligionId;
use c6_rules::{Alliance, GovernorKind, GovernorPromotion, Leader};
use c6_sim::progression::religion::settle_passive_pressure as spread;
use c6_state::{
    Religion, TradeRoute,
    diplomacy::{Deal, Terms},
};

fn religion(
    w: &mut WorldMut<'_>,
    founder: PlayerId,
    holy_city: CityId,
    enhancer: Option<&str>,
) -> ReligionId {
    let ids = stock_rules().1;
    w.insert_religion(Religion {
        id: ReligionId::NONE,
        founder,
        holy_city,
        founder_belief: ids.belief_tithe,
        follower_belief: ids.belief_work_ethic,
        worship: None,
        enhancer: enhancer.map(belief),
    })
}

fn pressure(w: &WorldMut<'_>, city: CityId, faith: ReligionId) -> i32 {
    w.state().cities().get(city).unwrap().pressure_q8(faith)
}

fn route(w: &mut WorldMut<'_>, origin: CityId, destination: CityId) {
    let owner = w.state().cities().get(origin).unwrap().owner;
    w.add_trade_route(TradeRoute {
        origin,
        destination,
        owner,
        turns_remaining: 10,
        started_turn: 1,
        path: vec![],
        trader_unit: UnitId::NONE,
    });
}

fn moksha(w: &mut WorldMut<'_>, owner: PlayerId, city: CityId) {
    let g = GovernorKind::Moksha;
    w.edit_governors(owner, |gov, assignments| {
        assignments[g as usize] = city;

        gov.earned[g as usize] =
            1 | GovernorPromotion::GrandInquisitor.bit() | GovernorPromotion::CitadelOfGod.bit();
        gov.sites.push((g, city, g.turns_to_establish()));
    });
}

#[test]
fn newly_converted_cities_relay_only_if_their_turn_in_player_order_is_still_ahead() {
    for (founder, foreign, first) in [(A, B, 256), (B, A, 0)] {
        scenario(&[PlayerKind::Major; 2], |w| {
            // City creation order differs from player order in the first case.
            let via = found(w, foreign, 11);
            let home = found(w, founder, 1);
            let far = found(w, foreign, 21);
            let faith = religion(w, founder, home, None);
            w.edit_city(via, |c| c.add_religion_pressure(faith, 46));
            spread(w, founder);
            assert_eq!(pressure(w, via, faith), 50 * 256);
            assert_eq!(pressure(w, far, faith), first);
            spread(w, foreign);
            assert_eq!(pressure(w, far, faith), first);
            spread(w, founder);
            assert_eq!(pressure(w, far, faith), first + 256);
        });
    }
}

#[test]
fn itinerant_preachers_extends_even_foreign_sources_to_thirteen_hexes() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 1);
        let via = found(w, B, 7);
        let far = found(w, B, 20);
        let faith = religion(w, A, home, Some("itinerant_preachers"));
        w.edit_city(via, |c| c.add_religion_pressure(faith, 60));
        spread(w, A);
        assert_eq!(pressure(w, far, faith), 256);
        w.edit_religion(faith, |r| r.enhancer = None);
        spread(w, A);
        assert_eq!(pressure(w, far, faith), 256);
    });
}

#[test]
fn scripture_uses_city_owners_tech_and_moksha_adds_to_the_multiplier() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let ids = stock_rules().1;
        let home = found(w, A, 1);
        let via = found(w, A, 7);
        let target = found(w, B, 16);
        let faith = religion(w, A, home, Some("scripture"));
        w.edit_city(via, |c| c.add_religion_pressure(faith, 60));
        spread(w, A);
        assert_eq!(pressure(w, target, faith), 320);
        w.player_mut(A).unwrap().insert_tech(ids.printing);
        spread(w, A);
        assert_eq!(pressure(w, target, faith), 320 + 384);
        moksha(w, A, via);
        spread(w, A);
        assert_eq!(pressure(w, target, faith), 320 + 384 + 640);
    });
}

#[test]
fn foreign_holy_site_spreads_two_and_receives_no_founder_scripture_bonus() {
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 1);
        let via = found(w, B, 8);
        let far = found(w, B, 16);
        let faith = religion(w, A, home, Some("scripture"));
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            via,
            ProductionItem::District {
                kind: ids.holy_site,
                plot: plot(9),
            },
        );
        w.edit_city(via, |c| c.add_religion_pressure(faith, 60));
        spread(w, A);
        assert_eq!(pressure(w, via, faith), 65 * 256);
        assert_eq!(pressure(w, far, faith), 2 * 256);
    });
}

#[test]
fn long_distance_trade_counts_each_direction_once_using_route_owner() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 1);
        let far = found(w, B, 20);
        let faith = religion(w, A, home, None);
        route(w, far, home);
        spread(w, A);
        assert_eq!(pressure(w, far, faith), 128);
        w.player_mut(B).unwrap().set_leader(Some(Leader::Gandhi));
        route(w, home, far);
        route(w, home, far);
        spread(w, A);
        assert_eq!(pressure(w, far, faith), 128 + 256 + 256);
        w.player_mut(A)
            .unwrap()
            .set_leader(Some(Leader::Chandragupta));
        spread(w, A);
        assert_eq!(pressure(w, far, faith), 128 + 512 + 768);
    });
}

#[test]
fn alliance_compares_religion_founders_and_citadel_requires_owner_religion() {
    scenario(&[PlayerKind::Major; 3], |w| {
        let home = found(w, A, 1);
        let target = found(w, C, 6);
        let near = found(w, B, 11);
        let faith = religion(w, A, home, None);
        let rival = religion(w, B, near, None);
        w.edit_city(target, |c| c.add_religion_pressure(rival, 80));
        route(w, home, target);
        w.add_deal(Deal {
            from: A,
            to: B,
            terms: Terms {
                alliance: Some(Alliance::Religious),
                ..Default::default()
            },
            expires: 21,
            active: true,
        });
        spread(w, A);
        assert_eq!(pressure(w, target, faith), 0);
        assert_eq!(pressure(w, near, faith), 0);
        w.remove_deal(0);
        moksha(w, C, target);
        moksha(w, B, near);
        spread(w, A);
        assert_eq!(pressure(w, target, faith), 5 * 256);
        assert_eq!(pressure(w, near, faith), 0);
    });
}

#[test]
fn colonization_uses_majority_before_settling_even_for_a_foreign_religion() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 1);
        let converted = found(w, B, 7);
        let faith = religion(w, A, home, Some("religious_colonization"));
        w.edit_city(converted, |c| c.add_religion_pressure(faith, 60));
        let colony = found(w, B, 13);
        assert_eq!(pressure(w, colony, faith), 202 * 256);
        w.edit_city(converted, |c| {
            c.add_religion_pressure(ReligionId::NONE, 100)
        });
        let neutral = found(w, B, 19);
        assert_eq!(pressure(w, neutral, faith), 0);
    });
}

#[test]
fn passive_majority_change_never_counts_as_a_foreign_conversion_for_war_or_promises() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 1);
        let target = found(w, B, 10);
        let rival = found(w, B, 21);
        let faith = religion(w, A, home, None);
        religion(w, B, rival, None);
        w.set_met(A, B);
        w.edit_city(target, |c| c.add_religion_pressure(faith, 46));
        assert_eq!(
            w.state().cities().get(target).unwrap().majority_religion(),
            None
        );
        spread(w, A);
        assert_eq!(
            w.state().cities().get(target).unwrap().majority_religion(),
            Some(faith)
        );
        assert_eq!(w.state().diplomacy().get(B, A).history.converted_on, None);
    });
}

#[test]
fn speed_scales_pantheon_threshold_and_local_pressure_but_not_trade_pressure() {
    let pantheon = stock_rules().1.belief_fertility_rites;
    for ((speed, price), local) in c6_rules::GameSpeed::ALL
        .into_iter()
        .zip([1200, 1600, 2500, 3700, 7500])
        .zip([2048, 1528, 1024, 682, 341])
    {
        let (sim, ()) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            let home = found(w, A, 2);
            let other = found(w, B, 8);
            let faith = religion(w, B, other, None);
            route(w, other, home);
            spread(w, B);
            assert_eq!(pressure(w, home, faith), local + 256);
            w.player_mut(A).unwrap().set_faith(price - 1);
        });
        let cmd = Command::Religion(ReligionOrder::FoundPantheon { belief: pantheon });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.pantheon_cost(), price);
        assert!(view.available_pantheons().is_empty());
        assert!(sim.validate(A, &cmd).is_err());
        let mut s = sim.snapshot();
        s.world_mut(&mut DeltaLog::new())
            .player_mut(A)
            .unwrap()
            .set_faith(price);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .available_pantheons()
                .contains(&pantheon)
        );
        sim.execute(A, cmd).unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().faith, 0);
    }
}
