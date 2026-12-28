//! Both starting delegations on the README Duel. Scripted moves bring the
//! warriors together while both city centers are still outside live sight.
use c6_ai::{HeuristicPolicy, Policy};
use c6_core::{PlayerId, PlotId};
use c6_rules::{CityState, GovernorKind::Amani, GreatPersonClass::Scientist, Leader};
use c6_sim::{
    Command, DiplomacyOrder, MovementOrder, ProgressionOrder, Simulator, UnitOrder, economy,
    progression::great_people::{Currency, Order},
};
use c6_state::{
    DeltaLog, GameState, PlayerKind,
    income::{CENT, TICK},
    quests::Quest,
};
use c6_view::PlayerView;

const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);
const MOHENJO: PlayerId = PlayerId::new(2);
const BOLOGNA: PlayerId = PlayerId::new(3);

fn view(sim: &Simulator, a: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, a).unwrap()
}

fn restore(s: &GameState) -> Simulator {
    let bytes = bincode::serialize(s).unwrap();
    Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap()).with_runtime_verification(true)
}

fn issue(sim: &mut Simulator, cmd: Command) {
    sim.execute(sim.state().active_player(), cmd).unwrap();
}

fn finish(sim: &mut Simulator) {
    let actor = sim.state().active_player();
    let mut rng = sim.state().rng().policy;
    while view(sim, actor).player().kind == PlayerKind::Major
        && view(sim, actor).iter_obligations().next().is_some()
    {
        let cmd = HeuristicPolicy::new().choose_command(&view(sim, actor), &mut rng);
        issue(sim, cmd);
    }
    issue(sim, Command::EndTurn);
}

fn until(sim: &mut Simulator, actor: PlayerId) {
    for _ in 0..8 {
        finish(sim);
        if sim.state().active_player() == actor {
            return;
        }
    }
    panic!("missing turn for {actor:?}")
}

fn step(sim: &mut Simulator, to: u32) {
    let v = view(sim, sim.state().active_player());
    let unit = v
        .owned_units()
        .find(|(_, u)| u.kind == v.stock_ids().warrior)
        .unwrap()
        .0;
    issue(
        sim,
        Command::Movement(MovementOrder::MoveUnit {
            unit,
            to: PlotId::new(to),
        }),
    );
}

fn contact(sim: &mut Simulator, a: PlayerId, m: PlayerId, to: u32, quest: Quest) {
    let v = view(sim, a);
    assert_eq!(v.city_state(m), None);
    assert_eq!(v.effective_envoys(m), None);
    assert_eq!(v.remembered_city_state_centers(m).next(), None);
    let mut replay = restore(sim.state());
    step(sim, to);
    step(&mut replay, to);
    assert_eq!(sim.state(), replay.state());
    let v = view(sim, a);
    assert_eq!(v.effective_envoys(m), Some(1));
    assert_eq!(v.player().envoys_available, 0);
    assert_eq!(v.city_state_quest(m), Some(quest));
    let (plot, id) = v.remembered_city_state_centers(m).next().unwrap();
    assert_eq!(sim.state().players().get(m).unwrap().capital, id);
    assert!(!v.is_visible(plot));
    assert!(!v.iter_visible_foreign_cities().any(|c| c.id == id));
    for q in sim.state().board().geometry().neighborhood(plot, 1) {
        assert!(v.is_discovered(q));
    }
}

