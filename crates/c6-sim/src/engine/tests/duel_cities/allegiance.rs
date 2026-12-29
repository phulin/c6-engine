use super::*;
use crate::diplomacy::loyalty::{self, Rebellion};
use crate::lifecycle::ownership;
use crate::{CityOrder, Command, ProgressionOrder, progression};
use c6_rules::{DistrictRole, GovernorKind::*, GovernorPromotion::*};

const BOLOGNA: PlayerId = PlayerId::new(3);

fn checkpoint(s: &GameState) -> Simulator {
    let saved = serde_json::to_vec(s).unwrap();
    let restored: GameState = serde_json::from_slice(&saved).unwrap();
    Simulator::from_snapshot(restored).with_runtime_verification(true)
}

fn rate(s: &GameState, id: CityId) -> i32 {
    loyalty::loyalty_per_turn_q8(stock_rules().0, s, &SimRuntime::rebuild(s), id)
}

#[test]
fn civic_titles_can_be_spent_while_idle_and_displaced_governors_remember_their_post() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let city = capital(&state, ROME);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    for civic in [
        ids.c_state_workforce,
        ids.c_early_empire,
        ids.c_state_workforce,
    ] {
        progression::grant_civic(r, &mut w, ROME, civic);
    }
    let praetorium = r
        .policies
        .iter()
        .find(|p| p.key == "praetorium")
        .unwrap()
        .kind;
    w.player_mut(ROME)
        .unwrap()
        .active_policies_mut()
        .push(praetorium);
    let mut sim = checkpoint(w.state());
    let baseline = rate(sim.state(), city);
    let appoint = |governor| Command::Progression(ProgressionOrder::AppointGovernor { governor });
    let assign =
        |governor| Command::Progression(ProgressionOrder::AssignGovernor { governor, city });
    let promote = |promotion| Command::Progression(ProgressionOrder::PromoteGovernor { promotion });
    assert_eq!(sim.state().players().get(ROME).unwrap().governor_titles, 2);
    sim.execute(ROME, appoint(Victor)).unwrap();
    assert!(sim.validate(ROME, &appoint(Victor)).is_err());
    assert!(sim.validate(ROME, &promote(Embrasure)).is_err());
    sim.execute(ROME, promote(GarrisonCommander)).unwrap();
    assert!(sim.validate(ROME, &appoint(Pingala)).is_err());
    assert_eq!(rate(sim.state(), city), baseline);
    let mut sim = checkpoint(sim.state());
    sim.execute(ROME, assign(Victor)).unwrap();
    assert_eq!(rate(sim.state(), city), baseline + 10 * 256);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    for _ in 0..3 {
        w.advance_governors(ROME);
    }
    assert_eq!(rate(w.state(), city), baseline + 14 * 256);
    w.player_mut(ROME).unwrap().set_governor_titles(1);
    w.assign_governor(ROME, Pingala, city);
    assert_eq!(rate(w.state(), city), baseline + 10 * 256);
    w.advance_governors(ROME);
    let mut resumed = checkpoint(w.state());
    resumed.execute(ROME, assign(Victor)).unwrap();
    let p = resumed.state().players().get(ROME).unwrap();
    assert!(p.has_governor(Pingala) && !p.is_established(Victor));
    assert_eq!(p.governor_titles, 0);
    let mut state = resumed.snapshot();
    state.world_mut(&mut log).advance_governors(ROME);
    assert_eq!(rate(&state, city), baseline + 14 * 256);
}

