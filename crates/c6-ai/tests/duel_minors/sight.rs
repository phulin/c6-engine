//! Checkpoints from the two opening warrior encounters. Stage the later
//! diplomatic and military conditions, then execute both sides’ orders.
use super::*;
use c6_ai::{MatchSnapshot, NpcDriver};
use c6_core::EntityId;
use c6_rules::Alliance;
use c6_sim::WorldMut;
use c6_sim::{diplomacy::deals::Order as Treaty, visibility};
use c6_sim::state::{
    diplomacy::{Deal, Terms},
    intelligence::Source,
};

fn check(sim: &Simulator) {
    let mut state = sim.snapshot();
    visibility::refresh_all(
        sim.rules(),
        &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
    );
    for observer in [ROME, QIN, AYUTTHAYA, ZANZIBAR] {
        let live = view(sim, observer).player();
        let rebuilt = state.players().get(observer).unwrap();
        assert_eq!(live.visible, rebuilt.visible);
        assert_eq!(live.detection, rebuilt.detection);
        assert_eq!(live.discovered, rebuilt.discovered);
        assert_eq!(live.remembered, rebuilt.remembered);
    }
    assert_eq!(state.rng().gameplay, sim.state().rng().gameplay);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    sim.runtime()
        .verify_navigation(sim.rules(), sim.state())
        .unwrap();
}

fn replay(sim: &mut Simulator, cmd: Command) {
    let actor = sim.state().active_player();
    let snap = MatchSnapshot {
        state: sim.snapshot(),
        npc_ai: NpcDriver::new().state().clone(),
        policy_rng: sim.state().rng().policy,
    };
    let saved: MatchSnapshot = bincode::deserialize(&bincode::serialize(&snap).unwrap()).unwrap();
    assert!(saved == snap);
    let mut cold = Simulator::from_snapshot(saved.state).with_runtime_verification(true);
    sim.validate(actor, &cmd).unwrap();
    let report = sim.execute(actor, cmd.clone()).unwrap();
    assert_eq!(cold.execute(actor, cmd).unwrap(), report);
    assert!(sim.state() == cold.state());
    check(sim);
}

fn capital(s: &GameState, owner: PlayerId) -> PlotId {
    s.cities()
        .get(s.players().get(owner).unwrap().capital)
        .unwrap()
        .plot
}
fn archive(w: &mut WorldMut<'_>, owner: PlayerId, plot: PlotId) {
    let memory =
        visibility::snapshot_plot_for_player(c6_rules::stock_rules().0, w.state(), owner, plot);
    w.remember_plot(owner, plot, memory);
}

fn alliance() -> Terms {
    Terms {
        alliance: Some(Alliance::Military),
        ..Default::default()
    }
}

fn offer(to: PlayerId) -> Command {
    Command::Deal(Treaty::Offer {
        to,
        terms: alliance(),
    })
}
fn envoy(city_state: PlayerId) -> Command {
    Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state })
}

