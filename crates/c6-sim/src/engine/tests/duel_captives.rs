//! Unit destruction and replacement across movement, combat and settlement.
use super::*;
use crate::{MovementOrder, SimRuntime, lifecycle, movement, world::spawn_unit};
use c6_core::PlotId;
use c6_rules::{Leader, Terrain};
use c6_state::{
    Board, Delta, Player, VictoryKind, WorldMut,
    intelligence::{Contact, Gossip},
};

const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);
const MINOR: PlayerId = PlayerId::new(2);
const BARB: PlayerId = PlayerId::new(3);
const FROM: PlotId = PlotId::new(40);
const TO: PlotId = PlotId::new(41);
const NEXT: PlotId = PlotId::new(42);

fn restore(s: &GameState) -> Simulator {
    let saved = serde_json::to_vec(s).unwrap();
    let restored = serde_json::from_slice(&saved).unwrap();
    assert_eq!(s, &restored);
    Simulator::from_snapshot(restored).with_runtime_verification(true)
}

fn field() -> GameState {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(12, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for (owner, kind, leader) in [
        (ROME, PlayerKind::Major, Some(Leader::Trajan)),
        (QIN, PlayerKind::Major, Some(Leader::QinShiHuang)),
        (MINOR, PlayerKind::CityState, None),
        (BARB, PlayerKind::Barbarian, None),
    ] {
        w.add_player(Player::new(
            owner,
            format!("{kind:?}"),
            kind,
            96,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
        w.player_mut(owner).unwrap().set_leader(leader);
    }
    let plot = PlotId::new(13);
    let settler = spawn_unit(r, &mut w, ROME, i.settler, plot, None);
    lifecycle::apply_found_city(r, i, &mut w, ROME, settler, plot, String::new());
    s
}

fn refresh(w: &mut WorldMut<'_>) -> SimRuntime {
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(stock_rules().0, w, &mut rt);
    rt
}

#[test]
fn founder_is_consumed_after_city_creation_and_delete_still_eliminates() {
    let (r, i) = stock_rules();
    let mut s = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
    .snapshot();
    let founder = |s: &GameState, owner| {
        s.units()
            .iter()
            .find(|(_, u)| u.owner == owner && u.kind == i.settler)
            .unwrap()
            .0
    };
    let (a, b) = (founder(&s, ROME), founder(&s, QIN));
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let site = lifecycle::can_found_city(r, w.state(), ROME, a).unwrap();
    lifecycle::apply_found_city(r, i, &mut w, ROME, a, site, String::new());
    w.set_active_player(QIN);
    refresh(&mut w);
    assert!(s.players().get(ROME).unwrap().alive);
    let built = log
        .entries()
        .iter()
        .position(|d| matches!(d, Delta::CityFounded { owner: ROME, .. }))
        .unwrap();
    let consumed = log
        .entries()
        .iter()
        .position(|d| matches!(d,Delta::UnitRemoved{id,..} if *id == a))
        .unwrap();
    assert!(built < consumed);
    let mut sim = restore(&s);
    assert!(
        sim.execute(QIN, Command::Unit(UnitOrder::Delete { unit: a }))
            .is_err()
    );
    assert_eq!(sim.state(), &s);
    let report = sim
        .execute(QIN, Command::Unit(UnitOrder::Delete { unit: b }))
        .unwrap();
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| matches!(e, GameEvent::PlayerEliminated { player: QIN }))
            .count(),
        1
    );
    assert_eq!(sim.state().victory().unwrap().winner, ROME);
    assert!(sim.state().players().get(QIN).unwrap().units.is_empty());
}

#[test]
fn last_settler_loss_precedes_replacement_and_removes_control_on_the_arrival_edge() {
    let (r, i) = stock_rules();
    for victim in [QIN, MINOR] {
        let mut s = field();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.set_war(ROME, victim, true);
        let mover = spawn_unit(r, &mut w, ROME, i.warrior, FROM, None);
        let founder = spawn_unit(r, &mut w, victim, i.settler, TO, None);
        let guard = spawn_unit(r, &mut w, victim, i.warrior, NEXT, None);
        let rt = refresh(&mut w);
        let mut sim = restore(w.state());
        let mut replay = restore(w.state());
        let plan = movement::prepare_step(r, w.state(), &rt, ROME, mover, TO).unwrap();
        assert!(plan.triggers_zoc);
        log.clear();
        let mut w = s.world_mut(&mut log);
        let outcome = movement::apply_step(r, &mut w, &rt, plan);
        let replacement = outcome.captured_civilians[0];
        assert_eq!(w.state().captured_from(replacement), Some(victim));
        assert!(w.state().units().get(founder).is_none() && w.state().units().get(guard).is_none());
        assert_eq!(
            w.state().units().get(mover).unwrap().movement,
            MovementPoints::ONE
        );
        assert_eq!(
            w.state().pending_victory().map(|v| v.kind),
            (victim == QIN).then_some(VictoryKind::Domination)
        );
        let lost = log
            .entries()
            .iter()
            .position(|d| matches!(d,Delta::PlayerEliminated{player} if *player == victim))
            .unwrap();
        let spawned = log
            .entries()
            .iter()
            .position(|d| matches!(d,Delta::UnitSpawned{id,..} if *id == replacement))
            .unwrap();
        assert!(lost < spawned);
        // A visible settler blocks an ordinary weighted MoveTo. Use
        // explicit entry to exercise the same edge as apply_step above.
        let mut route = restore(sim.state());
        route
            .execute(
                ROME,
                Command::Movement(MovementOrder::MoveTo {
                    unit: mover,
                    destination: TO,
                }),
            )
            .unwrap();
        assert_eq!(route.state().units().get(mover).unwrap().plot, FROM);
        assert_eq!(route.state().units().get(founder).unwrap().owner, victim);
        let order = Command::Movement(MovementOrder::MoveUnit {
            unit: mover,
            to: TO,
        });
        let report = sim.execute(ROME, order.clone()).unwrap();
        assert_eq!(sim.state().units().get(mover).unwrap().plot, TO);
        assert_eq!(replay.execute(ROME, order).unwrap(), report);
        assert_eq!(sim.state(), replay.state());
        assert_eq!(
            sim.state().units().get(mover).unwrap().movement,
            MovementPoints::ONE
        );
        assert!(
            report
                .events
                .contains(&GameEvent::PlayerEliminated { player: victim })
        );
        assert_eq!(sim.state().victory().is_some(), victim == QIN);
    }
}

#[test]
fn recovered_settler_belongs_to_the_rescuer_and_only_the_last_owner_supplies_embarkation() {
    let (r, i) = stock_rules();
    for rescue in [ROME, MINOR] {
        let mut s = field();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let old = spawn_unit(r, &mut w, QIN, i.settler, TO, None);
        spawn_unit(r, &mut w, QIN, i.settler, PlotId::new(82), None);
        w.player_mut(QIN)
            .unwrap()
            .insert_tech(r.embark_tech.unwrap());
        let raider = spawn_unit(r, &mut w, BARB, i.warrior, NEXT, None);
        let unit = spawn_unit(r, &mut w, rescue, i.warrior, FROM, None);
        let rt = refresh(&mut w);
        let plan = movement::prepare_step(r, w.state(), &rt, BARB, raider, TO).unwrap();
        let prisoner = movement::apply_step(r, &mut w, &rt, plan).captured_civilians[0];
        assert!(w.state().units().get(old).is_none());
        assert_eq!(w.state().captured_from(prisoner), Some(QIN));
        assert_eq!(w.state().barbarian_captures()[0].civilian, prisoner);
        w.link_escort(raider, prisoner);
        w.remove_unit(raider);
        assert!(w.state().units().get(prisoner).unwrap().escort.is_none());
        w.set_active_player(rescue);
        refresh(&mut w);
        w.edit_intelligence(|intel| {
            intel.record(
                QIN,
                rescue,
                Contact {
                    since: 0,
                    level: 3,
                    source: None,
                    citizen: None,
                },
            )
        });
        let mut sim = restore(w.state());
        let report = sim
            .execute(
                rescue,
                Command::Combat(CombatOrder::Attack {
                    attacker: unit,
                    plot: TO,
                    mode: AttackMode::Melee,
                }),
            )
            .unwrap();
        assert!(report.events.iter().any(|e| matches!(
            e,
            GameEvent::CombatResolved {
                defender_killed: false,
                ..
            }
        )));
        let s = sim.state();
        let id = *s.players().get(rescue).unwrap().units.last().unwrap();
        assert_eq!(s.captured_from(id), Some(BARB));
        let new = s.units().get(id).unwrap();
        assert_eq!((new.kind, new.plot, new.owner), (i.settler, TO, rescue));
        assert!(new.acted_this_turn && new.movement.is_zero() && new.escort.is_none());
        assert!(s.players().get(QIN).unwrap().alive && s.pending_capture().is_none());
        assert!(s.barbarian_captures().is_empty());
        assert_eq!(
            s.intelligence()
                .pending
                .iter()
                .any(|x| x.kind == Gossip::Settler(i.settler) && x.subject == rescue),
            rescue == ROME
        );
        let mut sim = restore(s);
        let cmd = Command::Unit(UnitOrder::FoundCity {
            settler: id,
            name: String::new(),
        });
        assert!(sim.execute(rescue, cmd).is_err());
        assert_eq!(sim.state(), s);
        let mut state = sim.snapshot();
        let mut w = state.world_mut(&mut log);
        w.set_terrain(NEXT, Terrain::Coast, false);
        w.edit_unit(id, |u| {
            u.movement = u.movement_start;
            u.acted_this_turn = false;
        });
        let rt = refresh(&mut w);
        assert!(matches!(
            movement::prepare_step(r, w.state(), &rt, rescue, id, NEXT),
            Err(movement::MoveError::CannotEmbark)
        ));
    }
}

#[test]
fn ship_capture_can_fail_placement_after_the_old_embark_grant_expires() {
    let (r, i) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for p in [FROM, TO] {
        w.set_terrain(p, Terrain::Coast, false);
    }
    let ship = r
        .units
        .iter()
        .find(|u| u.domain == c6_rules::Domain::Sea && u.melee > 0)
        .unwrap()
        .kind;
    let unit = spawn_unit(r, &mut w, ROME, ship, FROM, None);
    let old = spawn_unit(r, &mut w, BARB, i.builder, TO, None);
    w.player_mut(QIN).unwrap().insert_tech(i.sailing);
    w.record_capture(old, QIN);
    w.edit_unit(old, |u| u.embarked = true);
    let rt = refresh(&mut w);
    let slots = w.state().units().slot_count();
    let step = movement::prepare_step(r, w.state(), &rt, ROME, unit, TO).unwrap();
    let outcome = movement::apply_step(r, &mut w, &rt, step);
    assert!(outcome.captured_civilians.is_empty());
    assert_eq!(w.state().units().slot_count(), slots + 1);
    assert!(w.state().units().get(old).is_none());
    assert_eq!(w.state().units().get(unit).unwrap().plot, TO);
    assert!(!log.entries().iter().any(|d| matches!(
        d,
        Delta::UnitSpawned {
            owner: ROME,
            plot: TO,
            ..
        }
    )));
}

#[test]
fn recovering_a_minors_founder_does_not_revive_it_and_the_new_owner_can_settle() {
    let (r, i) = stock_rules();
    let mut s = field();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let original = spawn_unit(r, &mut w, MINOR, i.settler, TO, None);
    let raider = spawn_unit(r, &mut w, BARB, i.warrior, NEXT, None);
    let guard = spawn_unit(r, &mut w, ROME, i.warrior, FROM, None);
    let rt = refresh(&mut w);
    let plan = movement::prepare_step(r, w.state(), &rt, BARB, raider, TO).unwrap();
    let prisoner = movement::apply_step(r, &mut w, &rt, plan).captured_civilians[0];
    assert!(!w.state().players().get(MINOR).unwrap().alive);
    assert!(w.state().units().get(original).is_none());
    w.link_escort(raider, prisoner);
    w.edit_unit(raider, |u| u.hp = 1);
    refresh(&mut w);
    let mut sim = restore(w.state());
    let attack = Command::Movement(MovementOrder::AttackMove {
        unit: guard,
        destination: TO,
    });
    sim.execute(ROME, attack).unwrap();
    let mut state = sim.snapshot();
    let founder = *state.players().get(ROME).unwrap().units.last().unwrap();
    assert_eq!(state.captured_from(founder), Some(BARB));
    assert!(state.barbarian_captures().is_empty());
    assert!(state.units().get(raider).is_none() && state.units().get(prisoner).is_none());
    let mut w = state.world_mut(&mut log);
    w.edit_unit(founder, |u| {
        u.movement = u.movement_start;
        u.acted_this_turn = false;
    });
    w.link_escort(guard, founder);
    let mut live = restore(w.state());
    let mut resumed = restore(w.state());
    let order = Command::Unit(UnitOrder::FoundCity {
        settler: founder,
        name: String::new(),
    });
    let report = live.execute(ROME, order.clone()).unwrap();
    assert_eq!(resumed.execute(ROME, order).unwrap(), report);
    assert_eq!(live.state(), resumed.state());
    let s = live.state();
    assert_eq!(s.board().owner(TO), Some(ROME));
    assert!(!s.players().get(MINOR).unwrap().alive);
    assert!(s.units().get(guard).unwrap().escort.is_none());
    assert!(s.units().get(founder).is_none() && s.captured_from(founder).is_none());
}

#[test]
fn handover_refreshes_the_remaining_escort_and_finishes_the_replacement() {
    use movement::ownership::{self, Source};
    let (r, i) = stock_rules();
    for capture in [false, true] {
        let mut s = field();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let guard = spawn_unit(r, &mut w, QIN, i.warrior, TO, None);
        let builder = spawn_unit(r, &mut w, QIN, i.builder, TO, None);
        w.link_escort(guard, builder);
        w.edit_unit(guard, |u| u.movement = MovementPoints::ONE);
        w.record_capture(builder, MINOR);
        w.player_mut(MINOR).unwrap().insert_tech(i.sailing);
        let new = if capture {
            let captor = spawn_unit(r, &mut w, ROME, i.warrior, TO, None);
            movement::capture::replace(r, &mut w, captor, builder)
        } else {
            ownership::change(r, &mut w, builder, ROME, Source::GreatPerson)
        }
        .unwrap();
        let sim = restore(&s);
        let s = sim.state();
        let survivor = s.units().get(guard).unwrap();
        assert!(survivor.escort.is_none() && survivor.has_moved);
        assert_eq!(survivor.movement, MovementPoints::ONE);
        let replacement = s.units().get(new).unwrap();
        assert!(replacement.has_moved && replacement.movement.is_zero());
        assert_eq!(
            s.captured_from(new),
            Some(if capture { QIN } else { MINOR })
        );
        assert_eq!(movement::can_embark(r, s, new), !capture);
    }
}
