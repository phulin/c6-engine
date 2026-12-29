//! Seed-one Duel checkpoints. Each restored simulator must reproduce the
//! live command's report, world, gameplay stream and spatial indexes.
use super::*;
use crate::{Command, DiplomacyOrder, world::spawn_unit};
use c6_core::{PlotId, ReligionId};
use c6_rules::{Era, Terrain};
use c6_state::{
    ProductionItem,
    quests::{Assignment, Quest},
};

fn objective(w: &mut WorldMut<'_>, actor: PlayerId, minor: PlayerId, objective: Quest) {
    w.set_met(actor, minor);
    w.edit_quests(|log| {
        log.assign(Assignment {
            actor,
            minor,
            objective,
        })
    });
}

fn step(sim: &mut Simulator, command: Command) {
    let actor = sim.state().active_player();
    let bytes = serde_json::to_vec(sim.state()).unwrap();
    let mut replay = Simulator::from_snapshot(serde_json::from_slice(&bytes).unwrap())
        .with_runtime_verification(true);
    let live = sim.execute(actor, command.clone()).unwrap();
    assert_eq!(live.events, replay.execute(actor, command).unwrap().events);
    assert_eq!(sim.state(), replay.state());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    sim.runtime()
        .verify_navigation(sim.rules(), sim.state())
        .unwrap();
}

#[test]
fn envoy_map_contact_levy_era_refresh_and_inherited_war_replay() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    objective(&mut w, ROME, BOLOGNA, Quest::Eureka(ids.writing));
    objective(&mut w, ROME, MOHENJO, Quest::TrainUnit(ids.archer));
    for minor in [MOHENJO, BOLOGNA] {
        w.add_envoys(ROME, minor, 2);
        objective(&mut w, CHINA, minor, Quest::SendTradeRoute);
    }
    let roman = w.state().players().get(ROME).unwrap();
    assert!(!roman.tech_boosts.contains(ids.writing.index()));
    let target = w.state().cities().get(capital(&w, CHINA)).unwrap().plot;
    w.update_player_sight(MOHENJO, |p, _, _| {
        p.discovered.insert(target.index());
    });
    let plot = w.state().cities().get(capital(&w, BOLOGNA)).unwrap().plot;
    spawn_unit(r, &mut w, BOLOGNA, ids.archer, plot, None);
    w.player_mut(ROME).unwrap().set_gold(1_000_000);
    w.player_mut(ROME).unwrap().set_envoys_available(1);
    w.schedule_era_transition(w.state().turn() + 1);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    step(
        &mut sim,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy {
            city_state: MOHENJO,
        }),
    );
    assert!(sim.state().diplomacy().has_met(ROME, CHINA));
    assert!(
        sim.state()
            .players()
            .get(ROME)
            .unwrap()
            .tech_boosts
            .contains(ids.writing.index())
    );
    assert_eq!(sim.state().quest(ROME, BOLOGNA), None);
    for minor in [MOHENJO, BOLOGNA] {
        assert_eq!(sim.state().suzerain(minor), Some(ROME));
    }
    step(
        &mut sim,
        Command::Diplomacy(DiplomacyOrder::Levy {
            city_state: BOLOGNA,
        }),
    );
    assert_eq!(sim.state().effective_envoys(ROME, MOHENJO), 4);
    assert_eq!(sim.state().players().get(ROME).unwrap().envoys_available, 0);
    assert_eq!(sim.state().quest(ROME, MOHENJO), None);
    assert_eq!(sim.state().quests().previous(ROME, BOLOGNA), None);
    for _ in 0..sim.state().players().slot_count() {
        step(&mut sim, Command::ForceEndTurn);
        if sim.state().active_player() == ROME {
            break;
        }
    }
    let s = sim.state();
    assert_eq!(s.world_era(), Era::Classical);
    assert_eq!(
        s.quests().previous(ROME, BOLOGNA),
        Some(Quest::Eureka(ids.writing))
    );
    assert_eq!(
        s.quests().previous(ROME, MOHENJO),
        Some(Quest::TrainUnit(ids.archer))
    );
    assert!(!matches!(
        s.quest(ROME, BOLOGNA),
        None | Some(Quest::Eureka(_))
    ));
    assert!(!matches!(
        s.quest(ROME, MOHENJO),
        None | Some(Quest::TrainUnit(_))
    ));
    let retained = [MOHENJO, BOLOGNA].map(|m| s.quest(ROME, m));
    step(
        &mut sim,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: CHINA }),
    );
    for (i, minor) in [MOHENJO, BOLOGNA].into_iter().enumerate() {
        assert!(sim.state().is_at_war(CHINA, minor));
        assert_eq!(sim.state().quest(CHINA, minor), None);
        assert_eq!(sim.state().quest(ROME, minor), retained[i]);
    }
}

