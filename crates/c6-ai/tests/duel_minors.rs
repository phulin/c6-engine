//! Both starting delegations on the README Duel. Scripted moves bring the
//! warriors together while both city centers are still outside live sight.
use c6_ai::{HeuristicPolicy, Policy};
use c6_core::{BuildingKind, TechKind, UnitKind};
use c6_core::{PlayerId, PlotId};
use c6_rules::{CityState, GovernorKind::Amani, GreatPersonClass::Scientist, Leader};
use c6_sim::state::{
    GameState, PlayerKind,
    income::{CENT, TICK},
    quests::Quest,
};
use c6_sim::{
    Command, DiplomacyOrder, MovementOrder, ProgressionOrder, Simulator, UnitOrder, economy,
    progression::great_people::{Currency, Order},
};
use c6_view::PlayerView;

const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);
const AYUTTHAYA: PlayerId = PlayerId::new(2);
const ZANZIBAR: PlayerId = PlayerId::new(3);

fn view(sim: &Simulator, a: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, a).unwrap()
}

fn restore(s: &GameState) -> Simulator {
    let bytes = bincode::serialize(s).unwrap();
    Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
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
        .find(|(_, u)| u.kind == UnitKind::Warrior)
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
    assert_eq!(
        sim.state()
            .players()
            .get(m)
            .filter(|_| m == a || v.has_met(m))
            .and_then(|p| p.city_state),
        None
    );
    assert_eq!(
        v.has_met(m).then(|| sim.state().effective_envoys(a, m)),
        None
    );
    assert_eq!(remembered_center(&v, m), None);
    let mut replay = restore(sim.state());
    step(sim, to);
    step(&mut replay, to);
    assert_eq!(sim.state(), replay.state());
    let v = view(sim, a);
    assert_eq!(
        v.has_met(m).then(|| sim.state().effective_envoys(a, m)),
        Some(1)
    );
    assert_eq!(v.player().envoys_available, 0);
    assert_eq!(
        v.has_met(m).then(|| sim.world().quest(a, m)).flatten(),
        Some(quest)
    );
    let (plot, id) = remembered_center(&v, m).unwrap();
    assert_eq!(sim.state().players().get(m).unwrap().capital, id);
    assert!(!v.is_visible(plot));
    assert!(!v.iter_visible_foreign_cities().any(|c| c.id == id));
    for q in sim.state().board().geometry().neighborhood(plot, 1) {
        assert!(v.is_discovered(q));
    }
}

fn settle_and_approach(sim: &mut Simulator, first_minor: PlayerId) {
    for (actor, path) in [
        (ROME, &[695][..]),
        (QIN, &[494, 539]),
        (first_minor, &[516]),
        (ZANZIBAR, &[499]),
    ] {
        let v = view(sim, actor);
        let settler = v
            .owned_units()
            .find(|(_, u)| u.kind == UnitKind::Settler)
            .unwrap()
            .0;
        let name = v.player().name.clone();
        issue(sim, Command::Unit(UnitOrder::FoundCity { settler, name }));
        for &to in path {
            step(sim, to)
        }
        finish(sim);
    }
    while sim.state().active_player() != ROME {
        finish(sim)
    }
    step(sim, 651);
}

