//! Command replay across the owner's unit pass, including the round wrap.
use super::*;
use c6_ai::{MatchSnapshot, NpcDriver};
use c6_state::UnitInstance;

fn replay(mut state: GameState, actor: PlayerId) -> (Simulator, Vec<GameEvent>) {
    let previous = if actor == A {
        state
            .players()
            .iter()
            .find(|(_, p)| p.kind == PlayerKind::Barbarian)
            .unwrap()
            .0
    } else {
        A
    };
    state
        .world_mut(&mut DeltaLog::new())
        .set_active_player(previous);
    let save = MatchSnapshot {
        policy_rng: state.rng().policy,
        npc_ai: NpcDriver::new().state().clone(),
        state,
    };
    let restored: MatchSnapshot =
        bincode::deserialize(&bincode::serialize(&save).unwrap()).unwrap();
    assert!(restored == save);
    let mut live = Simulator::from_snapshot(save.state).with_runtime_verification(true);
    let mut resumed = Simulator::from_snapshot(restored.state).with_runtime_verification(true);
    let events = live.execute(previous, Command::EndTurn).unwrap().events;
    assert_eq!(
        events,
        resumed.execute(previous, Command::EndTurn).unwrap().events
    );
    assert_eq!(live.state(), resumed.state());
    assert_eq!(live.state().active_player(), actor);
    live.runtime().verify_matches_rebuild(live.state()).unwrap();
    (live, events)
}

fn recruit(w: &mut WorldMut<'_>, actor: PlayerId) {
    let (r, ids) = stock_rules();
    let home = capital(w.state(), actor);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, w, &rt, home, ProductionItem::Unit(ids.spy));
}

// A second manually granted spy must leave room for setup's production queue.
pub(super) fn reserve_training_slot(w: &mut WorldMut<'_>, actor: PlayerId) {
    let extra = stock_rules()
        .0
        .civics
        .iter()
        .find(|c| c.grants_spy && !w.state().players().get(actor).unwrap().has_civic(c.kind))
        .unwrap();
    w.player_mut(actor).unwrap().insert_civic(extra.kind);
}

fn dispatch_to(index: u16, city: CityId) -> Command {
    Command::Espionage(Order::Dispatch { spy: index, city })
}

fn refresh(w: &mut WorldMut<'_>) {
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(stock_rules().0, w, &mut rt);
}

