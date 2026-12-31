//! Shared setup for gameplay scenarios. Each binary uses a subset of the fixtures.
#![allow(dead_code, unused_imports)]

pub(crate) mod collections;
pub(crate) mod pacts;
pub(crate) mod trade;

pub(crate) use c6_core::{
    BuildingKind, CivicKind, DistrictKind, GovernmentKind, PolicyKind, ResourceKind, TechKind,
    WonderKind,
};
pub(crate) use c6_core::{CityId, MovementPoints, PlayerId, PlotId, UnitId, UnitKind};
pub(crate) use c6_rules::{AttackMode, Terrain, stock_rules};
pub(crate) use c6_sim::WorldMut;
pub(crate) use c6_sim::state::{Board, GameState, Player, PlayerKind, Unit, UnitOrders};
pub(crate) use c6_sim::{
    CaptureDisposition as Choice, Command, CommandError, Obligation, SimRuntime, Simulator,
    economy, lifecycle,
};
pub(crate) use c6_sim::{CityOrder, CombatOrder, MovementOrder, ProgressionOrder, UnitOrder};
pub(crate) use c6_view::PlayerView;

pub(crate) const A: PlayerId = PlayerId::new(0);
pub(crate) const B: PlayerId = PlayerId::new(1);
pub(crate) const C: PlayerId = PlayerId::new(2);

pub(crate) fn plot(x: u32) -> PlotId {
    PlotId::new(3 * 24 + x)
}

pub(crate) fn spawn(w: &mut WorldMut<'_>, owner: PlayerId, kind: UnitKind, x: u32) -> UnitId {
    spawn_at(w, owner, kind, plot(x))
}

pub(crate) fn spawn_at(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: UnitKind,
    plot: PlotId,
) -> UnitId {
    let def = stock_rules().unit(kind);
    let mp = MovementPoints::from_whole(def.base_movement as u32);
    w.spawn_unit(Unit {
        id: UnitId::NONE,
        tribe: None,
        owner,
        kind,
        plot,
        hp: 100,
        movement: mp,
        movement_start: mp,
        has_moved: false,
        moved_into_zoc: false,
        attacks_remaining: 1,
        charges: def.charges,
        xp: 0,
        level: 0,
        promotions: Default::default(),
        last_trade_partner: c6_core::PlayerId::NONE,
        promotion_choices: None,
        formation: Default::default(),
        escort: None,
        fortified_turns: 0,
        embarked: false,
        fuel_penalty: 0,
        orders: UnitOrders::IDLE,
        avoid_capture: false,
        acted_this_turn: false,
        eligible_to_heal: true,
        religion: None,
    })
}

pub(crate) fn found(w: &mut WorldMut<'_>, owner: PlayerId, x: u32) -> CityId {
    let settler = spawn(w, owner, UnitKind::Settler, x);
    lifecycle::apply_found_city(w, owner, settler, plot(x), format!("City {x}"))
}

pub(crate) fn scenario<T>(
    players: &[PlayerKind],
    setup: impl FnOnce(&mut WorldMut<'_>) -> T,
) -> (Simulator, T) {
    scenario_at_speed(players, c6_rules::GameSpeed::Standard, setup)
}

pub(crate) fn scenario_at_speed<T>(
    players: &[PlayerKind],
    speed: c6_rules::GameSpeed,
    setup: impl FnOnce(&mut WorldMut<'_>) -> T,
) -> (Simulator, T) {
    scenario_with_content(players, speed, c6_rules::Content::INSTALLED, setup)
}

pub(crate) fn scenario_with_content<T>(
    players: &[PlayerKind],
    speed: c6_rules::GameSpeed,
    content: c6_rules::Content,
    setup: impl FnOnce(&mut WorldMut<'_>) -> T,
) -> (Simulator, T) {
    let mut state = GameState::new(
        Board::new(24, 8, false, Terrain::Grassland),
        c6_sim::GameSettings {
            turn_limit: 200,
            content,
            speed,
            ..Default::default()
        },
    );
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut log);
    for &kind in players {
        w.add_player(format!("{kind:?}"), kind, GovernmentKind::Chiefdom);
    }
    let out = setup(&mut w);
    c6_sim::visibility::refresh_all(&mut w);
    (Simulator::from_scenario(state), out)
}

/// In recovery fixtures A has deactivated. Complete the other fresh
/// seats before checking radiation, healing or garrison health.
pub(crate) fn finish_recovery_round(sim: &mut Simulator) {
    let turn = sim.state().turn();
    while sim.state().turn() == turn {
        let actor = sim.state().active_player();
        for obligation in sim.obligations(actor) {
            let command = match obligation {
                Obligation::ChooseTech => Command::Progression(ProgressionOrder::ChooseTech {
                    tech: TechKind::Mining,
                }),
                Obligation::ChooseCivic => Command::Progression(ProgressionOrder::ChooseCivic {
                    civic: CivicKind::CodeOfLaws,
                }),
                Obligation::ChooseProduction(city) => Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item: c6_sim::state::ProductionItem::Unit(UnitKind::Warrior),
                }),
                other => panic!("unexpected obligation {other:?}"),
            };
            sim.execute(actor, command).unwrap();
        }
        sim.execute(actor, Command::EndTurn).unwrap();
    }
}

pub(crate) fn attack(sim: &mut Simulator, unit: UnitId, x: u32) {
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: unit,
            plot: plot(x),
            mode: AttackMode::Melee,
        }),
    )
    .unwrap();
}

pub(crate) fn religion(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    holy_city: CityId,
) -> c6_core::ReligionId {
    use c6_core::{BeliefId, ReligionId};
    w.insert_religion(c6_sim::state::Religion {
        id: ReligionId::NONE,
        founder: owner,
        holy_city,
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::WorkEthic,
        worship: None,
        enhancer: None,
    })
}

pub(crate) fn capture_seed(mode: AttackMode, roll: u32) -> c6_core::StockRng {
    (1..=10000)
        .map(c6_core::StockRng::from_seed)
        .find(|&seed| {
            let mut rng = seed;
            rng.below(12);
            if mode == AttackMode::Melee {
                rng.below(12);
            }
            rng.below(100) == roll
        })
        .unwrap()
}

pub(crate) fn establish(
    w: &mut WorldMut<'_>,
    city: CityId,
    g: c6_rules::GovernorKind,
    titles: &[c6_rules::GovernorPromotion],
    turns: u8,
) {
    w.set_governor_assignment(A, g, city);
    w.set_governor_earned(A, g, 1);
    for &title in titles {
        assert_eq!(title.governor(), g);
        w.add_governor_earned_bits(A, g, title.bit());
    }
    w.add_governor_site(A, g, city, turns);
}

pub(crate) fn advance_spies(mut s: GameState, turn: u32) -> Simulator {
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(turn);
    c6_sim::espionage::settle(&mut w, A);
    c6_sim::visibility::refresh_all(&mut w);
    Simulator::from_snapshot(s)
}

pub(crate) fn finish_congress(sim: &mut Simulator) {
    use c6_sim::state::congress::{Resolution, Vote};
    while !sim.state().congress().agenda.is_empty() {
        let actor = sim.state().active_player();
        let view = PlayerView::from_simulator(sim, actor).unwrap();
        let Obligation::Vote(issue) = view.iter_obligations().next().unwrap() else {
            panic!()
        };
        let target = view.congress_targets(issue)[0];
        assert!(sim.validate(actor, &Command::EndTurn).is_err());
        sim.execute(
            actor,
            Command::Vote(Vote {
                choice: Resolution {
                    target,
                    support: true,
                },
                votes: 1,
            }),
        )
        .unwrap();
    }
}
