use super::*;
use c6_core::{BuildingKind, TechKind, UnitKind};
use c6_rules::{GovernorKind as G, MilitaryFormation};
use c6_sim::state::espionage::Station;
use c6_view::{GovernorIntelligence, ProductionType};

fn survey(w: &mut WorldMut<'_>, city: CityId) {
    let plot = w.state().cities().get(city).unwrap().plot;
    let memory = c6_sim::visibility::snapshot_plot_for_player(stock_rules(), w.state(), A, plot);
    w.remember_plot(A, plot, memory);
}

#[test]
fn cap_and_listener_expiry_revoke_live_city_access_before_gossip_changes() {
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let host = capital(w.state(), B);
    let center = w.state().cities().get(host).unwrap().plot;
    w.player_mut(A)
        .unwrap()
        .techs
        .insert(TechKind::Printing.index());
    w.set_representation(A, B, Representation::Present(DiplomaticMission::Embassy));
    w.assign_governor(B, G::Victor, host);
    w.edit_spies(A, |spies| spies[0].as_mut().unwrap().rank = 2);
    survey(&mut w, host);
    let mut sim = restore(&state);
    let observer = view(&sim, A);
    assert!(!observer.is_visible(center));
    assert_eq!(observer.city_intelligence(host), None);
    assert_eq!(
        observer.foreign_governors(host).next(),
        Some(GovernorIntelligence {
            owner: B,
            governor: Some(G::Victor),
            turns_remaining: None
        })
    );
    dispatch(&mut sim, A, B);
    until(&mut sim, 8, A);
    assert_eq!(view(&sim, A).city_intelligence(host), None);
    sim.execute(A, operate(Mission::ListeningPost)).unwrap();
    let mut replay = restore(sim.state());
    for s in [&mut sim, &mut replay] {
        let v = view(s, A);
        assert_eq!(v.diplomatic_visibility(B), Some(4));
        assert_eq!(
            v.foreign_governors(host).next().unwrap().turns_remaining,
            Some(0)
        );
        let data = v.city_intelligence(host).unwrap();
        assert_eq!(
            data.production.unwrap().kind,
            ProductionType::Unit(UnitKind::Spy, MilitaryFormation::Single)
        );
        assert!(data.districts.contains(&c6_core::DistrictKind::CityCenter));
        assert_eq!(v.gossip_contact(B).unwrap().level, 2);
        assert_eq!(view(s, B).city_intelligence(capital(s.state(), A)), None);
        until(s, 16, A);
        let v = view(s, A);
        assert_eq!(v.city_intelligence(host), None);
        assert_eq!(v.gossip_contact(B).unwrap().level, 4);
        assert_eq!(
            v.foreign_governors(host).next().unwrap().turns_remaining,
            None
        );
    }
    assert_eq!(sim.state(), replay.state());
}

#[test]
fn first_live_post_controls_both_cities_and_switches_on_cancellation() {
    let (mut sim, (capital, second, hidden)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        let host = found(w, B, 9);
        let second = found(w, B, 15);
        let hidden = found(w, B, 21);
        w.set_met(A, B);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Printing.index());
        w.set_representation(A, B, Representation::Present(DiplomaticMission::Embassy));
        w.assign_governor(B, G::Magnus, host);
        w.advance_governors(B);
        w.add_city_building(host, BuildingKind::Monument);
        // The last dispatch used two local and one temporary Power.
        // A new source and new consumers are already visible in the banner.
        w.edit_city(second, |c| {
            c.free_power_at_dispatch = 2;
            c.power_supplied = 3;
            c.power_demand = 3;
            c.terrestrial_lasers = 1;
        });
        let hydro = stock_rules()
            .buildings
            .iter()
            .find(|b| b.key == "hydroelectric_dam")
            .unwrap();
        w.add_city_building(second, hydro.kind);
        w.edit_spies(A, |spies| {
            for (city, rank) in [(host, 0), (second, 2), (host, 2)] {
                spies.push(Some(Spy {
                    rank,
                    station: Some(Station {
                        city,
                        owner: B,
                        assignment: None,
                    }),
                    ..Default::default()
                }));
            }
        });
        survey(w, host);
        survey(w, second);
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot(21).index());
        });
        (host, second, hidden)
    });
    let listen = |spy| {
        Command::Espionage(Order::Operate {
            spy,
            mission: Mission::ListeningPost,
        })
    };
    sim.execute(A, listen(1)).unwrap();
    let v = view(&sim, A);
    assert_eq!(v.diplomatic_visibility(B), Some(4));
    let power = v.city_intelligence(second).unwrap();
    assert_eq!((power.power_demand, power.power_supplied), (5, 7));
    assert!(v.city_intelligence(hidden).is_none());
    sim.execute(A, listen(0)).unwrap();
    assert!(sim.execute(A, listen(2)).is_err());
    let mut sim = restore(sim.state());
    let v = view(&sim, A);
    assert_eq!(v.diplomatic_visibility(B), Some(3));
    assert_eq!(
        v.foreign_governors(capital).next().unwrap().turns_remaining,
        Some(G::Magnus.turns_to_establish() - 1)
    );
    assert!(
        v.city_intelligence(capital)
            .unwrap()
            .buildings
            .contains(&BuildingKind::Monument)
    );
    assert!(v.city_intelligence(second).is_none());
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .relocate_original_capital(B, second);
    let moved = restore(&state);
    assert!(view(&moved, A).city_intelligence(capital).is_none());
    assert!(view(&moved, A).city_intelligence(second).is_some());
    sim.execute(A, Command::Espionage(Order::Recall { spy: 0 }))
        .unwrap();
    let v = view(&sim, A);
    assert!(v.city_intelligence(second).is_some());
    assert!(v.city_intelligence(hidden).is_none());
    assert_eq!(v.diplomatic_visibility(B), Some(4));
}

#[test]
fn route_opens_capital_in_fog_and_war_removes_trader_and_embassy_together() {
    let (mut sim, (_, host, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        let pair = crate::trade::setup(w, 12);
        w.assign_governor(B, G::Pingala, pair.1);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Printing.index());
        survey(w, pair.1);
        pair
    });
    let limited = view(&sim, A);
    assert_eq!(
        limited.foreign_governors(host).next(),
        Some(GovernorIntelligence {
            owner: B,
            governor: None,
            turns_remaining: None
        })
    );
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_representation(A, B, Representation::Present(DiplomaticMission::Embassy));
    sim = restore(&state);
    assert_eq!(view(&sim, A).city_intelligence(host), None);
    crate::trade::send(&mut sim, trader, host);
    let mut sim = restore(sim.state());
    let v = view(&sim, A);
    assert!(!v.is_visible(plot(12)));
    assert_eq!(v.city_yields(host), c6_core::Yields::ZERO);
    assert!(v.iter_visible_foreign_cities().next().is_none());
    assert_eq!(
        v.city_intelligence(host).unwrap().production.unwrap().kind,
        ProductionType::Unit(UnitKind::Warrior, MilitaryFormation::Single)
    );
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    let v = view(&sim, A);
    assert_eq!(v.diplomatic_visibility(B), Some(1));
    assert!(v.city_intelligence(host).is_none());
    assert_eq!(v.foreign_governors(host).next().unwrap().governor, None);
    let mut state = sim.snapshot();
    c6_sim::diplomacy::apply_make_peace(
        &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
        A,
        B,
    );
    let peace = restore(&state);
    assert_eq!(view(&peace, A).diplomatic_visibility(B), Some(1));
    assert!(view(&peace, A).city_intelligence(host).is_none());
}
