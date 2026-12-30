use super::*;
use crate::{CaptureDisposition, Command, DiplomacyOrder, world::spawn_unit};
use c6_rules::{CityStateCategory, Era};
use crate::state::congress::{Issue, Resolution, Target, Vote};
use diplomacy::{congress, levy, war};

fn reload(s: &GameState) -> GameState {
    serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap()
}

fn policy(key: &str) -> c6_core::PolicyKind {
    stock_rules()
        .0
        .policies
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind
}

#[test]
fn papal_primacy_follows_real_grants_and_losses_but_ignores_amani() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = capital(&w, BOLOGNA);
    let religion = w.insert_religion(crate::state::Religion {
        id: c6_core::ReligionId::NONE,
        founder: ROME,
        holy_city: capital(&w, ROME),
        founder_belief: r
            .beliefs
            .iter()
            .find(|b| b.key == "papal_primacy")
            .unwrap()
            .id,
        follower_belief: ids.belief_work_ethic,
        worship: None,
        enhancer: None,
    });
    w.set_met(ROME, BOLOGNA);
    w.player_mut(ROME)
        .unwrap()
        .active_policies_mut()
        .push(policy("diplomatic_league"));
    w.assign_governor(ROME, GovernorKind::Amani, city);
    let before = diplomacy::influence::Influence::ambassador(w.state(), ROME).unwrap();
    for _ in 0..5 {
        w.advance_governors(ROME);
    }
    before.resolve(r, &mut w, ROME);
    let pressure = |s: &GameState| s.cities().get(city).unwrap().pressure_q8(religion);
    assert_eq!(pressure(w.state()), 0);
    send(&mut w, ROME, BOLOGNA, 1);
    assert_eq!(w.state().effective_envoys(ROME, BOLOGNA), 4);
    assert_eq!(pressure(w.state()), 400 * 256);
    let mut state = reload(w.state());
    let mut w = state.world_mut(&mut context);
    war::declare_agreed(
        r,
        ids,
        &mut w,
        ROME,
        BOLOGNA,
        WarCause::Surprise,
        &mut vec![],
    );
    assert_eq!(w.state().effective_envoys(ROME, BOLOGNA), 0);
    assert_eq!(pressure(w.state()), 600 * 256);
    w.player_mut(ROME).unwrap().set_envoys_available(1);
    assert!(diplomacy::can_send_envoy(w.state(), ROME, BOLOGNA).is_err());
}

#[test]
fn containment_switch_returns_survivors_before_new_patron_war_expulsion() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for minor in [MOHENJO, BOLOGNA] {
        for major in [ROME, CHINA] {
            w.set_met(major, minor);
        }
    }
    send(&mut w, ROME, BOLOGNA, 3);
    send(&mut w, CHINA, BOLOGNA, 2);
    send(&mut w, CHINA, MOHENJO, 3);
    w.player_mut(CHINA).unwrap().set_government(ids.oligarchy);
    w.player_mut(CHINA)
        .unwrap()
        .active_policies_mut()
        .push(policy("containment"));
    w.player_mut(CHINA).unwrap().set_envoys_available(1);
    w.player_mut(ROME).unwrap().set_gold(100_000);
    let city = capital(&w, BOLOGNA);
    let plot = w.state().cities().get(city).unwrap().plot;
    for id in w.state().players().get(BOLOGNA).unwrap().units.clone() {
        w.remove_unit(id);
    }
    let sites: Vec<_> = w
        .state()
        .board()
        .geometry()
        .neighborhood(plot, 3)
        .filter(|&p| p != plot && w.state().board().is_passable_land(p))
        .take(3)
        .collect();
    assert_eq!(sites.len(), 3);
    for (unit, plot) in [ids.warrior, ids.archer, ids.battering_ram]
        .into_iter()
        .zip(sites)
    {
        spawn_unit(r, &mut w, BOLOGNA, unit, plot, None);
    }
    let cost = levy::cost(r, w.state(), ROME, BOLOGNA).unwrap();
    assert_eq!(
        cost,
        100 * i64::from(
            r.unit(ids.warrior).cost + r.unit(ids.archer).cost + r.unit(ids.battering_ram).cost
        )
    );
    let order: Vec<_> = w
        .state()
        .players()
        .get(BOLOGNA)
        .unwrap()
        .units_in_slot_order()
        .map(|id| w.state().units().get(id).unwrap().kind)
        .collect();
    levy::apply(r, &mut w, ROME, BOLOGNA, cost);
    let troops = &w.state().diplomacy().levies()[0].units;
    let by_kind = |id| w.state().units().get(id).unwrap().kind;
    assert_eq!(troops.len(), 3);
    assert!(troops.iter().copied().map(by_kind).eq(order));
    // Reused local slots need not follow the order in which we spawned the units.
    let [survivor, killed, seized] = [ids.warrior, ids.archer, ids.battering_ram].map(|kind| {
        troops
            .iter()
            .copied()
            .find(|&id| by_kind(id) == kind)
            .unwrap()
    });
    w.remove_unit(killed);
    w.transfer_unit(seized, CHINA);
    assert!(!w.state().diplomacy().is_levied(seized));
    w.transfer_unit(seized, ROME);
    let roman = w.state().cities().get(capital(&w, ROME)).unwrap();
    let inside = roman
        .territory
        .iter()
        .copied()
        .find(|&p| p != roman.plot && w.state().board().is_passable_land(p))
        .unwrap();
    w.move_unit(survivor, inside);
    // The provider previously scouted the frontier. Expulsion only searches revealed land.
    w.update_player_sight(BOLOGNA, |s, b, _| {
        for p in b.geometry().neighborhood(inside, 4) {
            s.discovered.insert(p.index());
        }
    });
    war::declare_agreed(r, ids, &mut w, ROME, CHINA, WarCause::Surprise, &mut vec![]);
    assert!(w.state().is_at_war(BOLOGNA, MOHENJO));
    assert!(diplomacy::can_send_envoy(w.state(), CHINA, BOLOGNA).is_ok());
    // Publish the staged foundations, transferred units and border
    // changes before taking a snapshot for the envoy command.
    crate::visibility::refresh_all(r, &mut w);
    w.set_active_player(CHINA);
    let execute = |state| {
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        sim.execute(
            CHINA,
            Command::Diplomacy(DiplomacyOrder::SendEnvoy {
                city_state: BOLOGNA,
            }),
        )
        .unwrap();
        sim.snapshot()
    };
    let after = execute(reload(w.state()));
    assert_eq!(after, execute(w.state().clone()));
    assert_eq!(after.suzerain(BOLOGNA), Some(CHINA));
    assert!(after.diplomacy().levies().is_empty());
    assert!(after.is_at_war(BOLOGNA, ROME));
    assert!(!after.is_at_war(BOLOGNA, MOHENJO));
    assert!(after.diplomacy().has_open_borders(BOLOGNA, CHINA));
    assert_eq!(after.units().get(seized).unwrap().owner, ROME);
    let roster = &after.players().get(BOLOGNA).unwrap().units;
    assert_eq!(roster.len(), 1);
    let returned = after.units().get(roster[0]).unwrap();
    assert_eq!(returned.kind, ids.warrior);
    assert_ne!(after.board().owner(returned.plot), Some(ROME));
}