#[test]
fn liberation_clears_visiting_posts_and_protects_against_the_liberators_emissary() {
    let (r, _) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let city = capital(w.state(), BOLOGNA);
    let plot = w.state().cities().get(city).unwrap().plot;
    for actor in [ROME, CHINA] {
        w.set_met(actor, BOLOGNA);
        visibility::reveal_capital(r, &mut w, actor, plot);
        w.player_mut(actor).unwrap().set_governor_titles(2);
        loyalty::can_assign_governor(w.state(), actor, Amani, city).unwrap();
        w.assign_governor(actor, Amani, city);
        w.promote_governor(actor, Emissary);
        for _ in 0..5 {
            w.advance_governors(actor);
        }
        assert_eq!(w.state().effective_envoys(actor, BOLOGNA), 2);
    }
    ownership::transfer(r, &mut w, city, CHINA, 50);
    for actor in [ROME, CHINA] {
        let p = w.state().players().get(actor).unwrap();
        assert_eq!(p.governor_title_count(Amani), 2);
        assert_eq!(p.governor_at(city), None);
        assert!(p.governors.sites.is_empty());
        assert_eq!(w.state().effective_envoys(actor, BOLOGNA), 0);
    }
    assert!(!w.state().players().get(BOLOGNA).unwrap().alive);
    w.assign_governor(CHINA, Amani, city);
    ownership::transfer(r, &mut w, city, ROME, 50);
    w.set_pending_capture(Some(c6_state::PendingCapture {
        city,
        previous_owner: CHINA,
    }));
    let mut sim = checkpoint(w.state());
    sim.execute(
        ROME,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: CaptureDisposition::Liberate,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(
        (c.owner, c.identity.liberator, c.loyalty_q8()),
        (BOLOGNA, Some(ROME), 100 * 256)
    );
    assert!(!c.occupied);
    let before = rate(w.state(), city);
    let tokens = w.state().effective_envoys(ROME, BOLOGNA);
    loyalty::can_assign_governor(w.state(), ROME, Amani, city).unwrap();
    w.assign_governor(ROME, Amani, city);
    for _ in 0..4 {
        w.advance_governors(ROME);
    }
    assert_eq!(rate(w.state(), city), before);
    w.advance_governors(ROME);
    assert_eq!(w.state().effective_envoys(ROME, BOLOGNA), tokens + 2);
    assert_eq!(rate(w.state(), city), before + 4 * 256);
    w.set_war(ROME, BOLOGNA, true);
    assert!(loyalty::can_assign_governor(w.state(), ROME, Amani, city).is_err());
    assert_eq!(
        w.state().players().get(ROME).unwrap().governor_at(city),
        None
    );
}

#[test]
fn occupied_city_counts_a_based_fighter_only_while_on_site() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let city = capital(&state, CHINA);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.edit_city(city, |c| c.occupied = true);
    let plot = w.state().cities().get(city).unwrap().plot;
    let before = rate(w.state(), city);
    let fighter = spawn_unit(r, &mut w, CHINA, ids.fighter, plot, None);
    w.base_aircraft(fighter, c6_state::air::Base::Center(city));
    assert_eq!(rate(w.state(), city), before + 8 * 256);
    let patrol = w.state().board().geometry().neighbors_raw(plot)[0];
    w.patrol(fighter, Some(patrol));
    assert_eq!(rate(w.state(), city), before);
}

