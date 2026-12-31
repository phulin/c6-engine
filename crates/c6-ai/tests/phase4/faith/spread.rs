use super::*;
use c6_core::BeliefId;
use c6_core::ReligionId;
use c6_rules::{Alliance, GovernorKind, GovernorPromotion, Leader};
use c6_sim::progression::religion::settle_passive_pressure as spread;
use c6_sim::state::{
    Religion, TradeRoute,
    diplomacy::{Deal, Terms},
};

fn religion(
    w: &mut WorldMut<'_>,
    founder: PlayerId,
    holy_city: CityId,
    enhancer: Option<&str>,
) -> ReligionId {
    w.insert_religion(Religion {
        id: ReligionId::NONE,
        founder,
        holy_city,
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::WorkEthic,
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
    w.set_governor_assignment(owner, g, city);

    w.set_governor_earned(
        owner,
        g,
        1 | GovernorPromotion::GrandInquisitor.bit() | GovernorPromotion::CitadelOfGod.bit(),
    );
    w.add_governor_site(owner, g, city, g.turns_to_establish());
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
            w.add_city_religion_pressure(via, faith, 46);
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
        w.add_city_religion_pressure(via, faith, 60);
        spread(w, A);
        assert_eq!(pressure(w, far, faith), 256);
        w.set_religion_belief(faith, c6_rules::BeliefKind::Enhancer, None);
        spread(w, A);
        assert_eq!(pressure(w, far, faith), 256);
    });
}

#[test]
fn scripture_uses_city_owners_tech_and_moksha_adds_to_the_multiplier() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 1);
        let via = found(w, A, 7);
        let target = found(w, B, 16);
        let faith = religion(w, A, home, Some("scripture"));
        w.add_city_religion_pressure(via, faith, 60);
        spread(w, A);
        assert_eq!(pressure(w, target, faith), 320);
        w.grant_tech(A, c6_core::TechKind::Printing);
        spread(w, A);
        assert_eq!(pressure(w, target, faith), 320 + 384);
        moksha(w, A, via);
        spread(w, A);
        assert_eq!(pressure(w, target, faith), 320 + 384 + 640);
    });
}

#[test]
fn foreign_holy_site_spreads_two_and_receives_no_founder_scripture_bonus() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 1);
        let via = found(w, B, 8);
        let far = found(w, B, 16);
        let faith = religion(w, A, home, Some("scripture"));
        economy::complete_item(
            w,
            via,
            ProductionItem::District {
                kind: c6_core::DistrictKind::HolySite,
                plot: plot(9),
            },
        );
        w.add_city_religion_pressure(via, faith, 60);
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
        w.set_leader(B, Some(Leader::Gandhi));
        route(w, home, far);
        route(w, home, far);
        spread(w, A);
        assert_eq!(pressure(w, far, faith), 128 + 256 + 256);
        w.set_leader(A, Some(Leader::Chandragupta));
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
        w.add_city_religion_pressure(target, rival, 80);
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
        w.add_city_religion_pressure(converted, faith, 60);
        let colony = found(w, B, 13);
        assert_eq!(pressure(w, colony, faith), 202 * 256);
        w.add_city_religion_pressure(converted, ReligionId::NONE, 100);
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
        w.add_city_religion_pressure(target, faith, 46);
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
    let pantheon = BeliefId::FertilityRites;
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
            w.set_faith(A, price - 1);
        });
        let cmd = Command::Religion(ReligionOrder::FoundPantheon { belief: pantheon });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.pantheon_cost(), price);
        assert!(view.available_pantheons().is_empty());
        assert!(sim.validate(A, &cmd).is_err());
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_faith(A, price);
        let mut sim = Simulator::from_snapshot(s);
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

#[test]
fn mvemba_uses_the_majority_founder_belief_and_gets_the_citys_apostle() {
    use c6_rules::{Channel, TargetKind};
    use c6_sim::modifiers::Evaluation;
    scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(B, Some(Leader::Mvemba));
        let home = found(w, A, 2);
        let city = found(w, B, 9);
        let faith = religion(w, A, home, None);
        let income = |s: &GameState| {
            Evaluation::for_player(s, B)
                .sum_yields(TargetKind::Player, Channel::YieldFlat)
                .gold
        };
        let before = income(w.state());
        w.add_city_religion_pressure(city, faith, 500);
        // Tithe counts both the foreign holy city and the newly converted city.
        assert_eq!(income(w.state()) - before, 600);
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::TheaterSquare,
                plot: plot(10),
            },
        );
        assert!(
            w.state()
                .units()
                .iter()
                .any(|(_, u)| u.kind == UnitKind::Apostle
                    && u.owner == B
                    && u.religion == Some(faith))
        );
        found(w, B, 16);
        assert_eq!(income(w.state()), before);
    });
}

#[test]
fn spanish_overseas_cities_get_builders_production_and_inquisitor_bonuses() {
    use c6_rules::{Channel, TargetKind};
    use c6_sim::modifiers::Evaluation;
    scenario(&[PlayerKind::Major; 2], |w| {
        w.set_leader(A, Some(Leader::Philip));
        w.set_continent(plot(2), 1);
        w.set_continent(plot(9), 2);
        found(w, A, 2);
        let city = found(w, A, 9);
        let s = w.state();
        assert_eq!(
            s.units()
                .iter()
                .filter(|(_, u)| u.owner == A && u.kind == UnitKind::Builder)
                .count(),
            1
        );
        let mut eval = Evaluation::for_city(s, A, city);
        eval.target = Some(UnitKind::Inquisitor);
        assert_eq!(eval.sum_i32(TargetKind::Player, Channel::SpreadCharges), 1);
        assert_eq!(
            eval.sum_i32(TargetKind::City, Channel::DistrictProductionPercent),
            25
        );
        let id = spawn(w, A, UnitKind::Inquisitor, 9);
        assert_eq!(
            c6_sim::modifiers::unit_bonus(
                w.state(),
                w.state().units().get(id).unwrap(),
                Channel::PressureRemoval
            ),
            25
        );
    });
}