fn opening() -> Simulator {
    let mut sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    settle_and_approach(&mut sim, AYUTTHAYA);
    contact(
        &mut sim,
        ROME,
        AYUTTHAYA,
        606,
        Quest::Eureka(TechKind::BronzeWorking),
    );
    let rng = sim.state().rng().gameplay;
    assert_eq!((rng.call_count(), rng.seed()), (927, 3344647880));
    finish(&mut sim);
    step(&mut sim, 540);
    until(&mut sim, ZANZIBAR);
    step(&mut sim, 498);
    until(&mut sim, QIN);
    contact(
        &mut sim,
        QIN,
        ZANZIBAR,
        541,
        Quest::TrainUnit(UnitKind::Galley),
    );
    assert_eq!(
        sim.state()
            .players()
            .get(AYUTTHAYA)
            .filter(|_| AYUTTHAYA == ROME || view(&sim, ROME).has_met(AYUTTHAYA))
            .and_then(|p| p.city_state),
        Some(CityState::Ayutthaya)
    );
    assert_eq!(
        sim.state()
            .players()
            .get(ZANZIBAR)
            .filter(|_| ZANZIBAR == QIN || view(&sim, QIN).has_met(ZANZIBAR))
            .and_then(|p| p.city_state),
        Some(CityState::Zanzibar)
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
    assert_eq!((rng.call_count(), rng.seed()), (939, 155373836));
    assert_eq!(
        s.quest(ROME, AYUTTHAYA),
        Some(Quest::Eureka(TechKind::BronzeWorking))
    );
    assert_eq!(
        s.quest(QIN, ZANZIBAR),
        Some(Quest::TrainUnit(UnitKind::Galley))
    );
    assert_eq!(s.quests().active().len(), 2);
}

#[test]
fn first_contacts_quests_influence_and_city_bonuses() {
    let sim = opening();
    let mut s = sim.snapshot();
    let cost = view(&sim, ROME).technology_cost(TechKind::Wheel).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // This scenario tests expiration on research and fulfillment on
    // patronage. Only these two objectives change after the real meetings.
    rounds::assign(&mut w, ROME, AYUTTHAYA, Quest::Eureka(TechKind::Wheel));
    rounds::assign(&mut w, QIN, ZANZIBAR, Quest::Recruit(Scientist));
    let prereqs = w
        .state()
        .technology_node(sim.rules().tech(TechKind::Wheel))
        .prereqs;
    w.edit_player(ROME, |p| {
        p.set_techs(prereqs);
        p.set_current_tech(Some(TechKind::Wheel));
        p.set_tech_progress_precise(TechKind::Wheel.index(), i64::from(cost) * CENT - TICK);
        p.set_envoys_available(2);
    });

    let city = view(&sim, QIN).player().capital;
    w.add_city_building(city, BuildingKind::Library);
    w.edit_player(QIN, |p| {
        p.set_gold(300_000);
        p.influence_points = 9_950;
    });

    let mut sim = restore(&s);
    let person = s.great_people().offer(Scientist).unwrap().person;
    issue(
        &mut sim,
        Command::GreatPerson(Order::Patronize(person, Currency::Gold)),
    );
    assert_eq!(
        view(&sim, QIN)
            .has_met(ZANZIBAR)
            .then(|| sim.world().quest(QIN, ZANZIBAR))
            .flatten(),
        None
    );
    assert_eq!(
        view(&sim, QIN)
            .has_met(ZANZIBAR)
            .then(|| sim.state().effective_envoys(QIN, ZANZIBAR)),
        Some(2)
    );
    assert_eq!(view(&sim, QIN).player().envoys_available, 0);
    until(&mut sim, ROME);
    assert!(view(&sim, ROME).player().has_tech(TechKind::Wheel));
    assert_eq!(
        view(&sim, ROME)
            .has_met(AYUTTHAYA)
            .then(|| sim.world().quest(ROME, AYUTTHAYA))
            .flatten(),
        None
    );
    assert_eq!(
        view(&sim, ROME)
            .has_met(AYUTTHAYA)
            .then(|| sim.state().effective_envoys(ROME, AYUTTHAYA)),
        Some(1)
    );
    send(&mut sim, AYUTTHAYA);
    assert_eq!(sim.state().suzerain(AYUTTHAYA), None);
    send(&mut sim, AYUTTHAYA);
    assert_eq!(sim.state().suzerain(AYUTTHAYA), Some(ROME));
    until(&mut sim, QIN);
    let p = view(&sim, QIN).player();
    assert_eq!((p.influence_points, p.envoys_available), (50, 1));
    assert_eq!(p.gp_earned[Scientist as usize], 100);
    let spices = |sim: &Simulator| {
        let v = view(sim, QIN);
        ["cinnamon", "cloves"].map(|key| {
            let resource = v.rules().resources.iter().find(|r| r.key == key).unwrap();
            v.luxury_supply(resource.kind).unwrap().imported
        })
    };
    assert_eq!(spices(&sim), [0, 0]);
    send(&mut sim, ZANZIBAR);
    assert_eq!(sim.state().suzerain(ZANZIBAR), Some(QIN));
    assert_eq!(spices(&sim), [1, 1]);
    until(&mut sim, QIN);
    assert_eq!(view(&sim, QIN).player().gp_earned[Scientist as usize], 100);
    assert_eq!(
        sim.state().quests().previous(QIN, ZANZIBAR),
        Some(Quest::Recruit(Scientist))
    );
    assert_eq!(sim.state().quests().previous(ROME, AYUTTHAYA), None);
}

#[test]
fn bologna_doubles_the_library_scientist_point_at_three_envoys() {
    let bologna = PlayerId::new(3);
    let mut sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            minors: c6_sim::CityStateSelection {
                seats: &[Some(CityState::Ayutthaya), Some(CityState::Bologna)],
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    until(&mut sim, QIN);
    let settler = view(&sim, QIN)
        .owned_units()
        .find(|(_, u)| u.kind == UnitKind::Settler)
        .unwrap()
        .0;
    issue(
        &mut sim,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        }),
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_city_building(view(&sim, QIN).player().capital, BuildingKind::Library);
    w.set_met(QIN, bologna);
    w.add_envoys(QIN, bologna, 2);
    w.edit_player(QIN, |player| player.set_envoys_available(1));
    let mut sim = restore(&s);
    until(&mut sim, QIN);
    assert_eq!(view(&sim, QIN).player().gp_earned[Scientist as usize], 100);
    send(&mut sim, bologna);
    until(&mut sim, QIN);
    assert_eq!(view(&sim, QIN).player().gp_earned[Scientist as usize], 200);
}

#[test]
fn mohenjo_daro_grants_coastal_rome_fresh_water_housing_at_three_envoys() {
    let mohenjo = PlayerId::new(2);
    let mut sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            minors: c6_sim::CityStateSelection {
                seats: &[Some(CityState::MohenjoDaro), Some(CityState::Zanzibar)],
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    settle_and_approach(&mut sim, mohenjo);
    step(&mut sim, 606);
    assert_eq!(
        view(&sim, ROME)
            .has_met(mohenjo)
            .then(|| sim.state().effective_envoys(ROME, mohenjo)),
        Some(1)
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_player(ROME, |player| player.set_envoys_available(2));
    let mut sim = restore(&s);
    let housing = |sim: &Simulator| {
        economy::city_housing(sim.rules(), sim.state(), view(sim, ROME).player().capital)
    };
    let before = housing(&sim);
    send(&mut sim, mohenjo);
    assert_eq!(housing(&sim), before);
    send(&mut sim, mohenjo);
    assert_eq!(housing(&sim), before + 2);
}

#[test]
fn recalled_information_and_war() {
    let sim = opening();
    let (plot, city) = remembered_center(&view(&sim, QIN), ZANZIBAR).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut s = sim.snapshot();
    s.world_mut(&mut context).transfer_city(city, ROME);
    let changed = restore(&s);
    assert_eq!(
        remembered_center(&view(&changed, QIN), ZANZIBAR),
        Some((plot, city))
    );
    let mut sim = restore(sim.state());
    issue(
        &mut sim,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: ZANZIBAR }),
    );
    let v = view(&sim, QIN);
    assert_eq!(
        v.has_met(ZANZIBAR)
            .then(|| sim.world().quest(QIN, ZANZIBAR))
            .flatten(),
        None
    );
    assert_eq!(
        v.has_met(ZANZIBAR)
            .then(|| sim.state().effective_envoys(QIN, ZANZIBAR)),
        Some(0)
    );
    assert!(v.is_at_war(ZANZIBAR));
    assert!(!v.can_assign_governor(Amani, city));
}

#[test]
fn fogged_post_levy_expiry_and_rival_takeover() {
    let sim = opening();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // Stage Rome on the hill where Qin met Zanzibar. Recompute actual
    // contact, without touching diplomacy or filling the quest log.
    let warrior = |id| {
        view(&sim, id)
            .owned_units()
            .find(|(_, u)| u.kind == UnitKind::Warrior)
            .unwrap()
            .0
    };
    w.move_unit(warrior(QIN), PlotId::new(493));
    w.move_unit(warrior(ROME), PlotId::new(541));
    w.edit_player(QIN, |player| player.set_governor_titles(1));
    w.edit_player(ROME, |player| player.set_envoys_available(4));
    c6_sim::visibility::refresh_all(&mut w);
    let mut sim = restore(&s);
    assert_eq!(
        view(&sim, ROME)
            .has_met(ZANZIBAR)
            .then(|| sim.state().effective_envoys(ROME, ZANZIBAR)),
        Some(0)
    );
    assert!(
        view(&sim, ROME)
            .has_met(ZANZIBAR)
            .then(|| sim.world().quest(ROME, ZANZIBAR))
            .flatten()
            .is_some()
    );
    let v = view(&sim, QIN);
    let (plot, city) = remembered_center(&v, ZANZIBAR).unwrap();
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
        assert_eq!(
            v.has_met(ZANZIBAR)
                .then(|| sim.state().effective_envoys(QIN, ZANZIBAR)),
            Some(1)
        );
        assert_eq!(
            c6_sim::diplomacy::levy::cost(sim.rules(), sim.state(), QIN, ZANZIBAR),
            None
        );
        until(&mut sim, QIN);
    }
    let v = view(&sim, QIN);
    assert_eq!(
        v.has_met(ZANZIBAR)
            .then(|| sim.state().effective_envoys(QIN, ZANZIBAR)),
        Some(3)
    );
    assert!(v.is_visible(plot));
    let cost = c6_sim::diplomacy::levy::cost(sim.rules(), sim.state(), QIN, ZANZIBAR).unwrap();
    assert_eq!(cost, 8_000);
    let mut s = sim.snapshot();
    let levy = Command::Diplomacy(DiplomacyOrder::Levy {
        city_state: ZANZIBAR,
    });
    s.world_mut(&mut context)
        .edit_player(QIN, |player| player.set_gold(cost));
    assert!(restore(&s).validate(QIN, &levy).is_err());
    s.world_mut(&mut context)
        .edit_player(QIN, |player| player.set_gold_precise(cost * CENT + TICK));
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
            view(sim, ZANZIBAR)
                .owned_units()
                .filter(|(_, u)| u.kind == UnitKind::Warrior)
                .count(),
            2
        );
    };
    // The last tick belongs to the provider, after Ayutthaya's turn.
    let mut end = sim.snapshot();
    end.world_mut(&mut context).set_turn(army.expires);
    let mut expiration = restore(&end);
    until(&mut expiration, AYUTTHAYA);
    assert_eq!(expiration.state().diplomacy().levies().len(), 1);
    let mut replay = restore(expiration.state());
    finish(&mut expiration);
    finish(&mut replay);
    assert_eq!(expiration.state(), replay.state());
    returned(&expiration);
    assert_eq!(expiration.state().suzerain(ZANZIBAR), Some(QIN));
    // A tie returns both warriors immediately, before a new suzerain.
    until(&mut sim, ROME);
    for _ in 0..2 {
        send(&mut sim, ZANZIBAR);
    }
    assert_eq!(sim.state().suzerain(ZANZIBAR), Some(QIN));
    send(&mut sim, ZANZIBAR);
    returned(&sim);
    assert_eq!(sim.state().suzerain(ZANZIBAR), None);
    assert!(!view(&sim, QIN).is_visible(plot));
    send(&mut sim, ZANZIBAR);
    assert_eq!(sim.state().suzerain(ZANZIBAR), Some(ROME));
    assert!(view(&sim, ROME).is_visible(plot));
    assert_eq!(
        c6_sim::diplomacy::levy::cost(sim.rules(), sim.state(), ROME, ZANZIBAR),
        Some(cost)
    );
}