#[test]
fn first_envoy_converts_the_capital_and_pays_the_new_quest_only_once() {
    let (r, _) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let city = capital(&w, MOHENJO);
    let religion = papal_primacy(&mut w);
    // The first draw is zero for every nonempty family count.
    *w.gameplay_rng() = c6_core::StockRng::from_seed(0);
    progression::boosts::met(r, &mut w, ROME, MOHENJO);
    progression::boosts::met(r, &mut w, MOHENJO, ROME);
    // The additional token expands the city-state border by one plot.
    assert_eq!(w.state().rng().gameplay.call_count(), 2);
    assert_eq!(w.state().effective_envoys(ROME, MOHENJO), 2);
    assert_eq!(
        w.state().cities().get(city).unwrap().pressure_q8(religion),
        400 * 256
    );
    assert_eq!(w.state().quest(ROME, MOHENJO), None);
    w.edit_quests(|log| log.cleanup());
    assert_eq!(
        w.state().quests().previous(ROME, MOHENJO),
        Some(Quest::ConvertCapital(religion))
    );
}

fn ring(w: &WorldMut<'_>, owner: PlayerId) -> Vec<PlotId> {
    let city = w.state().cities().get(capital(w, owner)).unwrap();
    city.territory
        .iter()
        .copied()
        .filter(|&p| p != city.plot)
        .collect()
}

#[test]
fn admiral_requires_a_spawn_district_but_no_points_or_finished_harbor() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let pool = |s: &GameState| {
        super::super::selection::candidates(r, s, s.players().get(ROME).unwrap(), BOLOGNA)[7]
            .clone()
    };
    // The Roman capital itself is a valid naval fallback. Move the
    // shoreline to the second ring to isolate district eligibility.
    let city = w.state().cities().get(capital(&w, ROME)).unwrap();
    let center_plot = city.plot;
    let coast = w
        .state()
        .board()
        .geometry()
        .neighborhood(center_plot, 2)
        .find(|&p| w.state().board().geometry().distance(p, center_plot) == 2)
        .unwrap();
    for tile in ring(&w, ROME) {
        w.set_terrain(tile, Terrain::Grassland, false);
    }
    w.set_terrain(coast, Terrain::Coast, false);
    let before = pool(w.state());
    assert!(!before.contains(&Quest::Recruit(GreatPersonClass::Admiral)));
    let center = w.state().cities().get(capital(&w, ROME)).unwrap().districts[0];
    let mut district = *w.state().districts().get(center).unwrap();
    district.plot = coast;
    district.kind = ids.harbor;
    district.completed = false;
    w.insert_district(district);
    let mut expected = before;
    expected.insert(1, Quest::Recruit(GreatPersonClass::Admiral));
    assert_eq!(pool(w.state()), expected);
}

#[test]
fn acquired_districts_pay_for_completed_pillaged_sites_and_skip_unfinished_sites() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    objective(&mut w, ROME, BOLOGNA, Quest::ZoneDistrict(ids.campus));
    objective(&mut w, ROME, MOHENJO, Quest::ZoneDistrict(ids.holy_site));
    let city = capital(&w, CHINA);
    let center = w.state().cities().get(city).unwrap().districts[0];
    let mut district = *w.state().districts().get(center).unwrap();
    for (i, kind) in [ids.campus, ids.holy_site].into_iter().enumerate() {
        district.plot = ring(&w, CHINA)[i];
        district.kind = kind;
        district.completed = i == 0;
        district.pillaged = i == 0;
        w.insert_district(district);
    }
    lifecycle::ownership::transfer(r, &mut w, city, ROME, 100);
    assert_eq!(w.state().effective_envoys(ROME, BOLOGNA), 1);
    assert_eq!(w.state().quest(ROME, BOLOGNA), None);
    assert_eq!(w.state().effective_envoys(ROME, MOHENJO), 0);
    assert_eq!(
        w.state().quest(ROME, MOHENJO),
        Some(Quest::ZoneDistrict(ids.holy_site))
    );
}

