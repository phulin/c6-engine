#[path = "intelligence.rs"]
mod intelligence;
use super::{pacts::reload, *};
use c6_rules::DistrictRole;
use c6_sim::{DiplomacyOrder as Order, diplomacy, progression};
use c6_sim::state::diplomacy::{
    DiplomaticMission::{self, *},
    Representation,
};

fn setup(embassy: bool) -> Simulator {
    scenario(&[PlayerKind::Major; 3], |w| {
        let (r, ids) = stock_rules();
        found(w, A, 2);
        let host = found(w, B, 12);
        found(w, C, 21);
        w.set_met(A, B);
        w.set_met(B, C);
        for id in [A, B, C] {
            w.player_mut(id).unwrap().set_gold(10000);
        }
        if embassy {
            w.player_mut(A)
                .unwrap()
                .insert_civic(ids.c_diplomatic_service);
        }
        let kind = r
            .districts
            .iter()
            .find(|d| d.role == DistrictRole::DiplomaticQuarter)
            .unwrap()
            .kind;
        economy::complete_item(
            r,
            w,
            host,
            c6_sim::state::ProductionItem::District {
                kind,
                plot: plot(11),
            },
        );
    })
    .0
}

fn view(sim: &Simulator, id: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, id).unwrap()
}
fn offer(target: PlayerId, mission: DiplomaticMission) -> Command {
    Command::Diplomacy(Order::OfferMission { target, mission })
}
fn reply(sender: PlayerId, accept: bool) -> Command {
    Command::Diplomacy(Order::AnswerMission { sender, accept })
}
fn gold(sim: &Simulator, id: PlayerId) -> i64 {
    sim.state().players().get(id).unwrap().gold
}

#[test]
fn proposals_are_directional_and_transfer_only_on_funded_acceptance() {
    let mut sim = setup(false);
    assert_eq!(view(&sim, A).available_mission(B), Some(Delegation));
    assert_eq!(view(&sim, A).available_mission(C), None);
    assert!(sim.execute(A, offer(B, Embassy)).is_err());
    sim.execute(A, offer(B, Delegation)).unwrap();
    assert!(sim.execute(A, offer(B, Delegation)).is_err());
    assert_eq!(view(&sim, A).diplomatic_visibility(B), Some(0));
    assert_eq!(gold(&sim, A), 10000);
    let mut host = reload(&sim, B, 1);
    assert_eq!(view(&host, B).incoming_mission(A), Some(Delegation));
    assert!(host.execute(B, reply(C, true)).is_err());
    host.execute(B, reply(A, false)).unwrap();
    assert_eq!(gold(&host, B), 10000);
    assert_eq!(view(&host, A).available_mission(B), Some(Delegation));
    let mut state = reload(&sim, B, 1).snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .player_mut(A)
        .unwrap()
        .set_gold(2499);
    let mut broke = Simulator::from_snapshot(state).with_runtime_verification(true);
    broke.execute(B, reply(A, true)).unwrap();
    assert_eq!(gold(&broke, B), 10000);
    assert_eq!(view(&broke, B).incoming_mission(A), None);
    assert_eq!(view(&broke, A).available_mission(B), None);
    let mut host = reload(&sim, B, 1);
    host.execute(B, reply(A, true)).unwrap();
    assert_eq!((gold(&host, A), gold(&host, B)), (7500, 12500));
    assert_eq!(view(&host, A).diplomatic_visibility(B), Some(1));
    assert_eq!(view(&host, B).diplomatic_visibility(A), Some(0));
    assert!(!view(&host, A).is_discovered(plot(12)));
    assert_eq!(view(&host, B).available_mission(A), Some(Delegation));
    assert_eq!(view(&host, A).available_mission(B), None);
}