#[test]
fn minor_archive_meets_plot_owners_and_the_new_patron_can_act_immediately() {
    let mut state = opening().snapshot();
    let roman = capital(&state, ROME);
    let minor = capital(&state, AYUTTHAYA);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    archive(&mut w, ZANZIBAR, roman);
    archive(&mut w, ZANZIBAR, minor);
    w.add_envoys(QIN, ZANZIBAR, 1);
    w.player_mut(QIN).unwrap().set_envoys_available(2);
    let mut sim = restore(&state);
    let v = view(&sim, QIN);
    assert!(!v.has_met(ROME) && !v.has_met(AYUTTHAYA));
    assert!(!v.can_send_envoy(AYUTTHAYA));
    assert_eq!(v.diplomatic_sources(ROME), None);
    assert!(sim.execute(QIN, envoy(AYUTTHAYA)).is_err());
    assert!(sim.state() == &state);
    replay(&mut sim, envoy(ZANZIBAR));
    let v = view(&sim, QIN);
    assert!(v.has_met(ROME) && view(&sim, ROME).has_met(QIN));
    assert_eq!(v.diplomatic_visibility(ROME), Some(0));
    assert_eq!(v.gossip_contact(ROME), None);
    for actor in [ROME, QIN] {
        assert!(
            view(&sim, actor)
                .player()
                .tech_boosts
                .contains(sim.stock_ids().writing.index())
        );
    }
    for plot in [roman, minor] {
        assert!(v.is_discovered(plot) && !v.is_visible(plot));
        assert!(!v.iter_visible_foreign_units().any(|u| u.plot == plot));
    }
    assert!(v.can_send_envoy(AYUTTHAYA));
    assert!(v.city_state_quest(AYUTTHAYA).is_some());
    assert_eq!(v.effective_envoys(AYUTTHAYA), Some(0));
    assert_eq!(view(&sim, ROME).effective_envoys(AYUTTHAYA), Some(1));
    replay(&mut sim, envoy(AYUTTHAYA));
    assert_eq!(view(&sim, QIN).effective_envoys(AYUTTHAYA), Some(1));
}

#[test]
fn alliance_copies_existing_maps_once_and_renewal_cannot_relay_later_suzerain_sight() {
    let mut state = opening().snapshot();
    let zanzibar = capital(&state, ZANZIBAR);
    let rome = capital(&state, ROME);
    let china = capital(&state, QIN);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let ids = c6_rules::stock_rules().1;
    for owner in [ROME, QIN] {
        w.player_mut(owner)
            .unwrap()
            .insert_civic(ids.c_civil_service);
    }
    w.set_met(ROME, QIN);
    w.set_alliance_points(ROME, QIN, 320);
    w.add_deal(Deal {
        from: ROME,
        to: QIN,
        active: true,
        expires: 31,
        terms: Terms {
            friendship: true,
            ..Default::default()
        },
    });
    w.add_envoys(QIN, ZANZIBAR, 1);
    w.player_mut(QIN).unwrap().set_envoys_available(1);
    let remote = (0..w.state().board().plot_count())
        .map(PlotId::from_index)
        .find(|p| {
            !w.state()
                .players()
                .iter()
                // The hidden Free Cities seat already has the full survey.
                .filter(|(_, v)| v.kind != c6_sim::state::PlayerKind::FreeCities)
                .any(|(_, v)| v.discovered.contains(p.index()))
                && w.state().board().owner(*p).is_none()
        })
        .unwrap();
    archive(&mut w, ZANZIBAR, remote);
    let mut sim = restore(&state);
    assert!(view(&sim, QIN).can_offer_alliance(ROME, Alliance::Military));
    replay(&mut sim, offer(ROME));
    assert!(!view(&sim, ROME).is_discovered(zanzibar));
    until(&mut sim, ROME);
    replay(&mut sim, Command::Deal(Treaty::Accept { from: QIN }));
    for (actor, other, plot) in [(ROME, QIN, china), (QIN, ROME, rome)] {
        let v = view(&sim, actor);
        assert!(v.is_visible(plot));
        assert!(
            v.diplomatic_sources(other)
                .unwrap()
                .sources()
                .any(|s| s == Source::Alliance)
        );
        assert!(!v.can_offer_alliance(other, Alliance::Military));
    }
    let v = view(&sim, ROME);
    assert_eq!(v.effective_envoys(ZANZIBAR), Some(0));
    assert!(v.city_state_quest(ZANZIBAR).is_some());
    assert!(v.is_discovered(zanzibar) && !v.is_visible(zanzibar));
    until(&mut sim, QIN);
    replay(&mut sim, envoy(ZANZIBAR));
    assert!(view(&sim, QIN).is_visible(zanzibar));
    assert!(view(&sim, QIN).is_discovered(remote));
    assert!(!view(&sim, ROME).is_visible(zanzibar));
    assert!(!view(&sim, ROME).is_discovered(remote));
    let mut state = sim.snapshot();
    let expiry = state
        .diplomacy()
        .deals()
        .iter()
        .find(|d| d.active && d.terms.alliance.is_some())
        .unwrap()
        .expires;
    state.world_mut(&mut context).set_turn(expiry - 5);
    let mut sim = restore(&state);
    assert!(!view(&sim, QIN).can_offer_alliance(ROME, Alliance::Cultural));
    replay(&mut sim, offer(ROME));
    until(&mut sim, ROME);
    replay(&mut sim, Command::Deal(Treaty::Accept { from: QIN }));
    assert!(view(&sim, ROME).is_visible(china));
    assert!(!view(&sim, ROME).is_discovered(remote));
    assert!(!view(&sim, ROME).is_visible(zanzibar));
    assert!(
        view(&sim, ROME)
            .iter_deals()
            .any(|d| d.active && d.expires > expiry)
    );
}