#[test]
fn stonehenge_and_final_prophet_pay_their_own_quests_before_exhaustion() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let recruit = Quest::Recruit(GreatPersonClass::Prophet);
    objective(&mut w, ROME, BOLOGNA, recruit);
    objective(&mut w, CHINA, MOHENJO, recruit);
    let kind = r
        .wonders
        .iter()
        .find(|d| d.key == "stonehenge")
        .unwrap()
        .kind;
    let plot = ring(&w, ROME)[0];
    let city = capital(&w, ROME);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, &mut w, &rt, city, ProductionItem::Wonder { kind, plot });
    let prophet = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == ROME && u.kind == ids.great_prophet)
        .unwrap()
        .1;
    assert!(!prophet.movement_start.is_zero());
    assert!(prophet.movement.is_zero());
    assert!(prophet.has_moved);
    assert_eq!(w.state().effective_envoys(ROME, BOLOGNA), 1);
    assert_eq!(w.state().quest(CHINA, MOHENJO), Some(recruit));
    assert!(progression::great_people::free_prophet(r, &mut w, CHINA));
    assert!(
        w.state()
            .great_people()
            .offer(GreatPersonClass::Prophet)
            .is_none()
    );
    assert_eq!(w.state().effective_envoys(CHINA, MOHENJO), 1);
    assert!(w.state().quests().active().is_empty());
}

#[test]
fn liberation_only_draws_at_first_contact_and_old_contacts_wait_until_the_next_era() {
    let (r, ids) = stock_rules();
    for known in [false, true] {
        let mut state = duel();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        objective(&mut w, CHINA, MOHENJO, Quest::SendTradeRoute);
        if known {
            objective(&mut w, ROME, MOHENJO, Quest::TrainUnit(ids.archer));
        }
        let city = capital(&w, MOHENJO);
        lifecycle::ownership::transfer(r, &mut w, city, CHINA, 100);
        assert!(w.state().quests().active().is_empty());
        diplomacy::war::declare_agreed(
            r,
            ids,
            &mut w,
            ROME,
            CHINA,
            WarCause::Surprise,
            &mut vec![],
        );
        lifecycle::ownership::transfer(r, &mut w, city, ROME, 100);
        lifecycle::ownership::resolve(r, &mut w, city, crate::CaptureDisposition::Liberate);
        assert_eq!(w.state().quest(ROME, MOHENJO).is_none(), known);
        assert_eq!(w.state().effective_envoys(ROME, MOHENJO), 2);
        let before = w.state().rng().gameplay;
        progression::boosts::met(r, &mut w, MOHENJO, ROME);
        assert_eq!(w.state().rng().gameplay, before);
        let initial = w.state().quest(ROME, MOHENJO);
        progression::ages::advance(&mut w, Era::Classical);
        assert!(w.state().quest(ROME, MOHENJO).is_some());
        if initial.is_some() {
            assert_eq!(w.state().quest(ROME, MOHENJO), initial);
        }
    }
}

fn papal_primacy(w: &mut WorldMut<'_>) -> ReligionId {
    let (r, ids) = stock_rules();
    w.insert_religion(c6_state::Religion {
        id: ReligionId::NONE,
        founder: ROME,
        holy_city: capital(w, ROME),
        founder_belief: r
            .beliefs
            .iter()
            .find(|b| b.key == "papal_primacy")
            .unwrap()
            .id,
        follower_belief: ids.belief_work_ethic,
        worship: None,
        enhancer: None,
    })
}