#[test]
fn meeting_before_settlement_awards_the_envoy_without_surveying_a_future_city() {
    let sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // Put the same patrols one step before contact while Zanzibar still
    // has its starting Settler. The visibility survey is a one-time event.
    for (a, to) in [(ZANZIBAR, 498), (QIN, 540)] {
        let unit = view(&sim, a)
            .owned_units()
            .find(|(_, u)| u.kind == UnitKind::Warrior)
            .unwrap()
            .0;
        w.move_unit(unit, PlotId::new(to));
    }
    c6_sim::visibility::refresh_all(&mut w);
    let mut sim = restore(&s);
    until(&mut sim, QIN);
    assert!(!view(&sim, QIN).has_met(ZANZIBAR));
    step(&mut sim, 541);
    let v = view(&sim, QIN);
    assert_eq!(
        v.has_met(ZANZIBAR)
            .then(|| sim.state().effective_envoys(QIN, ZANZIBAR)),
        Some(1)
    );
    let quest = v
        .has_met(ZANZIBAR)
        .then(|| sim.world().quest(QIN, ZANZIBAR))
        .flatten()
        .unwrap();
    assert_eq!(remembered_center(&v, ZANZIBAR), None);
    until(&mut sim, ZANZIBAR);
    let (settler, unit) = view(&sim, ZANZIBAR)
        .owned_units()
        .find(|(_, u)| u.kind == UnitKind::Settler)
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
    assert_eq!(remembered_center(&v, ZANZIBAR), None);
    assert_eq!(
        v.has_met(ZANZIBAR)
            .then(|| sim.world().quest(QIN, ZANZIBAR))
            .flatten(),
        Some(quest)
    );
    assert_eq!(
        v.has_met(ZANZIBAR)
            .then(|| sim.state().effective_envoys(QIN, ZANZIBAR)),
        Some(1)
    );
}

#[path = "duel_minors/rounds.rs"]
mod rounds;
#[path = "duel_minors/sight.rs"]
mod sight;

fn remembered_center(v: &PlayerView<'_>, minor: PlayerId) -> Option<(PlotId, c6_core::CityId)> {
    if !v.has_met(minor) {
        return None;
    }
    v.player().discovered.iter_ones().find_map(|i| {
        let p = v.player().remembered[i];
        (p.owner() == Some(minor) && p.district_kind == c6_core::DistrictKind::CityCenter)
            .then_some((PlotId::new(i as u32), p.district_city?))
    })
}