fn sovereignty(w: &mut WorldMut<'_>, category: CityStateCategory, support: bool) {
    w.edit_congress(|session| session.agenda.push(Issue::Sovereignty));
    for actor in [ROME, CHINA] {
        let vote = Vote {
            choice: Resolution {
                target: Target::CityStates(category),
                support,
            },
            votes: 1,
        };
        congress::validate(w.state(), actor, vote).unwrap();
        congress::cast(w, actor, vote);
    }
    congress::resolve(stock_rules().0, w, &mut vec![]);
}

#[test]
fn sovereignty_expires_on_resolution_and_never_transfers_command() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_world_era(Era::Medieval);
    let rome = capital(&w, ROME);
    w.add_city_building(rome, ids.library);
    let housing = |w: &WorldMut<'_>| economy::city_housing(r, w.state(), rome);
    let points = |w: &mut WorldMut<'_>| {
        progression::great_people::settle_great_people(r, ids, w, ROME);
        w.state().players().get(ROME).unwrap().gp_earned[GreatPersonClass::Scientist as usize]
    };
    let base = (housing(&w), points(&mut w));
    for minor in [BOLOGNA, MOHENJO] {
        w.set_met(ROME, minor);
        send(&mut w, ROME, minor, 3);
    }
    let plot = w.state().cities().get(capital(&w, MOHENJO)).unwrap().plot;
    spawn_unit(r, &mut w, MOHENJO, ids.warrior, plot, None);
    w.player_mut(ROME).unwrap().set_gold(100_000);
    sovereignty(&mut w, CityStateCategory::Cultural, false);
    assert_eq!((housing(&w), points(&mut w)), (base.0, base.1 + 100));
    let cost = levy::cost(r, w.state(), ROME, MOHENJO).unwrap();
    levy::apply(r, &mut w, ROME, MOHENJO, cost);
    let mut state = reload(w.state());
    let mut w = state.world_mut(&mut context);
    sovereignty(&mut w, CityStateCategory::Scientific, false);
    assert_eq!((housing(&w), points(&mut w)), (base.0 + 2, base.1));
    sovereignty(&mut w, CityStateCategory::Scientific, true);
    assert_eq!(points(&mut w), base.1 + 100);
    let expires = w.state().diplomacy().levies()[0].expires;
    assert_eq!(expires, w.state().turn() + 29);
    w.set_turn(expires);
    diplomacy::settle_influence(&mut w, BOLOGNA);
    assert_eq!(w.state().diplomacy().levies().len(), 1);
    diplomacy::settle_influence(&mut w, MOHENJO);
    assert!(w.state().diplomacy().levies().is_empty());
    assert_eq!(w.state().suzerain(MOHENJO), Some(ROME));
}