#[test]
fn suzerain_map_finishes_writing_before_papal_primacy_finishes_the_conversion() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let religion = papal_primacy(&mut w);
    objective(&mut w, ROME, MOHENJO, Quest::ConvertCapital(religion));
    objective(&mut w, ROME, BOLOGNA, Quest::Eureka(ids.writing));
    w.add_envoys(ROME, MOHENJO, 2);
    let target = w.state().cities().get(capital(&w, CHINA)).unwrap().plot;
    w.update_player_sight(MOHENJO, |p, _, _| {
        p.discovered.insert(target.index());
    });
    let mut log = DeltaLog::new();
    diplomacy::give_free_envoy(r, &mut state.world_mut(&mut log), ROME, MOHENJO);
    let grants: Vec<_> = log
        .entries()
        .iter()
        .filter_map(|d| match *d {
            c6_state::Delta::DiplomacyChanged { a: ROME, b } if b == MOHENJO || b == BOLOGNA => {
                Some(b)
            }
            _ => None,
        })
        .collect();
    assert_eq!(grants, [MOHENJO, BOLOGNA, MOHENJO]);
    assert_eq!(state.effective_envoys(ROME, MOHENJO), 4);
    assert!(state.quests().active().is_empty());
}

#[test]
fn era_refresh_draws_by_minor_then_major_and_skips_occupied_slots() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for minor in [BOLOGNA, MOHENJO] {
        for major in [CHINA, ROME] {
            w.set_met(major, minor);
        }
    }
    // The first draw selects trade with no target roll. The other three
    // draw their targets from the Ancient player pools in collection order.
    *w.gameplay_rng() = c6_core::StockRng::from_seed(0);
    progression::ages::advance(&mut w, Era::Classical);
    let expected = [
        (ROME, MOHENJO, Quest::SendTradeRoute),
        (CHINA, MOHENJO, Quest::Inspiration(ids.c_state_workforce)),
        (ROME, BOLOGNA, Quest::Recruit(GreatPersonClass::General)),
        (CHINA, BOLOGNA, Quest::Inspiration(ids.c_foreign_trade)),
    ];
    for (major, minor, quest) in expected {
        assert_eq!(w.state().quest(major, minor), Some(quest));
    }
    assert_eq!(w.state().rng().gameplay.call_count(), 7);
    progression::grant_civic(r, &mut w, CHINA, ids.c_state_workforce);
    assert_eq!(w.state().quest(CHINA, MOHENJO), None);
    assert_eq!(w.state().quests().previous(CHINA, MOHENJO), None);
    assert_eq!(w.state().effective_envoys(CHINA, MOHENJO), 0);
    let before = w.state().rng().gameplay.call_count();
    progression::ages::advance(&mut w, Era::Medieval);
    assert_eq!(w.state().rng().gameplay.call_count(), before + 2);
    for (major, minor, quest) in expected {
        if (major, minor) == (CHINA, MOHENJO) {
            assert!(w.state().quest(major, minor).is_some());
            assert_ne!(w.state().quest(major, minor), Some(quest));
        } else {
            assert_eq!(w.state().quest(major, minor), Some(quest));
        }
    }
}

#[test]
fn recruiting_the_last_general_pays_the_recruiter_and_cancels_the_rival_assignment() {
    let (r, _) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let class = GreatPersonClass::General;
    objective(&mut w, ROME, MOHENJO, Quest::Recruit(class));
    objective(&mut w, CHINA, BOLOGNA, Quest::Recruit(class));
    // An old offer can persist into Future. The replacement cannot
    // precede the world era and no Future General exists.
    w.set_world_era(Era::Future);
    assert!(progression::great_people::free_person(
        r, &mut w, ROME, class
    ));
    assert!(w.state().great_people().offer(class).is_none());
    assert!(w.state().quests().active().is_empty());
    w.edit_quests(|log| log.cleanup());
    assert_eq!(
        w.state().quests().previous(ROME, MOHENJO),
        Some(Quest::Recruit(class))
    );
    assert_eq!(w.state().quests().previous(CHINA, BOLOGNA), None);
    assert_eq!(w.state().effective_envoys(ROME, MOHENJO), 1);
    assert_eq!(w.state().effective_envoys(CHINA, BOLOGNA), 0);
}
