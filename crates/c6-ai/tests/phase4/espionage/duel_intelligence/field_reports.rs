use super::*;
use c6_core::{DistrictKind, TechKind, UnitKind};
use c6_rules::MilitaryFormation;
use c6_sim::state::espionage::Station;
use c6_view::ProductionType;

fn post(w: &mut WorldMut<'_>, actor: PlayerId, city: CityId) {
    let owner = w.state().cities().get(city).unwrap().owner;
    w.edit_spies(actor, |spies| {
        spies.push(Some(Spy {
            station: Some(Station {
                owner,
                city,
                assignment: None,
            }),
            ..Default::default()
        }))
    });
}

#[test]
fn chooser_uses_revealed_coordinates_without_refreshing_the_banner() {
    let r = stock_rules();
    let (mut sim, (city, dark)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 1);
        post(w, A, home);
        w.set_met(A, B);
        let memory = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, plot(10));
        w.remember_plot(A, plot(10), memory);
        let city = found(w, B, 10);
        let dark = found(w, B, 20);
        for (kind, x) in [(DistrictKind::CommercialHub, 9), (DistrictKind::Harbor, 11)] {
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(x),
                },
            );
        }
        let harbor = w.state().board().district(plot(11)).unwrap();
        w.edit_district(harbor, |d| d.completed = false);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Printing.index());
        w.set_representation(A, B, Representation::Present(DiplomaticMission::Embassy));
        (city, dark)
    });
    for v in [view(&sim, A), PlayerView::new(sim.world(), A).unwrap()] {
        assert_eq!(v.remembered_plot(plot(10)).unwrap().district_city, None);
        assert!(!v.is_visible(plot(10)));
        assert_eq!(v.city_name(city), None);
        assert!(v.spy_destination(0, dark).is_none());
        assert!(v.spy_destination(u16::MAX, city).is_none());
        let row = v.spy_destination(0, city).unwrap();
        assert_eq!((row.owner, row.capital, row.name), (B, true, "City 10"));
        assert_eq!(
            row.districts,
            vec![DistrictKind::CityCenter, DistrictKind::CommercialHub]
        );
        assert_eq!((row.time.travel, row.time.establish), (3, 3));
        assert!(v.city_intelligence(city).is_none());
    }
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let sim = restore(sim.state());
    assert!(view(&sim, A).spy_destination(0, city).is_none());
    assert_eq!(
        agent(&sim, A)
            .station
            .unwrap()
            .assignment
            .unwrap()
            .completes,
        sim.state().turn() + 6
    );
}

#[test]
fn counterspy_is_named_only_during_pursuit_and_does_not_change_the_briefing() {
    let mut sim = restore(&setup());
    dispatch(&mut sim, A, B);
    until(&mut sim, 8, A);
    let mission = Mission::FomentUnrest;
    let report = view(&sim, A).spy_mission_briefing(0, mission).unwrap();
    assert_eq!(report.turns, 8);
    assert_eq!(
        report.chances.unwrap(),
        espionage::MissionChances {
            success: 26,
            success_must_escape: 24,
            failure: 13,
            must_escape: 21,
            captured: 12,
            killed: 5,
        }
    );
    let host = capital(sim.state(), B);
    let center = sim.state().cities().get(host).unwrap().plot;
    let site = sim.state().board().district(center).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    state.world_mut(&mut context).set_active_player(B);
    let mut sim = restore(&state);
    sim.execute(B, operate(Mission::Counterspy)).unwrap();
    let name = agent(&sim, B).citizen.unwrap();
    assert_eq!(view(&sim, B).guarding_spy(site), Some(0));
    assert_eq!(view(&sim, A).guarding_spy(site), None);
    let mut state = sim.snapshot();
    state.world_mut(&mut context).set_active_player(A);
    let mut sim = restore(&state);
    assert_eq!(view(&sim, A).spy_mission_briefing(0, mission), Some(report));
    sim.execute(A, operate(mission)).unwrap();
    assert_eq!(view(&sim, A).pursuing_spy(0), None);
    assert_eq!(view(&sim, A).spy_mission_briefing(0, mission), None);
    let mut state = sim.snapshot();
    // A roll of eleven would give an exposed success without the guard.
    *state.world_mut(&mut context).gameplay_rng() = roll_seed(108..135);
    let (sim, _) = advance(state, 16);
    let mut sim = restore(sim.state());
    assert_eq!(view(&sim, A).spy_history()[0].initial, Outcome::MustEscape);
    assert_eq!(view(&sim, A).pursuing_spy(0), Some(name));
    assert_eq!(view(&sim, B).pursuing_spy(0), None);
    let mut cancelled = sim.snapshot();
    cancelled.world_mut(&mut context).set_active_player(B);
    let mut cancelled = restore(&cancelled);
    cancelled
        .execute(B, Command::Espionage(Order::Recall { spy: 0 }))
        .unwrap();
    assert_eq!(view(&cancelled, A).pursuing_spy(0), None);
    sim.execute(
        A,
        Command::Espionage(Order::Escape {
            spy: 0,
            route: DistrictKind::CityCenter,
        }),
    )
    .unwrap();
    assert_eq!(view(&sim, A).pursuing_spy(0), None);
    assert_eq!(view(&sim, B).guarding_spy(site), Some(0));
    assert!(view(&sim, B).spy_history().is_empty());
}