fn opening() -> Simulator {
    let mut sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
    .with_runtime_verification(true);
    let i = sim.stock_ids();
    for (actor, path) in [
        (ROME, &[695][..]),
        (QIN, &[494, 539]),
        (MOHENJO, &[516]),
        (BOLOGNA, &[499]),
    ] {
        let v = view(&sim, actor);
        let settler = v
            .owned_units()
            .find(|(_, u)| u.kind == i.settler)
            .unwrap()
            .0;
        let name = v.player().name.clone();
        issue(
            &mut sim,
            Command::Unit(UnitOrder::FoundCity { settler, name }),
        );
        for &to in path {
            step(&mut sim, to)
        }
        finish(&mut sim);
    }
    while sim.state().active_player() != ROME {
        finish(&mut sim)
    }
    step(&mut sim, 651);
    contact(
        &mut sim,
        ROME,
        MOHENJO,
        606,
        Quest::Inspiration(i.c_mysticism),
    );
    let rng = sim.state().rng().gameplay;
    assert_eq!((rng.call_count(), rng.seed()), (112, 3684228113));
    finish(&mut sim);
    step(&mut sim, 540);
    until(&mut sim, BOLOGNA);
    step(&mut sim, 498);
    until(&mut sim, QIN);
    contact(&mut sim, QIN, BOLOGNA, 541, Quest::SendTradeRoute);
    assert_eq!(
        view(&sim, ROME).city_state(MOHENJO),
        Some(CityState::MohenjoDaro)
    );
    assert_eq!(
        view(&sim, QIN).city_state(BOLOGNA),
        Some(CityState::Bologna)
    );
    sim
}

fn send(sim: &mut Simulator, city_state: PlayerId) {
    assert!(view(sim, sim.state().active_player()).can_send_envoy(city_state));
    issue(
        sim,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state }),
    );
}

#[test]
fn opening_quests_follow_the_actual_first_contacts() {
    let sim = opening();
    let s = sim.state();
    let rng = s.rng().gameplay;
    assert_eq!((rng.call_count(), rng.seed()), (123, 273032060));
    assert_eq!(
        s.quest(ROME, MOHENJO),
        Some(Quest::Inspiration(sim.stock_ids().c_mysticism))
    );
    assert_eq!(s.quest(QIN, BOLOGNA), Some(Quest::SendTradeRoute));
    assert_eq!(s.quests().active().len(), 2);
}

#[test]
fn first_contacts_quests_influence_and_city_bonuses() {
    let sim = opening();
    let i = sim.stock_ids();
    let mut s = sim.snapshot();
    let cost = view(&sim, ROME).technology_cost(i.wheel).unwrap();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    // This scenario tests expiration on research and fulfillment on
    // patronage. Only these two objectives change after the real meetings.
    rounds::assign(&mut w, ROME, MOHENJO, Quest::Eureka(i.wheel));
    rounds::assign(&mut w, QIN, BOLOGNA, Quest::Recruit(Scientist));
    let prereqs = w.state().technology_node(sim.rules().tech(i.wheel)).prereqs;
    let mut p = w.player_mut(ROME).unwrap();
    p.set_techs(prereqs);
    p.set_current_tech(Some(i.wheel));
    p.set_tech_progress_precise(i.wheel.index(), i64::from(cost) * CENT - TICK);
    p.set_envoys_available(2);
    drop(p);
    let city = view(&sim, QIN).player().capital;
    w.add_city_building(city, i.library);
    let mut p = w.player_mut(QIN).unwrap();
    p.set_gold(300_000);
    *p.influence_points_mut() = 9_950;
    drop(p);
    let mut sim = restore(&s);
    let person = s.great_people().offer(Scientist).unwrap().person;
    issue(
        &mut sim,
        Command::GreatPerson(Order::Patronize(person, Currency::Gold)),
    );
    assert_eq!(view(&sim, QIN).city_state_quest(BOLOGNA), None);
    assert_eq!(view(&sim, QIN).effective_envoys(BOLOGNA), Some(2));
    assert_eq!(view(&sim, QIN).player().envoys_available, 0);
    until(&mut sim, ROME);
    assert!(view(&sim, ROME).player().has_tech(i.wheel));
    assert_eq!(view(&sim, ROME).city_state_quest(MOHENJO), None);
    assert_eq!(view(&sim, ROME).effective_envoys(MOHENJO), Some(1));
    let housing = |sim: &Simulator| {
        economy::city_housing(sim.rules(), sim.state(), view(sim, ROME).player().capital)
    };
    let before = housing(&sim);
    send(&mut sim, MOHENJO);
    assert_eq!(housing(&sim), before);
    send(&mut sim, MOHENJO);
    assert_eq!(housing(&sim), before + 2);
    until(&mut sim, QIN);
    let p = view(&sim, QIN).player();
    assert_eq!((p.influence_points, p.envoys_available), (50, 1));
    assert_eq!(p.gp_earned[Scientist as usize], 100);
    send(&mut sim, BOLOGNA);
    assert_eq!(sim.state().suzerain(BOLOGNA), Some(QIN));
    until(&mut sim, QIN);
    assert_eq!(view(&sim, QIN).player().gp_earned[Scientist as usize], 200);
    assert_eq!(
        sim.state().quests().previous(QIN, BOLOGNA),
        Some(Quest::Recruit(Scientist))
    );
    assert_eq!(sim.state().quests().previous(ROME, MOHENJO), None);
}

