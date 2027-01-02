use super::*;
use crate::diplomacy::loyalty::{self, Rebellion};
use crate::lifecycle::ownership;
use crate::{CityOrder, Command, ProgressionOrder, progression};
use c6_core::{CivicKind, UnitKind};
use c6_rules::{DistrictRole, GovernorKind::*, GovernorPromotion::*};

const BOLOGNA: PlayerId = PlayerId::new(3);

fn checkpoint(s: &GameState) -> Simulator {
    let saved = serde_json::to_vec(s).unwrap();
    let restored: GameState = serde_json::from_slice(&saved).unwrap();
    Simulator::from_snapshot(restored)
}

fn rate(s: &GameState, id: CityId) -> i32 {
    loyalty::loyalty_per_turn_q8(s, id)
}

#[test]
fn civic_titles_can_be_spent_while_idle_and_displaced_governors_remember_their_post() {
    let r = stock_rules();
    let mut state = duel();
    let city = capital(&state, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for civic in [
        CivicKind::StateWorkforce,
        CivicKind::EarlyEmpire,
        CivicKind::StateWorkforce,
    ] {
        progression::grant_civic(&mut w, ROME, civic);
    }
    let praetorium = r
        .policies
        .iter()
        .find(|p| p.key == "praetorium")
        .unwrap()
        .kind;
    w.add_active_policy(ROME, praetorium);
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
    let mut w = state.world_mut(&mut context);
    for _ in 0..3 {
        w.advance_governors(ROME);
    }
    assert_eq!(rate(w.state(), city), baseline + 14 * 256);
    w.set_governor_titles(ROME, 1);
    w.appoint_governor(ROME, Pingala);
    w.assign_governor(ROME, Pingala, city);
    assert_eq!(rate(w.state(), city), baseline + 10 * 256);
    w.advance_governors(ROME);
    let mut resumed = checkpoint(w.state());
    resumed.execute(ROME, assign(Victor)).unwrap();
    let p = resumed.state().players().get(ROME).unwrap();
    assert!(p.has_governor(Pingala) && !p.is_established(Victor));
    assert_eq!(p.governor_titles, 0);
    let mut state = resumed.snapshot();
    state.world_mut(&mut context).advance_governors(ROME);
    assert_eq!(rate(&state, city), baseline + 14 * 256);
}

#[test]
fn liberation_clears_visiting_posts_and_protects_against_the_liberators_emissary() {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = capital(w.state(), BOLOGNA);
    let plot = w.state().cities().get(city).unwrap().plot;
    for actor in [ROME, CHINA] {
        w.set_met(actor, BOLOGNA);
        visibility::reveal_capital(&mut w, actor, plot);
        w.set_governor_titles(actor, 2);
        assert!(loyalty::can_assign_governor(w.state(), actor, Amani, city).is_err());
        w.appoint_governor(actor, Amani);
        loyalty::can_assign_governor(w.state(), actor, Amani, city).unwrap();
        w.assign_governor(actor, Amani, city);
        w.promote_governor(actor, Emissary);
        for _ in 0..5 {
            w.advance_governors(actor);
        }
        assert_eq!(w.state().effective_envoys(actor, BOLOGNA), 2);
    }
    ownership::transfer(&mut w, city, CHINA, 50);
    for actor in [ROME, CHINA] {
        let p = w.state().players().get(actor).unwrap();
        assert_eq!(p.governor_title_count(Amani), 2);
        assert_eq!(p.governor_at(city), None);
        assert!(p.governors.sites.is_empty());
        assert_eq!(w.state().effective_envoys(actor, BOLOGNA), 0);
    }
    assert!(!w.state().players().get(BOLOGNA).unwrap().alive);
    w.appoint_governor(CHINA, Amani);
    w.assign_governor(CHINA, Amani, city);
    ownership::transfer(&mut w, city, ROME, 50);
    w.set_pending_capture(Some(crate::state::PendingCapture {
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
    let mut w = state.world_mut(&mut context);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(
        (c.owner, c.identity.liberator, c.loyalty_q8()),
        (BOLOGNA, Some(ROME), 100 * 256)
    );
    assert!(!c.occupied);
    let before = rate(w.state(), city);
    let tokens = w.state().effective_envoys(ROME, BOLOGNA);
    loyalty::can_assign_governor(w.state(), ROME, Amani, city).unwrap();
    w.appoint_governor(ROME, Amani);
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
    let mut state = duel();
    let city = capital(&state, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_city_occupied(city, true);
    let plot = w.state().cities().get(city).unwrap().plot;
    let before = rate(w.state(), city);
    let fighter = spawn_unit(&mut w, CHINA, UnitKind::Fighter, plot, None);
    w.base_aircraft(fighter, crate::state::air::Base::Center(city));
    assert_eq!(rate(w.state(), city), before + 8 * 256);
    let patrol = w.state().board().geometry().neighbors_raw(plot)[0];
    w.patrol(fighter, Some(patrol));
    assert_eq!(rate(w.state(), city), before);
}

#[test]
fn defenders_use_the_pre_transfer_map_and_kept_accessions_start_fresh() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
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
    let settler = spawn_unit(&mut w, CHINA, UnitKind::Settler, site, None);
    lifecycle::can_found_city(w.state(), CHINA, settler).unwrap();
    let city = lifecycle::apply_found_city(&mut w, CHINA, settler, site, String::new());
    visibility::refresh_all(&mut w);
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
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind,
            plot: available[0],
        },
    );
    w.appoint_governor(CHINA, Victor);
    w.assign_governor(CHINA, Victor, city);
    for _ in 0..3 {
        w.advance_governors(CHINA);
    }
    let free = ownership::rebel(&mut w, city, Rebellion::Free).unwrap();
    assert_eq!(
        w.state()
            .players()
            .get(CHINA)
            .unwrap()
            .net_loyalty_transfers,
        -1
    );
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
    w.set_city_population(home, 25);
    w.set_city_rejected_independence(city, ROME, true);
    w.set_city_loyalty(city, 1);
    let mut state = checkpoint(w.state()).snapshot();
    let mut w = state.world_mut(&mut context);
    let opening = economy::opening_yields(w.state(), city);
    let target = loyalty::settle(&mut w, city, opening).unwrap();
    assert_eq!(target, Rebellion::Join(CHINA));
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.owner, free);
    assert_eq!(c.identity.accumulated.len(), 1);
    assert_eq!(c.identity.accumulated[0].0, CHINA);
    w.set_human_difficulty(CHINA, Some(c6_rules::Difficulty::Prince));
    ownership::rebel(&mut w, city, target).unwrap();
    assert_eq!(
        w.state()
            .players()
            .get(CHINA)
            .unwrap()
            .net_loyalty_transfers,
        0
    );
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
}

#[test]
fn forced_deactivation_resolves_unhandled_accessions_in_slot_order() {
    for human in [true, false] {
        let mut state = duel();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if human {
            w.set_human_difficulty(ROME, Some(c6_rules::Difficulty::Deity));
        } else {
            w.set_computer_difficulty(ROME, Some(c6_rules::Difficulty::Deity));
        }
        let first = capital(w.state(), ROME);
        let second = capital(w.state(), BOLOGNA);
        w.transfer_city(second, ROME);
        for id in [first, second] {
            w.set_city_rebelled_from(id, Some(CHINA));
            let mut accumulated = w
                .state()
                .cities()
                .get(id)
                .unwrap()
                .identity
                .accumulated
                .clone();
            accumulated.push((ROME, 123));
            w.set_city_identity_accumulated(id, accumulated);
            w.set_city_rejected_independence(id, CHINA, true);
        }
        if human {
            ownership::queue_accession(&mut w, ROME);
        }
        let mut sim = checkpoint(w.state());
        sim.execute(ROME, Command::ForceEndTurn).unwrap();
        assert!(sim.state().pending_capture().is_none());
        let restored = checkpoint(sim.state());
        for id in [first, second] {
            let c = restored.state().cities().get(id).unwrap();
            assert!(c.identity.rebelled_from.is_none());
            assert_eq!(c.identity.accumulated.is_empty(), human);
            assert_eq!(c.identity.rejected.is_empty(), human);
        }
        // A conquest ahead of the second accession also drains both decisions.
        let mut w = state.world_mut(&mut context);
        w.set_city_identity_rebelled_from(first, None);
        w.set_pending_capture(Some(crate::state::PendingCapture {
            city: first,
            previous_owner: CHINA,
        }));
        let mut sim = checkpoint(w.state());
        sim.execute(ROME, Command::ForceEndTurn).unwrap();
        assert!(sim.state().pending_capture().is_none());
        assert!(
            sim.state()
                .cities()
                .get(second)
                .unwrap()
                .identity
                .rebelled_from
                .is_none()
        );
        // Windows 76, 1253424. A computer can issue further unit orders
        // after keeping the conquest, before end-turn accession cleanup.
        let mut after = state.clone();
        ownership::resolve(
            &mut after.world_mut(&mut context),
            first,
            CaptureDisposition::Keep,
        );
        assert_eq!(
            after.pending_capture().map(|c| c.city),
            human.then_some(second)
        );
        let mut w = state.world_mut(&mut context);
        w.set_city_identity_gifted_from(first, Some(CHINA));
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

#[test]
fn transferred_monument_loses_both_grants_on_pillage_and_repairs_only_one() {
    let mut state = duel();
    let city = capital(&state, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let monument = BuildingKind::Monument;
    w.add_city_building(city, monument);
    w.transfer_city(city, ROME);
    let stacked = rate(w.state(), city);
    w.set_city_building_pillaged(city, monument, true);
    assert_eq!(rate(w.state(), city), stacked - 2 * 256);
    w.set_city_building_pillaged(city, monument, false);
    assert_eq!(rate(w.state(), city), stacked - 256);
}