#[test]
fn guard_reaches_a_neighboring_city_but_surveillance_stays_in_the_posted_city() {
    let r = stock_rules();
    let (mut sim, (post, near, far, own)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 5);
        let other = found(w, A, 10);
        found(w, B, 18);
        post(w, A, city);
        let mut build = |city, kind, x| {
            w.claim_plot_for_city(city, plot(x));
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(x),
                },
            );
            w.state().board().district(plot(x)).unwrap()
        };
        let post = build(city, DistrictKind::Campus, 7);
        let near = build(other, DistrictKind::Campus, 8);
        let far = w.state().board().district(plot(10)).unwrap();
        let own = w.state().board().district(plot(5)).unwrap();
        (post, near, far, own)
    });
    sim.execute(A, operate(Mission::GuardDistrict(post)))
        .unwrap();
    let v = view(&sim, A);
    assert_eq!(v.guarding_spy(near), Some(0));
    assert_eq!(v.guarding_spy(own), None);
    let mut state = sim.snapshot();
    let surveillance = r
        .promotions
        .iter()
        .find(|p| p.spy == Some(SpyEffect::Surveillance(1)))
        .unwrap()
        .kind;
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_spies(A, |spies| {
            spies[0]
                .as_mut()
                .unwrap()
                .promotions
                .insert(surveillance.index());
        });
    let sim = restore(&state);
    let v = view(&sim, A);
    assert_eq!(v.guarding_spy(near), Some(0));
    assert_eq!(v.guarding_spy(own), Some(0));
    assert_eq!(v.guarding_spy(far), None);
}

#[test]
fn foreign_banner_uses_single_price_for_corps_meter_and_excludes_overflow() {
    let r = stock_rules();
    let mut state = setup();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = capital(w.state(), B);
    let center = w.state().cities().get(city).unwrap().plot;
    let memory = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, center);
    w.remember_plot(A, center, memory);
    w.player_mut(A)
        .unwrap()
        .techs
        .insert(TechKind::Printing.index());
    w.set_representation(A, B, Representation::Present(DiplomaticMission::Embassy));
    post(&mut w, A, city);
    let item = ProductionItem::Formation {
        kind: UnitKind::Warrior,
        rank: MilitaryFormation::Corps,
    };
    let price = economy::production_cost_hundredths(
        r,
        w.state(),
        B,
        ProductionItem::Unit(UnitKind::Warrior),
    );
    w.edit_city(city, |c| {
        c.population = 5;
        c.weariness_amenities = 2;
        c.queue[0] = ProductionOrder {
            item,
            progress: price / 2,
            cost: price * 2,
            fraction: 0,
        };
        c.production_overflow = 500;
    });
    let mut sim = restore(&state);
    sim.execute(
        A,
        Command::Espionage(Order::Operate {
            spy: 1,
            mission: Mission::ListeningPost,
        }),
    )
    .unwrap();
    let mut sim = restore(sim.state());
    let data = view(&sim, A).city_intelligence(city).unwrap();
    let production = data.production.unwrap();
    assert_eq!(
        production.kind,
        ProductionType::Unit(UnitKind::Warrior, MilitaryFormation::Corps)
    );
    assert_eq!(production.progress_basis_points, 5000);
    assert_eq!(
        production.turns_remaining,
        economy::forecast_turns(
            r,
            sim.state(),
            sim.state().cities().get(city).unwrap(),
            item,
            0
        )
    );
    assert_eq!(data.amenities_needed, 3);
    assert_eq!(data.amenities, data.net_amenities + 3);
    sim.execute(A, Command::Espionage(Order::Recall { spy: 1 }))
        .unwrap();
    assert_eq!(view(&sim, A).city_intelligence(city), None);
}
