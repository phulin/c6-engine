use super::super::{governors::establish, pacts};
use super::*;
use c6_core::ImprovementKind;
use c6_core::ResourceKind;
use c6_rules::{
    GovernorKind::Amani,
    GovernorPromotion::{Affluence, ForeignInvestor},
};
use c6_sim::DiplomacyOrder;

fn stock(s: &GameState, id: PlayerId, k: ResourceKind) -> i32 {
    s.players().get(id).unwrap().strategic_amount(k)
}

fn imports(s: &GameState, id: PlayerId, k: ResourceKind) -> i32 {
    economy::luxuries::supply(stock_rules(), s, s.players().get(id).unwrap(), k)
        .unwrap()
        .imported
}

fn amenities(w: &mut WorldMut<'_>, id: PlayerId) -> i32 {
    economy::reconcile_luxury_amenities(w);
    w.state()
        .players()
        .get(id)
        .unwrap()
        .cities
        .iter()
        .map(|&city| i32::from(w.state().cities().get(city).unwrap().luxury_amenities))
        .sum()
}

#[test]
fn hattusa_uses_improvements_not_extraction_or_stock_and_checks_all_cities() {
    let r = stock_rules();
    let iron = ResourceKind::Iron;
    let deposit = r.resource(iron).extraction;
    scenario(&[Major, Major, Minor], |w| {
        found(w, A, 2);
        found(w, A, 9);
        found(w, B, 16);
        found(w, C, 22);
        effect(w, C, CityState::Hattusa);
        w.set_resource(plot(2), iron);
        w.set_resource(plot(10), iron);
        economy::collect_strategic_resources(w, A);
        assert_eq!(stock(w.state(), A, iron), 0);
        w.reveal_resource(A, c6_core::ResourceKind::new((iron.index()) as u16));
        economy::collect_strategic_resources(w, A);
        assert_eq!(stock(w.state(), A, iron), deposit + 2);
        w.set_improvement(plot(10), ImprovementKind::Mine);
        economy::collect_strategic_resources(w, A);
        assert_eq!(stock(w.state(), A, iron), 3 * deposit + 2);
        w.set_improvement_pillaged(plot(10), true);
        economy::collect_strategic_resources(w, A);
        assert_eq!(stock(w.state(), A, iron), 4 * deposit + 4);
        w.add_envoys(B, C, 3);
        economy::collect_strategic_resources(w, A);
        assert_eq!(stock(w.state(), A, iron), 5 * deposit + 4);
    });
}

#[test]
fn zanzibar_imports_two_six_city_luxuries_without_exportable_stock_or_map_deposits() {
    let r = stock_rules();
    let pair =
        ["cinnamon", "cloves"].map(|key| r.resources.iter().find(|k| k.key == key).unwrap().kind);
    scenario(&[Major, Major, Minor], |w| {
        for x in [1, 4, 7, 10, 13, 16, 19] {
            found(w, A, x);
        }
        found(w, B, 22);
        effect(w, C, CityState::Zanzibar);
        for k in pair {
            assert!(!r.distribution.iter().any(|d| d.kind == k));
            let supply =
                economy::luxuries::supply(r, w.state(), w.state().players().get(A).unwrap(), k)
                    .unwrap();
            assert_eq!((supply.available(), supply.imported), (0, 1));
        }
        assert_eq!(amenities(w, A), 12);
        pacts::agreement(w, A, B, Some(Alliance::Economic));
        w.set_alliance_points(A, B, 960);
        assert_eq!(amenities(w, B), 0);
        w.set_met(B, C);
        assert_eq!(amenities(w, B), 2);
        {
            w.push_congress_resolution(c6_sim::state::congress::Resolution {
                target: c6_sim::state::congress::Target::CityStates(CityState::Zanzibar.category()),
                support: false,
            });
        };
        assert_eq!(amenities(w, A), 0);
        assert_eq!(amenities(w, B), 0);
    });
}

#[test]
fn buenos_aires_only_allocates_domestic_bonus_types_once_and_never_exports_them() {
    let r = stock_rules();
    scenario(&[Major, Major, Minor], |w| {
        found(w, A, 3);
        found(w, A, 8);
        found(w, B, 13);
        found(w, C, 20);
        effect(w, C, CityState::BuenosAires);
        for x in [2, 4] {
            w.set_resource(plot(x), ResourceKind::Wheat);
            w.set_improvement(plot(x), ImprovementKind::Farm);
        }
        w.set_resource(plot(8), ResourceKind::Cattle);
        w.set_resource(plot(20), ResourceKind::Stone);
        assert_eq!(amenities(w, A), 2);
        assert!(
            economy::luxuries::supply(
                r,
                w.state(),
                w.state().players().get(A).unwrap(),
                ResourceKind::Wheat
            )
            .is_none()
        );
        w.set_improvement_pillaged(plot(2), true);
        assert_eq!(amenities(w, A), 2);
        w.set_improvement_pillaged(plot(4), true);
        assert_eq!(amenities(w, A), 1);
        w.add_envoys(B, C, 3);
        assert_eq!(amenities(w, A), 0);
    });
}