#[test]
fn recalled_information_and_war() {
    let sim = opening();
    let (plot, city) = view(&sim, QIN)
        .remembered_city_state_centers(BOLOGNA)
        .next()
        .unwrap();
    let mut log = DeltaLog::new();
    let mut s = sim.snapshot();
    s.world_mut(&mut log).transfer_city(city, ROME);
    let changed = restore(&s);
    assert_eq!(
        view(&changed, QIN)
            .remembered_city_state_centers(BOLOGNA)
            .next(),
        Some((plot, city))
    );
    let mut sim = restore(sim.state());
    issue(
        &mut sim,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: BOLOGNA }),
    );
    let v = view(&sim, QIN);
    assert_eq!(v.city_state_quest(BOLOGNA), None);
    assert_eq!(v.effective_envoys(BOLOGNA), Some(0));
    assert!(v.is_at_war(BOLOGNA));
    assert!(!v.can_assign_governor(Amani, city));
}

#[test]
fn fogged_post_levy_expiry_and_rival_takeover() {
    let sim = opening();
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    // Stage Rome on the hill where Qin met Bologna. Recompute actual
    // contact, without touching diplomacy or filling the quest log.
    let warrior = |id| {
        view(&sim, id)
            .owned_units()
            .find(|(_, u)| u.kind == sim.stock_ids().warrior)
            .unwrap()
            .0
    };
    w.move_unit(warrior(QIN), PlotId::new(493));
    w.move_unit(warrior(ROME), PlotId::new(541));
    w.player_mut(QIN).unwrap().set_governor_titles(1);
    w.player_mut(ROME).unwrap().set_envoys_available(4);
    let mut runtime = c6_sim::SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(sim.rules(), &mut w, &mut runtime);
    let mut sim = restore(&s);
    assert_eq!(view(&sim, ROME).effective_envoys(BOLOGNA), Some(0));
    assert!(view(&sim, ROME).city_state_quest(BOLOGNA).is_some());
    let v = view(&sim, QIN);
    let (plot, city) = v.remembered_city_state_centers(BOLOGNA).next().unwrap();
    assert!(!v.is_visible(plot));
    assert!(v.can_assign_governor(Amani, city));
    issue(
        &mut sim,
        Command::Progression(ProgressionOrder::AssignGovernor {
            governor: Amani,
            city,
        }),
    );
    for _ in 0..5 {
        let v = view(&sim, QIN);
        assert_eq!(v.effective_envoys(BOLOGNA), Some(1));
        assert_eq!(v.levy_cost(BOLOGNA), None);
        until(&mut sim, QIN);
    }
    let v = view(&sim, QIN);
    assert_eq!(v.effective_envoys(BOLOGNA), Some(3));
    assert!(v.is_visible(plot));
    let cost = v.levy_cost(BOLOGNA).unwrap();
    assert_eq!(cost, 8_000);
    let mut s = sim.snapshot();
    let levy = Command::Diplomacy(DiplomacyOrder::Levy {
        city_state: BOLOGNA,
    });
    s.world_mut(&mut log)
        .player_mut(QIN)
        .unwrap()
        .set_gold(cost);
    assert!(restore(&s).validate(QIN, &levy).is_err());
    s.world_mut(&mut log)
        .player_mut(QIN)
        .unwrap()
        .set_gold_precise(cost * CENT + TICK);
    let mut sim = restore(&s);
    issue(&mut sim, levy);
    assert_eq!(view(&sim, QIN).player().gold_precise(), TICK);
    let army = &sim.state().diplomacy().levies()[0];
    assert_eq!(army.units.len(), 2);
    assert_eq!(army.expires, sim.state().turn() + 29);
    let survivors = army.units.clone();
    let returned = |sim: &Simulator| {
        assert!(sim.state().diplomacy().levies().is_empty());
        for &u in &survivors {
            assert!(sim.state().units().get(u).is_none())
        }
        assert_eq!(
            view(sim, BOLOGNA)
                .owned_units()
                .filter(|(_, u)| u.kind == sim.stock_ids().warrior)
                .count(),
            2
        );
    };
    // The last tick belongs to the provider, after Mohenjo's turn.
    let mut end = sim.snapshot();
    end.world_mut(&mut log).set_turn(army.expires);
    let mut expiration = restore(&end);
    until(&mut expiration, MOHENJO);
    assert_eq!(expiration.state().diplomacy().levies().len(), 1);
    let mut replay = restore(expiration.state());
    finish(&mut expiration);
    finish(&mut replay);
    assert_eq!(expiration.state(), replay.state());
    returned(&expiration);
    assert_eq!(expiration.state().suzerain(BOLOGNA), Some(QIN));
    // A tie returns both warriors immediately, before a new suzerain.
    until(&mut sim, ROME);
    for _ in 0..2 {
        send(&mut sim, BOLOGNA);
    }
    assert_eq!(sim.state().suzerain(BOLOGNA), Some(QIN));
    send(&mut sim, BOLOGNA);
    returned(&sim);
    assert_eq!(sim.state().suzerain(BOLOGNA), None);
    assert!(!view(&sim, QIN).is_visible(plot));
    send(&mut sim, BOLOGNA);
    assert_eq!(sim.state().suzerain(BOLOGNA), Some(ROME));
    assert!(view(&sim, ROME).is_visible(plot));
    assert_eq!(view(&sim, ROME).levy_cost(BOLOGNA), Some(cost));
}