#[test]
fn liberation_rebuilds_the_delegation_only_at_the_current_world_era() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(ROME, MOHENJO);
    send(&mut w, ROME, MOHENJO, 4);
    let city = capital(&w, MOHENJO);
    lifecycle::ownership::transfer(r, &mut w, city, CHINA, 100);
    assert!(!w.state().players().get(MOHENJO).unwrap().alive);
    war::declare_agreed(r, ids, &mut w, ROME, CHINA, WarCause::Surprise, &mut vec![]);
    lifecycle::ownership::transfer(r, &mut w, city, ROME, 100);
    w.set_active_player(ROME);
    for (era, count) in [
        (Era::Ancient, 2),
        (Era::Classical, 3),
        (Era::Industrial, 6),
        (Era::Modern, 9),
    ] {
        let mut state = reload(w.state());
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_world_era(era);
        lifecycle::ownership::resolve(r, &mut w, city, CaptureDisposition::Liberate);
        war::align_minors(r, &mut w, &mut vec![]);
        assert_eq!(w.state().effective_envoys(ROME, MOHENJO), count);
        assert_eq!(w.state().suzerain(MOHENJO), (count >= 3).then_some(ROME));
        assert_eq!(w.state().is_at_war(MOHENJO, CHINA), count >= 3);
    }
}

#[test]
fn simultaneous_puppeteer_withdrawals_realign_both_fronts_in_seat_order() {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let seats = [(ROME, MOHENJO, CHINA), (CHINA, BOLOGNA, ROME)];
    for (patron, minor, rival) in seats {
        w.set_met(patron, minor);
        w.set_met(rival, minor);
        send(&mut w, patron, minor, 1);
        send(&mut w, rival, minor, 3);
        w.assign_governor(patron, GovernorKind::Amani, capital(&w, minor));
        for _ in 0..5 {
            w.advance_governors(patron);
        }
        assert_eq!(w.state().suzerain(minor), None);
        w.player_mut(patron).unwrap().set_governor_titles(1);
        w.promote_governor(patron, c6_rules::GovernorPromotion::Puppeteer);
        assert_eq!(w.state().effective_envoys(patron, minor), 6);
    }
    war::declare_agreed(r, ids, &mut w, ROME, CHINA, WarCause::Surprise, &mut vec![]);
    let switch = |mut state: GameState, reverse: bool| {
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let mut changes = seats;
        if reverse {
            changes.reverse();
        }
        for (patron, minor, rival) in changes {
            assert!(w.state().is_at_war(minor, rival));
            w.unassign_governor(patron, capital(&w, minor));
        }
        let mut events = vec![];
        war::align_minors(r, &mut w, &mut events);
        for (former, minor, current) in seats {
            assert_eq!(w.state().suzerain(minor), Some(current));
            assert_eq!(
                w.state().diplomacy().war_cause(minor, former),
                Some(WarCause::Suzerain(current))
            );
            assert!(!w.state().is_at_war(minor, current));
            assert!(w.state().diplomacy().has_open_borders(minor, current));
            assert!(!w.state().diplomacy().has_open_borders(minor, former));
        }
        assert!(w.state().is_at_war(MOHENJO, BOLOGNA));
        let mut repeat = vec![];
        war::align_minors(r, &mut w, &mut repeat);
        assert!(repeat.is_empty());
        (state, events)
    };
    assert_eq!(
        switch(w.state().clone(), false),
        switch(reload(w.state()), true)
    );
}

#[test]
fn withdrawing_minor_clears_only_its_own_outgoing_block_in_either_declaration_order() {
    for reverse in [false, true] {
        let mut state = duel();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for (patron, host) in [(ROME, MOHENJO), (CHINA, BOLOGNA)] {
            w.set_met(patron, host);
            w.add_envoys(patron, host, 3);
        }
        w.set_met(CHINA, MOHENJO);
        w.add_envoys(CHINA, MOHENJO, 2);
        w.set_war(ROME, CHINA, true);
        w.begin_war(MOHENJO, CHINA, WarCause::Suzerain(ROME));
        w.begin_war(BOLOGNA, ROME, WarCause::Suzerain(CHINA));
        let mut sides = [(MOHENJO, BOLOGNA, ROME), (BOLOGNA, MOHENJO, CHINA)];
        if reverse {
            sides.reverse();
        }
        for (a, b, patron) in sides {
            w.begin_war(a, b, WarCause::Suzerain(patron));
        }
        send(&mut w, CHINA, MOHENJO, 1);
        let d = w.state().diplomacy();
        assert!(d.war_mask(MOHENJO).is_empty());
        assert!(d.at_war(BOLOGNA, ROME));
        assert_eq!(d.get(MOHENJO, BOLOGNA).peace_until, 0);
        assert!(!d.get(MOHENJO, BOLOGNA).influence_blocked);
        assert!(d.get(BOLOGNA, MOHENJO).influence_blocked);
    }
}