#[test]
fn embassy_surveys_only_the_capital_ring_and_war_closes_both_missions() {
    let mut sim = setup(true);
    assert!(sim.execute(A, offer(B, Delegation)).is_err());
    sim.execute(A, offer(B, Embassy)).unwrap();
    let mut host = reload(&sim, B, 2);
    host.execute(B, reply(A, true)).unwrap();
    assert_eq!((gold(&host, A), gold(&host, B)), (5000, 15000));
    assert_eq!(view(&host, A).diplomatic_visibility(B), Some(1));
    for p in host.state().board().geometry().neighborhood(plot(12), 1) {
        assert!(view(&host, A).is_discovered(p));
        assert!(!view(&host, A).is_visible(p));
    }
    assert!(!view(&host, A).is_discovered(plot(10)));
    host.execute(B, offer(A, Delegation)).unwrap();
    let mut sim = reload(&host, A, 32);
    sim.execute(A, reply(B, true)).unwrap();
    assert_eq!(
        view(&sim, A).relation(B).unwrap().representation,
        Representation::Present(Embassy)
    );
    sim.execute(A, Command::Diplomacy(Order::DeclareWar { target: B }))
        .unwrap();
    for (actor, target) in [(A, B), (B, A)] {
        assert_eq!(
            view(&sim, actor).relation(target).unwrap().representation,
            Representation::None
        );
        assert_eq!(view(&sim, actor).diplomatic_visibility(target), Some(0));
        assert_eq!(view(&sim, actor).available_mission(target), None);
    }
    assert!(view(&sim, A).is_discovered(plot(12)));
}

#[test]
fn diplomatic_service_clears_only_the_senders_delegations_on_either_completion_path() {
    let mut sim = setup(false);
    sim.execute(A, offer(B, Delegation)).unwrap();
    let mut host = reload(&sim, B, 1);
    host.execute(B, reply(A, true)).unwrap();
    host.execute(B, offer(A, Delegation)).unwrap();
    let mut sim = reload(&host, A, 2);
    sim.execute(A, reply(B, true)).unwrap();
    let civic = sim.stock_ids().c_diplomatic_service;
    let def = sim.rules().civic(civic);
    let cost = progression::scaled_research_cost(
        sim.state().civic_node(def).cost,
        def.era,
        sim.state().world_era(),
    );
    for boost in [false, true] {
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let mut player = w.player_mut(A).unwrap();
        player.set_current_civic(Some(civic));
        if boost {
            player.civic_progress_mut()[civic.index()] = cost - 1;
            assert!(progression::boost_civic(sim.rules(), &mut w, A, civic));
        } else {
            assert_eq!(
                progression::credit_culture(sim.rules(), &mut w, A, cost),
                Some(civic)
            );
        }
        let after = Simulator::from_snapshot(s);
        assert_eq!(view(&after, A).available_mission(B), Some(Embassy));
        assert_eq!(view(&after, A).diplomatic_visibility(B), Some(0));
        assert_eq!(view(&after, B).diplomatic_visibility(A), Some(1));
    }
}

#[test]
fn diplomatic_quarter_counts_incoming_missions_only_while_operating() {
    let mut sim = setup(true);
    sim.execute(A, offer(B, Embassy)).unwrap();
    let mut third = reload(&sim, C, 1);
    third.execute(C, offer(B, Delegation)).unwrap();
    let mut host = reload(&third, B, 1);
    host.execute(B, reply(A, true)).unwrap();
    host.execute(B, reply(C, true)).unwrap();
    let mut s = host.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let gain = |w: &mut WorldMut<'_>| {
        let before = w.state().players().get(B).unwrap().diplomatic_favor;
        diplomacy::settle_influence(w, B);
        w.state().players().get(B).unwrap().diplomatic_favor - before
    };
    let active = gain(&mut w);
    w.player_mut(C).unwrap().set_alive(false);
    assert_eq!(gain(&mut w), active - 1);
    let id = w.state().board().district(plot(11)).unwrap();
    w.edit_district(id, |d| d.pillaged = true);
    assert_eq!(gain(&mut w), active - 2);
}