#[test]
fn last_alliance_level_grants_contact_before_expiry_and_preserves_private_gossip() {
    let mut state = opening().snapshot();
    let china = capital(&state, QIN);
    let roman = capital(&state, ROME);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let expires = w.state().turn();
    w.set_met(ROME, QIN);
    w.set_alliance_points(ROME, QIN, 316);
    w.add_deal(Deal {
        from: ROME,
        to: QIN,
        active: true,
        expires,
        terms: alliance(),
    });
    let mut sim = restore(&state);
    until(&mut sim, ZANZIBAR);
    assert_eq!(
        view(&sim, QIN).gossip_contact(ROME).unwrap().source,
        Some(Source::Alliance)
    );
    assert!(!view(&sim, ROME).has_met(ZANZIBAR));
    while sim.state().turn() == expires {
        replay(&mut sim, Command::EndTurn);
    }
    assert_eq!(sim.state().active_player(), ROME);
    for (actor, other, plot, minor) in [(ROME, QIN, china, ZANZIBAR), (QIN, ROME, roman, AYUTTHAYA)]
    {
        let v = view(&sim, actor);
        assert!(v.is_discovered(plot) && !v.is_visible(plot));
        assert!(v.has_met(minor) && v.city_state_quest(minor).is_some());
        assert_eq!(v.effective_envoys(minor), Some(0));
        assert_eq!(v.diplomatic_visibility(other), Some(0));
        assert_eq!(v.relation(other).unwrap().alliance_points, 320);
        assert!(!v.relation(other).unwrap().alliance);
    }
    assert_eq!(
        view(&sim, QIN).gossip_contact(ROME).unwrap().source,
        Some(Source::Alliance)
    );
    until(&mut sim, QIN);
    finish(&mut sim);
    assert_eq!(view(&sim, QIN).gossip_contact(ROME).unwrap().level, 0);
}