#[test]
fn amani_copies_independently_then_stacks_with_suzerainty_and_stops_on_departure() {
    let r = stock_rules();
    let gain = r.resource(ResourceKind::Iron).extraction;
    let (mut sim, (home, host)) = scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 2);
        found(w, B, 20);
        let host = found(w, C, 12);
        for id in [A, B] {
            w.set_met(id, C);
            {
                w.reveal_resource(
                    id,
                    c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                )
            };
        }
        w.add_envoys(B, C, 3);
        w.set_resource(plot(12), ResourceKind::Diamonds);
        w.set_resource(plot(13), ResourceKind::Iron);
        w.set_improvement(plot(13), ImprovementKind::Mine);
        establish(w, host, Amani, &[], 5);
        w.set_governor_titles(A, 2);
        (home, host)
    });
    assert_eq!(imports(sim.state(), A, ResourceKind::Diamonds), 0);
    for promotion in [Affluence, ForeignInvestor] {
        sim.execute(
            A,
            Command::Progression(ProgressionOrder::PromoteGovernor { promotion }),
        )
        .unwrap();
        assert_eq!(sim.state().cities().get(home).unwrap().luxury_amenities, 1);
    }
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let stocks = |s: &GameState| [A, B, C].map(|p| stock(s, p, ResourceKind::Iron));
    assert_eq!(imports(w.state(), A, ResourceKind::Diamonds), 1);
    economy::collect_strategic_resources(&mut w, C);
    let reported = |s: &GameState, id| {
        economy::stockpile::balances(r, s, s.players().get(id).unwrap())
            .into_iter()
            .find(|b| b.resource == ResourceKind::Iron)
            .unwrap()
            .city_states
    };
    assert_eq!(stocks(w.state()), [gain, gain, 0]);
    assert_eq!([A, B].map(|id| reported(w.state(), id)), [0, gain]);
    w.add_envoys(A, C, 2);
    assert_eq!(w.state().suzerain(C), Some(A));
    assert_eq!(imports(w.state(), A, ResourceKind::Diamonds), 2);
    assert_eq!(imports(w.state(), B, ResourceKind::Diamonds), 0);
    economy::collect_strategic_resources(&mut w, C);
    assert_eq!(stocks(w.state()), [3 * gain, gain, 0]);
    assert_eq!([A, B].map(|id| reported(w.state(), id)), [2 * gain, 0]);
    w.unassign_governor(A, host);
    assert_eq!(imports(w.state(), A, ResourceKind::Diamonds), 0);
    economy::collect_strategic_resources(&mut w, C);
    assert_eq!(stocks(w.state()), [3 * gain, 2 * gain, 0]);
}

#[test]
fn minor_borrows_only_current_patrons_reveals_and_forwards_only_new_strategics() {
    let r = stock_rules();
    let gain = r.resource(ResourceKind::Iron).extraction;
    let (mut sim, ()) = scenario(&[Major, Major, Minor], |w| {
        found(w, A, 2);
        found(w, B, 20);
        found(w, C, 12);
        for p in [A, B] {
            w.set_met(p, C);
            w.add_envoys(p, C, 2);
            w.set_envoys_available(p, 1);
        }
        {
            w.reveal_resource(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
            )
        };
        {
            w.set_resource_stock(
                C,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                7,
            )
        };
        w.set_resource(plot(12), ResourceKind::Iron);
    });
    let remembered =
        |s: &GameState| s.players().get(C).unwrap().remembered[plot(12).index()].resource;
    assert_eq!(remembered(sim.state()), ResourceKind::NONE);
    let order = Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: C });
    sim.execute(A, order.clone()).unwrap();
    // The patron supplies extraction eligibility, but joining its
    // visibility list does not refresh the donor's existing reports.
    assert_eq!(remembered(sim.state()), ResourceKind::NONE);
    let mut state = sim.snapshot();
    economy::collect_strategic_resources(
        &mut state.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
        C,
    );
    assert_eq!(stock(&state, C, ResourceKind::Iron), 7);
    assert_eq!(stock(&state, A, ResourceKind::Iron), gain);
    let mut sim = pacts::reload(&sim, B, 2);
    sim.execute(B, order).unwrap();
    assert_eq!(sim.state().suzerain(C), None);
    assert_eq!(remembered(sim.state()), ResourceKind::NONE);
}

#[test]
fn patron_research_and_elimination_change_fresh_minor_snapshots() {
    let (sim, ()) = scenario(&[Major, Major, Minor], |w| {
        found(w, A, 2);
        found(w, B, 20);
        found(w, C, 12);
        w.set_met(A, C);
        w.add_envoys(A, C, 3);
        w.set_resource(plot(12), ResourceKind::Iron);
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    {
        s.world_mut(&mut context).reveal_resource(
            A,
            c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
        )
    };
    assert_eq!(
        c6_sim::visibility::snapshot_plot_for_player(stock_rules(), &s, C, plot(12)).resource,
        ResourceKind::Iron
    );
    s.world_mut(&mut context).set_alive(A, false);
    assert_eq!(
        c6_sim::visibility::snapshot_plot_for_player(stock_rules(), &s, C, plot(12)).resource,
        ResourceKind::NONE
    );
}

#[test]
fn tied_envoys_end_borrowed_extraction_but_keep_an_existing_minor_report() {
    let r = stock_rules();
    let (mut sim, ()) = scenario(&[Major, Major, Minor], |w| {
        found(w, A, 2);
        found(w, B, 20);
        found(w, C, 12);
        for p in [A, B] {
            w.set_met(p, C);
        }
        w.add_envoys(A, C, 2);
        w.set_envoys_available(A, 1);
        w.add_envoys(B, C, 3);
        {
            w.reveal_resource(
                B,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
            )
        };
        w.set_resource(plot(12), ResourceKind::Iron);
    });
    let remembered =
        |s: &GameState| s.players().get(C).unwrap().remembered[plot(12).index()].resource;
    assert_eq!(remembered(sim.state()), ResourceKind::Iron);
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: C }),
    )
    .unwrap();
    let s = sim.state();
    assert_eq!(s.suzerain(C), None);
    assert!(!s.sees_resource(s.players().get(C).unwrap(), r.resource(ResourceKind::Iron)));
    assert_eq!(remembered(s), ResourceKind::Iron);
    assert_eq!(
        remembered(pacts::reload(&sim, B, 2).state()),
        ResourceKind::Iron
    );
}