#[test]
fn defenders_use_the_pre_transfer_map_and_kept_accessions_start_fresh() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let home = capital(w.state(), CHINA);
    let center = w.state().cities().get(home).unwrap().plot;
    let b = w.state().board();
    let site = b
        .geometry()
        .neighborhood(center, 6)
        .find(|&plot| {
            b.geometry().distance(center, plot) >= 4
                && b.is_passable_land(plot)
                && b.natural_wonder(plot).is_none()
                && b.owner(plot).is_none()
                && !b.has_camp(plot)
                && !b.has_goody(plot)
        })
        .unwrap();
    let settler = spawn_unit(r, &mut w, CHINA, ids.settler, site, None);
    lifecycle::can_found_city(r, w.state(), CHINA, settler).unwrap();
    let city = lifecycle::apply_found_city(r, ids, &mut w, CHINA, settler, site, String::new());
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    let b = w.state().board();
    let available: Vec<_> = b
        .geometry()
        .neighborhood(site, 3)
        .filter(|&p| {
            b.is_passable_land(p)
                && b.district(p).is_none()
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .take(3)
        .collect();
    let kind = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Government)
        .unwrap()
        .kind;
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind,
            plot: available[0],
        },
    );
    w.assign_governor(CHINA, Victor, city);
    for _ in 0..3 {
        w.advance_governors(CHINA);
    }
    let free = ownership::rebel(r, &mut w, city, Rebellion::Free).unwrap();
    let c = w.state().cities().get(city).unwrap();
    let defenders = c.identity.independent.as_ref().unwrap().roster.clone();
    assert_eq!(
        defenders
            .iter()
            .map(|&u| w.state().units().get(u).unwrap().plot)
            .collect::<Vec<_>>(),
        available[1..]
    );
    assert!(w.state().board().district(available[0]).is_none());
    let p = w.state().players().get(CHINA).unwrap();
    assert!(p.has_governor(Victor) && p.governors.sites.is_empty());
    assert_eq!(p.governor_at(city), None);
    assert_eq!(p.governor_titles, 0);
    w.edit_city(home, |c| c.population = 25);
    w.edit_city(city, |c| {
        c.identity.rejected.insert(ROME.index());
        c.loyalty = 1;
    });
    let mut state = checkpoint(w.state()).snapshot();
    let mut w = state.world_mut(&mut log);
    let rt = SimRuntime::rebuild(w.state());
    let opening =
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), city);
    let target = loyalty::settle(r, &mut w, &rt, city, opening).unwrap();
    assert_eq!(target, Rebellion::Join(CHINA));
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.owner, free);
    assert_eq!(c.identity.accumulated.len(), 1);
    assert_eq!(c.identity.accumulated[0].0, CHINA);
    ownership::rebel(r, &mut w, city, target).unwrap();
    assert!(
        defenders
            .into_iter()
            .all(|u| w.state().units().get(u).is_none())
    );
    w.set_active_player(CHINA);
    ownership::queue_accession(&mut w, CHINA);
    let mut sim = checkpoint(w.state());
    sim.execute(
        CHINA,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: CaptureDisposition::Keep,
        }),
    )
    .unwrap();
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.owner, CHINA);
    assert!(c.identity.accumulated.is_empty() && c.identity.rejected.is_empty());
    assert!(!c.occupied);
    sim.execute(
        CHINA,
        Command::Progression(ProgressionOrder::AssignGovernor {
            governor: Victor,
            city,
        }),
    )
    .unwrap();
    assert!(
        !sim.state()
            .players()
            .get(CHINA)
            .unwrap()
            .is_established(Victor)
    );
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
fn forced_deactivation_resolves_unhandled_accessions_in_slot_order() {
    for human in [true, false] {
        let mut state = duel();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let mut player = w.player_mut(ROME).unwrap();
        if human {
            player.set_human_difficulty(Some(c6_rules::Difficulty::Deity));
        } else {
            player.set_computer_difficulty(Some(c6_rules::Difficulty::Deity));
        }
        let first = capital(w.state(), ROME);
        let second = capital(w.state(), BOLOGNA);
        w.transfer_city(second, ROME);
        for id in [first, second] {
            w.edit_city(id, |c| {
                c.identity.rebelled_from = Some(CHINA);
                c.identity.accumulated.push((ROME, 123));
                c.identity.rejected.insert(CHINA.index());
            });
        }
        ownership::queue_accession(&mut w, ROME);
        let mut sim = checkpoint(w.state());
        let expected = sim
            .state()
            .players()
            .get(ROME)
            .unwrap()
            .cities_in_slot_order()
            .collect::<Vec<_>>();
        let report = sim.execute(ROME, Command::ForceEndTurn).unwrap();
        let keeps = report
            .events
            .iter()
            .filter_map(|e| match e {
                crate::GameEvent::CaptureResolved {
                    city,
                    disposition: CaptureDisposition::Keep,
                    ..
                } => Some(*city),
                _ => None,
            })
            .collect::<Vec<_>>();
        if human {
            assert_eq!(keeps, expected);
        } else {
            assert!(keeps.is_empty());
        }
        assert!(sim.state().pending_capture().is_none());
        let restored = checkpoint(sim.state());
        for id in [first, second] {
            let c = restored.state().cities().get(id).unwrap();
            assert!(c.identity.rebelled_from.is_none());
            assert_eq!(c.identity.accumulated.is_empty(), human);
            assert_eq!(c.identity.rejected.is_empty(), human);
        }
        // A combat decision still blocks the forced request.
        let mut w = state.world_mut(&mut log);
        w.edit_city(first, |c| c.identity.rebelled_from = None);
        w.set_pending_capture(Some(c6_state::PendingCapture {
            city: first,
            previous_owner: CHINA,
        }));
        let mut sim = checkpoint(w.state());
        assert!(sim.execute(ROME, Command::ForceEndTurn).is_err());
        w.edit_city(first, |c| c.identity.gifted_from = Some(CHINA));
        let mut sim = checkpoint(w.state());
        sim.execute(ROME, Command::ForceEndTurn).unwrap();
        assert!(
            sim.state()
                .cities()
                .get(first)
                .unwrap()
                .identity
                .gifted_from
                .is_none()
        );
    }
}