#[test]
fn a_scientist_quest_introduces_a_concealed_owner_then_an_envoy_tie_removes_the_view() {
    let opening = opening();
    let mut state = opening.snapshot();
    let ids = opening.stock_ids();
    let r = opening.rules();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    super::rounds::assign(&mut w, QIN, ZANZIBAR, Quest::Recruit(Scientist));
    let camo = r
        .promotions
        .iter()
        .find(|p| p.key == "camouflage")
        .unwrap()
        .kind;
    let site = view(&opening, ZANZIBAR)
        .player()
        .visible
        .iter_ones()
        .map(PlotId::from_index)
        .find(|&plot| {
            let b = w.state().board();
            !b.terrain(plot).is_water()
                && b.owner(plot).is_none()
                && !view(&opening, ZANZIBAR)
                    .player()
                    .detection
                    .contains(plot.index())
                && !view(&opening, QIN).is_visible(plot)
                && opening.runtime().units_at(plot).next().is_none()
                && view(&opening, QIN)
                    .owned_units()
                    .all(|(_, u)| b.geometry().distance(u.plot, plot) > 2)
        })
        .unwrap();
    let mut scout = *view(&opening, ROME).owned_units().next().unwrap().1;
    scout.id = c6_core::UnitId::NONE;
    scout.kind = ids.scout;
    scout.plot = site;
    scout.promotions.insert(camo.index());
    let hidden = w.spawn_unit(scout);
    let city = view(&opening, QIN).player().capital;
    w.add_city_building(city, ids.library);
    w.player_mut(QIN).unwrap().set_gold(300_000);
    w.add_envoys(QIN, ZANZIBAR, 1);
    visibility::refresh_all(r, &mut w);
    assert!(w.state().diplomacy().has_met(ROME, ZANZIBAR));
    w.add_envoys(ROME, ZANZIBAR, 2);
    w.player_mut(ROME).unwrap().set_envoys_available(1);
    let mut sim = restore(&state);
    assert!(!view(&sim, QIN).has_met(ROME));
    assert!(!view(&sim, QIN).is_visible(site));
    let person = state.great_people().offer(Scientist).unwrap().person;
    replay(
        &mut sim,
        Command::GreatPerson(Order::Patronize(person, Currency::Gold)),
    );
    let v = view(&sim, QIN);
    assert_eq!(v.city_state_quest(ZANZIBAR), None);
    assert_eq!(sim.state().suzerain(ZANZIBAR), Some(QIN));
    assert!(v.has_met(ROME) && v.is_visible(site));
    assert!(!v.player().detection.contains(site.index()));
    assert!(!v.iter_visible_foreign_units().any(|u| u.id == hidden));
    assert!(view(&sim, ROME).own_unit(hidden).is_some());
    until(&mut sim, ROME);
    replay(&mut sim, envoy(ZANZIBAR));
    assert_eq!(sim.state().suzerain(ZANZIBAR), None);
    let v = view(&sim, QIN);
    assert!(v.has_met(ROME) && v.is_discovered(site) && !v.is_visible(site));
    assert_eq!(v.levy_cost(ZANZIBAR), None);
}

#[test]
fn defeat_breaks_a_delegation_tie_before_the_next_activation() {
    let opening = opening();
    let mut state = opening.snapshot();
    let zanzibar = capital(&state, ZANZIBAR);
    let archive_site = (0..state.board().plot_count())
        .map(PlotId::from_index)
        .find(|&p| {
            !view(&opening, QIN).is_discovered(p)
                && !view(&opening, ZANZIBAR).is_discovered(p)
                && state.board().owner(p).is_none()
        })
        .unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(ROME, QIN);
    w.set_met(ROME, ZANZIBAR);
    w.add_envoys(QIN, ZANZIBAR, 2);
    w.add_envoys(ROME, ZANZIBAR, 3);
    archive(&mut w, ZANZIBAR, archive_site);
    w.set_active_player(ZANZIBAR);
    w.remove_city(view(&opening, ROME).player().capital)
        .unwrap();
    let mut sim = restore(&state);
    assert_eq!(sim.state().suzerain(ZANZIBAR), None);
    assert!(!view(&sim, QIN).is_visible(zanzibar));
    replay(&mut sim, Command::EndTurn);
    assert!(!view(&sim, ROME).player().alive);
    assert_eq!(view(&sim, ROME).player().visible.count_ones(), 0);
    assert_eq!(view(&sim, ROME).player().detection.count_ones(), 0);
    assert_eq!(view(&sim, QIN).diplomatic_visibility(ROME), None);
    assert!(!view(&sim, QIN).can_offer_friendship(ROME));
    assert_eq!(sim.state().suzerain(ZANZIBAR), Some(QIN));
    assert!(view(&sim, QIN).is_visible(zanzibar));
    assert!(view(&sim, QIN).is_discovered(archive_site));
}
