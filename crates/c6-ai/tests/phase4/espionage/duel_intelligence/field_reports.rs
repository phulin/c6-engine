use super::*;
use c6_core::DistrictKind;
use c6_sim::state::espionage::Station;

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
fn counterspy_is_named_only_during_pursuit_and_does_not_change_the_briefing() {
    let mut sim = restore(&setup());
    dispatch(&mut sim, A, B);
    until(&mut sim, 8, A);
    let mission = Mission::FomentUnrest;
    let report =
        c6_sim::espionage::mission_briefing(sim.rules(), sim.state(), A, 0, mission).unwrap();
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
    assert_eq!(
        c6_sim::espionage::guarding_spy(sim.rules(), sim.state(), B, site),
        Some(0)
    );
    assert_eq!(
        c6_sim::espionage::guarding_spy(sim.rules(), sim.state(), A, site),
        None
    );
    let mut state = sim.snapshot();
    state.world_mut(&mut context).set_active_player(A);
    let mut sim = restore(&state);
    assert_eq!(
        c6_sim::espionage::mission_briefing(sim.rules(), sim.state(), A, 0, mission),
        Some(report)
    );
    sim.execute(A, operate(mission)).unwrap();
    assert_eq!(
        c6_sim::espionage::pursuing_spy(sim.rules(), sim.state(), A, 0),
        None
    );
    assert_eq!(
        c6_sim::espionage::mission_briefing(sim.rules(), sim.state(), A, 0, mission),
        None
    );
    let mut state = sim.snapshot();
    // A roll of eleven would give an exposed success without the guard.
    state
        .world_mut(&mut context)
        .set_gameplay_rng(roll_seed(108..135));
    let sim = advance(state, 16);
    let mut sim = restore(sim.state());
    assert_eq!(
        view(&sim, A).player().espionage.missions()[0].initial,
        Outcome::MustEscape
    );
    assert_eq!(
        c6_sim::espionage::pursuing_spy(sim.rules(), sim.state(), A, 0),
        Some(name)
    );
    assert_eq!(
        c6_sim::espionage::pursuing_spy(sim.rules(), sim.state(), B, 0),
        None
    );
    let mut cancelled = sim.snapshot();
    cancelled.world_mut(&mut context).set_active_player(B);
    let mut cancelled = restore(&cancelled);
    cancelled
        .execute(B, Command::Espionage(Order::Recall { spy: 0 }))
        .unwrap();
    assert_eq!(
        c6_sim::espionage::pursuing_spy(cancelled.rules(), cancelled.state(), A, 0),
        None
    );
    sim.execute(
        A,
        Command::Espionage(Order::Escape {
            spy: 0,
            route: DistrictKind::CityCenter,
        }),
    )
    .unwrap();
    assert_eq!(
        c6_sim::espionage::pursuing_spy(sim.rules(), sim.state(), A, 0),
        None
    );
    assert_eq!(
        c6_sim::espionage::guarding_spy(sim.rules(), sim.state(), B, site),
        Some(0)
    );
    assert!(view(&sim, B).player().espionage.missions().is_empty());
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
    assert_eq!(
        c6_sim::espionage::guarding_spy(sim.rules(), sim.state(), A, near),
        Some(0)
    );
    assert_eq!(
        c6_sim::espionage::guarding_spy(sim.rules(), sim.state(), A, own),
        None
    );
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
    assert_eq!(
        c6_sim::espionage::guarding_spy(sim.rules(), sim.state(), A, near),
        Some(0)
    );
    assert_eq!(
        c6_sim::espionage::guarding_spy(sim.rules(), sim.state(), A, own),
        Some(0)
    );
    assert_eq!(
        c6_sim::espionage::guarding_spy(sim.rules(), sim.state(), A, far),
        None
    );
}