#[test]
fn meeting_before_settlement_awards_the_envoy_without_surveying_a_future_city() {
    let sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    // Put the same patrols one step before contact while Bologna still
    // has its starting Settler. The visibility survey is a one-time event.
    for (a, to) in [(BOLOGNA, 498), (QIN, 540)] {
        let unit = view(&sim, a)
            .owned_units()
            .find(|(_, u)| u.kind == sim.stock_ids().warrior)
            .unwrap()
            .0;
        w.move_unit(unit, PlotId::new(to));
    }
    let mut runtime = c6_sim::SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(sim.rules(), &mut w, &mut runtime);
    let mut sim = restore(&s);
    until(&mut sim, QIN);
    assert!(!view(&sim, QIN).has_met(BOLOGNA));
    step(&mut sim, 541);
    let v = view(&sim, QIN);
    assert_eq!(v.effective_envoys(BOLOGNA), Some(1));
    let quest = v.city_state_quest(BOLOGNA).unwrap();
    assert_eq!(v.remembered_city_state_centers(BOLOGNA).next(), None);
    until(&mut sim, BOLOGNA);
    let (settler, unit) = view(&sim, BOLOGNA)
        .owned_units()
        .find(|(_, u)| u.kind == sim.stock_ids().settler)
        .unwrap();
    let plot = unit.plot;
    issue(
        &mut sim,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        }),
    );
    let v = view(&sim, QIN);
    assert!(!v.is_discovered(plot));
    assert_eq!(v.remembered_city_state_centers(BOLOGNA).next(), None);
    assert_eq!(v.city_state_quest(BOLOGNA), Some(quest));
    assert_eq!(v.effective_envoys(BOLOGNA), Some(1));
}

#[path = "duel_minors/rounds.rs"]
mod rounds;
#[path = "duel_minors/sight.rs"]
mod sight;