#[test]
fn travel_returns_in_departure_order_but_operations_walk_reused_slots() {
    for (actor, host) in [(A, B), (B, A)] {
        let mut state = setup();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.set_active_player(actor);
        reserve_training_slot(&mut w, actor);
        recruit(&mut w, actor);
        let city = capital(w.state(), host);
        let minor = capital(w.state(), C);
        let mut sim = restore(w.state());
        sim.execute(actor, dispatch_to(1, minor)).unwrap();
        sim.execute(actor, dispatch_to(0, city)).unwrap();
        assert_eq!(view(&sim, actor).player().off_map_spies(), &[1, 0]);
        // The departure slots are collected in ascending order at round
        // end. Return creates the first traveler in the highest such slot.
        until(&mut sim, 2, actor);
        let mut state = sim.snapshot();
        let mut w = state.world_mut(&mut log);
        w.set_turn(10);
        let (mut sim, events) = replay(state, actor);
        let sequence = |events: &[GameEvent]| {
            events
                .iter()
                .filter_map(|e| match e {
                    GameEvent::SpyMissionResolved { spy, .. } => Some(*spy),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(sequence(&events), [1, 0]);
        let p = sim.state().players().get(actor).unwrap();
        let spies = p
            .unit_instances()
            .filter_map(|member| match member {
                UnitInstance::Spy(i) => Some(i),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(spies, [0, 1]);
        sim.execute(actor, Command::Espionage(Order::Recall { spy: 1 }))
            .unwrap();
        until(&mut sim, 15, actor);
        sim.execute(actor, operate(Mission::GainSources)).unwrap();
        sim.execute(
            actor,
            Command::Espionage(Order::Operate {
                spy: 1,
                mission: Mission::Counterspy,
            }),
        )
        .unwrap();
        let mut state = sim.snapshot();
        state.world_mut(&mut log).set_turn(31);
        let (_, events) = replay(state, actor);
        assert_eq!(sequence(&events), [0, 1]);
    }
}

#[test]
fn partisan_spawn_interrupts_later_alert_before_it_can_gain_defense() {
    let (r, ids) = stock_rules();
    for (actor, host, held) in [(A, B, false), (B, A, false), (A, B, true), (B, A, true)] {
        let mut state = setup();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.set_active_player(actor);
        let city = capital(w.state(), host);
        let center = w.state().cities().get(city).unwrap().plot;
        let barb = w
            .state()
            .players()
            .iter()
            .find(|(_, p)| p.kind == PlayerKind::Barbarian)
            .unwrap()
            .0;
        let b = w.state().board();
        let g = b.geometry();
        let free = |p| {
            b.is_passable_land(p)
                && b.district(p).is_none()
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        };
        let site = g.neighborhood(center, 1).find(|&p| free(p)).unwrap();
        let (enemy, positions) = g
            .neighborhood(site, 3)
            .filter(|&p| p != site && free(p))
            .find_map(|p| {
                let adjacent = g
                    .neighborhood(p, 1)
                    .filter(|&q| q != p && q != site && free(q))
                    .collect::<Vec<_>>();
                (adjacent.len() >= 2).then_some((p, adjacent))
            })
            .unwrap();
        let rt = SimRuntime::rebuild(w.state());
        let kind = r
            .districts
            .iter()
            .find(|d| d.key == "neighborhood")
            .unwrap()
            .kind;
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::District { kind, plot: site },
        );
        w.player_mut(host)
            .unwrap()
            .insert_tech(r.unit(ids.spearman).prereq_tech.unwrap());
        refresh(&mut w);
        let mut sim = restore(w.state());
        dispatch(&mut sim, actor, host);
        let mut state = sim.snapshot();
        let mut w = state.world_mut(&mut log);
        let early = spawn_at(&mut w, actor, ids.warrior, positions[0]);
        recruit(&mut w, actor);
        w.set_turn(10);
        espionage::settle(r, ids, &mut w, actor, &mut vec![]);
        let late = spawn_at(&mut w, actor, ids.warrior, positions[1]);
        for id in [early, late] {
            w.edit_unit(id, |u| {
                u.xp = u.xp_for_next_level();
                if held {
                    u.movement = MovementPoints::ZERO;
                }
                u.attacks_remaining = 0;
            });
        }
        refresh(&mut w);
        let mut sim = restore(w.state());
        for unit in [early, late] {
            sim.execute(actor, Command::Movement(MovementOrder::Alert { unit }))
                .unwrap();
        }
        sim.execute(actor, operate(Mission::RecruitPartisans))
            .unwrap();
        sim.execute(
            actor,
            Command::Espionage(Order::Operate {
                spy: 1,
                mission: Mission::Counterspy,
            }),
        )
        .unwrap();
        let mut state = sim.snapshot();
        let mut w = state.world_mut(&mut log);
        w.set_turn(27);
        w.update_player_sight(barb, |p, _, _| {
            p.discovered.clear();
            p.discovered.insert(enemy.index());
        });
        // Rome crosses a round boundary before the roll. Stage an agent
        // with sources and Guerrilla Leader, then ensure every opening
        // draw through the mission clears the resulting threshold of 9.
        let promotion = r
            .promotions
            .iter()
            .find(|p| p.spy == Some(SpyEffect::Offensive(Mission::RecruitPartisans, 2)))
            .unwrap()
            .kind;
        w.edit_spies(actor, |roster| {
            let spy = roster[0].as_mut().unwrap();
            spy.rank = 3;
            spy.promotions.insert(promotion.index());
        });
        w.add_spy_sources(actor, host, city, 40);
        *w.gameplay_rng() = (0..10000)
            .map(c6_core::StockRng::from_seed)
            .find(|&seed| {
                let mut rng = seed;
                (0..16).all(|_| rng.below(216) >= 56)
            })
            .unwrap();
        let (sim, events) = replay(state, actor);
        let missions = events
            .iter()
            .filter_map(|e| match e {
                GameEvent::SpyMissionResolved { spy, outcome, .. } => Some((*spy, *outcome)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            missions,
            [(1, Outcome::Success), (0, Outcome::Success)],
            "{actor:?} {events:?}"
        );
        assert!(
            sim.runtime()
                .units_at(enemy)
                .any(|id| sim.state().units().get(id).unwrap().owner == barb)
        );
        // Active alerts update in instance order, but a held order must
        // pass CanStart again after all spies have resolved.
        let defenses = if held { [0, 0] } else { [2, 1] };
        for (id, defense) in [early, late].into_iter().zip(defenses) {
            let u = sim.state().units().get(id).unwrap();
            assert!(u.can_promote());
            assert_eq!(u.standing_order, StandingOrder::None);
            assert_eq!(u.fortified_turns, defense, "{actor:?} {id:?} held={held}");
            assert_eq!(u.attacks_remaining, 1);
            assert_eq!(u.movement, MovementPoints::from_whole(2));
        }
    }
}
