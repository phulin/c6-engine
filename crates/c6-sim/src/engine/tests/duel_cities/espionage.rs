//! Controlled draws on the default Pangaea. Change only the mission clock
//! and gameplay stream between orders, then repeat from a JSON checkpoint.
use super::*;
use crate::state::espionage::{Mission, Spy};
use crate::{
    CityOrder, Command, GameEvent, ProgressionOrder,
    espionage::{self as spies, Order, Outcome},
};
use c6_core::StockRng;
use c6_core::{DistrictKind, TechKind, UnitKind};

fn loaded(s: &GameState) -> Simulator {
    let saved = serde_json::to_vec(s).unwrap();
    let state = serde_json::from_slice(&saved).unwrap();
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

fn recruit(w: &mut WorldMut<'_>, who: PlayerId) {
    let r = stock_rules();
    let city = capital(w.state(), who);
    let civic = r
        .civics
        .iter()
        .find(|c| c.grants_spy && !w.state().players().get(who).unwrap().has_civic(c.kind))
        .unwrap()
        .kind;
    w.player_mut(who).unwrap().civics.insert(civic.index());
    economy::complete_item(w, city, ProductionItem::Unit(UnitKind::Spy));
}

fn contact(w: &mut WorldMut<'_>, who: PlayerId) -> CityId {
    let city = capital(w.state(), who);
    let plot = w.state().cities().get(city).unwrap().plot;
    w.set_met(ROME, who);
    w.update_player_sight(ROME, |p, _, _| {
        p.discovered.insert(plot.index());
    });
    city
}

fn agent(s: &GameState, who: PlayerId, i: usize) -> Spy {
    s.players().get(who).unwrap().espionage.spies[i].unwrap()
}

fn operate(spy: u16, mission: Mission) -> Command {
    Command::Espionage(Order::Operate { spy, mission })
}

fn dispatch(spy: u16, city: CityId) -> Command {
    Command::Espionage(Order::Dispatch { spy, city })
}

fn end(s: &GameState, i: usize) -> u32 {
    agent(s, ROME, i)
        .station
        .unwrap()
        .assignment
        .unwrap()
        .completes
}

fn seed(draw: u32, prior_draws: usize) -> StockRng {
    (0..100_000)
        .map(StockRng::from_seed)
        .find(|&rng| {
            let mut copy = rng;
            for _ in 0..prior_draws {
                copy.below(1);
            }
            copy.below(216) == draw
        })
        .unwrap()
}

fn resolve(s: &GameState, turn: u32, draw: u32) -> (Simulator, Vec<GameEvent>) {
    let settle = |mut state: GameState| {
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_active_player(ROME);
        w.set_turn(turn);
        *w.gameplay_rng() = seed(draw, 0);
        let mut events = vec![];
        spies::settle(&mut w, ROME);
        events.extend(w.runtime_mut().take_events());
        visibility::refresh_all(&mut w);
        (state, events)
    };
    let outcome = settle(s.clone());
    assert_eq!(outcome, settle(loaded(s).snapshot()));
    (loaded(&outcome.0), outcome.1)
}

fn upkeep(s: &GameState) -> i64 {
    let r = stock_rules();
    economy::treasury::gold_budget(r, s, ROME).maintenance
}

#[test]
fn front_order_reserves_capacity_and_new_spy_can_guard_its_recruiting_city() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = capital(w.state(), ROME);
    let target = contact(&mut w, CHINA);
    let at = w.state().cities().get(home).unwrap().plot;
    let site = w
        .state()
        .board()
        .geometry()
        .neighborhood(at, 7)
        .find(|&p| {
            let b = w.state().board();
            b.geometry().distance(at, p) >= 4
                && b.is_passable_land(p)
                && b.natural_wonder(p).is_none()
                && b.owner(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
        })
        .unwrap();
    let settler = spawn_unit(&mut w, ROME, UnitKind::Settler, site, None);
    lifecycle::can_found_city(r, w.state(), ROME, settler).unwrap();
    let other = lifecycle::apply_found_city(&mut w, ROME, settler, site, String::new());
    w.player_mut(ROME)
        .unwrap()
        .civics
        .insert(c6_core::CivicKind::DiplomaticService.index());
    let train = |city| {
        Command::City(CityOrder::SetProduction {
            city,
            item: ProductionItem::Unit(UnitKind::Spy),
        })
    };
    let mut sim = loaded(w.state());
    sim.execute(ROME, train(other)).unwrap();
    assert!(sim.validate(ROME, &train(other)).is_ok());
    assert!(sim.validate(ROME, &train(home)).is_err());
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.edit_city(other, |c| c.queue[0].progress = c.queue[0].cost - 1);
    let base = upkeep(w.state());
    assert_eq!(
        economy::settle_city_activation(&mut w, other),
        Some(ProductionItem::Unit(UnitKind::Spy))
    );
    let mut sim = loaded(w.state());
    assert_eq!(agent(sim.state(), ROME, 0).station.unwrap().city, other);
    assert_eq!(upkeep(sim.state()), base + 400);
    sim.execute(ROME, operate(0, Mission::Counterspy)).unwrap();
    assert_eq!(end(sim.state(), 0), sim.state().turn() + 16);
    sim.execute(ROME, Command::Espionage(Order::Recall { spy: 0 }))
        .unwrap();
    assert!(sim.validate(ROME, &dispatch(0, target)).is_err());
    let (mut sim, _) = resolve(sim.state(), sim.state().turn() + 1, 0);
    sim.execute(ROME, dispatch(0, target)).unwrap();
    assert_eq!(upkeep(sim.state()), base);
    assert!(sim.validate(ROME, &train(home)).is_err());
    let (arrived, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    assert_eq!(upkeep(arrived.state()), base + 400);
}

#[test]
fn exposed_unrest_changes_fractional_loyalty_before_escape_and_capture() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, CHINA);
    recruit(&mut w, ROME);
    let promotion = r
        .promotions
        .iter()
        .find(|p| p.spy == Some(c6_rules::SpyEffect::Offensive(Mission::FomentUnrest, 2)))
        .unwrap()
        .kind;
    w.edit_spies(ROME, |spies| {
        spies[0].as_mut().unwrap().choices.insert(promotion.index());
    });
    let mut sim = loaded(w.state());
    sim.execute(
        ROME,
        Command::Espionage(Order::Promote { spy: 0, promotion }),
    )
    .unwrap();
    assert!(sim.validate(ROME, &dispatch(0, city)).is_err());
    let (mut sim, _) = resolve(sim.state(), sim.state().turn() + 1, 0);
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (arrived, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    let mut state = arrived.snapshot();
    let mut w = state.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().plot;
    w.set_fallout(center, 4);
    w.edit_city(city, |c| c.set_loyalty_q8(25 * 256 + 71));
    let mut sim = loaded(w.state());
    assert!(
        sim.validate(ROME, &operate(0, Mission::GainSources))
            .is_err()
    );
    sim.execute(ROME, operate(0, Mission::FomentUnrest))
        .unwrap();
    // Covert Action + rank one takes 13 to 10. An eight succeeds exposed.
    let (exposed, events) = resolve(sim.state(), end(sim.state(), 0), 35);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyEscapeRequired { success: true, .. }]
    ));
    assert_eq!(exposed.state().cities().get(city).unwrap().loyalty_q8(), 71);
    let mut state = exposed.snapshot();
    *state.world_mut(&mut context).gameplay_rng() = seed(108, 1);
    let escape = Command::Espionage(Order::Escape {
        spy: 0,
        route: DistrictKind::CityCenter,
    });
    let mut live = Simulator::from_snapshot(state.clone()).with_runtime_verification(true);
    let mut replay = loaded(&state);
    let report = live.execute(ROME, escape.clone()).unwrap();
    assert_eq!(report.events, replay.execute(ROME, escape).unwrap().events);
    assert_eq!(live.state(), replay.state());
    assert!(report.events.iter().any(|e| matches!(
        e,
        GameEvent::SpyMissionResolved {
            outcome: Outcome::SuccessCaptured,
            ..
        }
    )));
    assert_eq!(upkeep(live.state()) + 400, upkeep(&state));
    assert_eq!(live.state().cities().get(city).unwrap().loyalty_q8(), 71);
    assert_eq!(agent(live.state(), ROME, 0).choices.count(), 3);
}

#[test]
fn release_restores_earned_promotions_but_does_not_restore_unspent_experience() {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = capital(w.state(), ROME);
    let promotion = stock_rules()
        .promotions
        .iter()
        .find(|p| p.spy.is_some())
        .unwrap()
        .kind;
    recruit(&mut w, ROME);
    w.edit_spies(ROME, |roster| {
        let spy = roster[0].as_mut().unwrap();
        spy.rank = 1;
        spy.station = None;
        spy.captured_by = Some(CHINA);
        spy.promotions.insert(promotion.index());
        spy.choices.insert(promotion.index() + 1);
    });
    w.set_active_player(CHINA);
    let mut sim = loaded(&state);
    sim.execute(
        CHINA,
        Command::Espionage(Order::Release {
            owner: ROME,
            spy: 0,
        }),
    )
    .unwrap();
    let returned = agent(sim.state(), ROME, 0);
    assert_eq!(returned.station.unwrap().city, home);
    assert!(returned.promotions.contains(promotion.index()));
    assert_eq!(returned.choices.count(), 0);
}

#[test]
fn one_city_accepts_distinct_operations_and_listening_uses_the_first_timer_reduction() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, CHINA);
    recruit(&mut w, ROME);
    recruit(&mut w, ROME);
    let card = r
        .policies
        .iter()
        .find(|p| p.key == "machiavellianism")
        .unwrap()
        .kind;
    w.player_mut(ROME).unwrap().active_policies_mut().push(card);
    let mut sim = loaded(w.state());
    for i in 0..2 {
        sim.execute(ROME, dispatch(i, city)).unwrap();
    }
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    sim.execute(ROME, operate(0, Mission::GainSources)).unwrap();
    assert!(
        sim.validate(ROME, &operate(1, Mission::GainSources))
            .is_err()
    );
    sim.execute(ROME, operate(1, Mission::ListeningPost))
        .unwrap();
    let start = sim.state().turn();
    assert_eq!(
        (end(sim.state(), 0), end(sim.state(), 1)),
        (start + 6, start + 6)
    );
    let mut state = sim.snapshot();
    let plot = state.cities().get(city).unwrap().plot;
    state.world_mut(&mut context).set_fallout(plot, 10);
    let (sim, events) = resolve(&state, start + 6, 0);
    assert_eq!(
        sim.state()
            .players()
            .get(ROME)
            .unwrap()
            .espionage
            .sources_until(CHINA, city),
        start + 30
    );
    assert_eq!(events.len(), 2);
    assert!(matches!(
        events.last(),
        Some(GameEvent::SpyMissionResolved {
            mission: Mission::ListeningPost,
            outcome: Outcome::Success,
            ..
        })
    ));
}

#[test]
fn zero_loyalty_waits_for_the_hosts_city_phase_and_a_flat_turn_preserves_the_flip() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, CHINA);
    recruit(&mut w, ROME);
    w.edit_city(city, |c| c.set_loyalty_q8(19 * 256));
    let mut sim = loaded(w.state());
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    sim.execute(ROME, operate(0, Mission::FomentUnrest))
        .unwrap();
    let (after, _) = resolve(sim.state(), end(sim.state(), 0), 215);
    let c = after.state().cities().get(city).unwrap();
    assert_eq!((c.owner, c.loyalty_q8()), (CHINA, 0));
    assert_eq!(c.identity.last_change_q8, -20 * 256);
    let rate = diplomacy::loyalty::loyalty_per_turn_q8(
        crate::World::from_parts(r, after.state(), after.runtime()),
        city,
    );
    assert_eq!(rate % 256, 0);
    for gain in [0, 1] {
        let mut state = after.snapshot();
        let mut w = state.world_mut(&mut context);
        w.edit_city(city, |c| c.military_loyalty += gain - (rate / 256) as i16);
        assert_eq!(
            diplomacy::loyalty::settle_city_loyalty(&mut w, city),
            gain == 0
        );
        assert_eq!(w.state().cities().get(city).unwrap().loyalty, gain);
    }
}

#[test]
fn separate_guard_posts_protect_the_spaceport_and_interception_rewards_only_its_guard() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, CHINA);
    recruit(&mut w, ROME);
    recruit(&mut w, CHINA);
    recruit(&mut w, CHINA);
    let center = w.state().cities().get(city).unwrap().plot;
    let center_id = w.state().board().district(center).unwrap();
    let b = w.state().board();
    let plot = b
        .geometry()
        .neighborhood(center, 2)
        .find(|&p| {
            b.geometry().distance(center, p) == 2
                && b.is_passable_land(p)
                && b.natural_wonder(p).is_none()
                && b.owner(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
        })
        .unwrap();
    w.claim_plot_for_city(city, plot);
    w.player_mut(CHINA)
        .unwrap()
        .techs
        .insert(TechKind::Rocketry.index());
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::Spaceport,
            plot,
        },
    );
    let port = w.state().board().district(plot).unwrap();
    w.set_active_player(CHINA);
    let mut sim = loaded(w.state());
    sim.execute(CHINA, operate(0, Mission::Counterspy)).unwrap();
    assert!(
        sim.validate(CHINA, &operate(1, Mission::GuardDistrict(center_id)))
            .is_err()
    );
    sim.execute(CHINA, operate(1, Mission::GuardDistrict(port)))
        .unwrap();
    let project = ProductionItem::Project(c6_core::ProjectKind::EarthSatellite);
    sim.execute(
        CHINA,
        Command::City(CityOrder::SetProduction {
            city,
            item: project,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    state.world_mut(&mut context).set_active_player(ROME);
    let mut sim = loaded(&state);
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    let initial = sim.state().players().get(ROME).unwrap().visible.clone();
    sim.execute(ROME, operate(0, Mission::DisruptRocketry))
        .unwrap();
    let observer = sim.state().players().get(ROME).unwrap();
    assert!(
        beyond_center(sim.state(), center, plot)
            .any(|p| observer.visible.contains(p.index()) && !initial.contains(p.index()))
    );
    // 15 + 3 means eleven is a direct capture. The more distant center
    // guard remains posted. An eighteen still succeeds undetected.
    let turn = end(sim.state(), 0);
    let (caught, events) = resolve(sim.state(), turn, 108);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Captured,
            ..
        }]
    ));
    let defender = caught
        .state()
        .players()
        .get(CHINA)
        .unwrap()
        .espionage
        .missions();
    assert_eq!(defender.len(), 1);
    assert_eq!(
        (
            defender[0].plot,
            defender[0].mission,
            defender[0].level,
            defender[0].initial
        ),
        (plot, Mission::Counterspy, 1, Outcome::Success)
    );
    let attacker = caught
        .state()
        .players()
        .get(ROME)
        .unwrap()
        .espionage
        .missions()[0];
    assert_eq!(
        (
            attacker.target,
            attacker.mission,
            attacker.plot,
            attacker.initial
        ),
        (CHINA, Mission::DisruptRocketry, plot, Outcome::Captured)
    );
    assert_eq!(agent(caught.state(), CHINA, 0).choices.count(), 0);
    assert_eq!(agent(caught.state(), CHINA, 1).choices.count(), 3);
    assert!(!caught.state().districts().get(port).unwrap().pillaged);
    let (after, events) = resolve(sim.state(), turn, 215);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Success,
            ..
        }]
    ));
    assert!(after.state().districts().get(port).unwrap().pillaged);
    assert!(economy::can_produce(r, after.state(), city, project).is_err());
    let mut state = after.snapshot();
    let mut w = state.world_mut(&mut context);
    w.edit_city(city, |c| c.queue[0].progress = c.queue[0].cost - 1);
    economy::settle_city_activation(&mut w, city);
    assert!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .active_order()
            .is_none()
    );
    assert_eq!(w.state().players().get(CHINA).unwrap().space.space_stage, 0);
}

fn beyond_center(
    s: &GameState,
    center: c6_core::PlotId,
    site: c6_core::PlotId,
) -> impl Iterator<Item = c6_core::PlotId> + '_ {
    let g = s.board().geometry();
    g.neighborhood(site, 3)
        .filter(move |&p| g.distance(center, p) > 3)
}

#[test]
fn bologna_scandal_requires_actual_envoys_and_unseats_a_visiting_ambassador() {
    use c6_rules::GovernorKind::Amani;
    let minor = PlayerId::new(3);
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, minor);
    recruit(&mut w, ROME);
    w.set_met(CHINA, minor);
    w.player_mut(CHINA).unwrap().set_governor_titles(1);
    w.assign_governor(CHINA, Amani, city);
    for _ in 0..Amani.turns_to_establish() {
        w.advance_governors(CHINA);
    }
    w.add_envoys(ROME, minor, 3);
    let mut sim = loaded(w.state());
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    for mission in [
        Mission::GainSources,
        Mission::FomentUnrest,
        Mission::NeutralizeGovernor,
        Mission::FabricateScandal,
    ] {
        assert!(sim.validate(ROME, &operate(0, mission)).is_err());
    }
    let mut state = sim.snapshot();
    state.world_mut(&mut context).add_envoys(CHINA, minor, 4);
    assert_eq!(state.suzerain(minor), Some(CHINA));
    // The Pact changes the difficulty independently of Linguist and
    // Machiavellianism. Both timers reach the expansion operation.
    {
        let mut branch = state.clone();
        let rules = stock_rules();
        let mut w = branch.world_mut(&mut context);
        let preview = |s: &GameState| {
            spies::mission_briefing(rules, s, ROME, 0, Mission::FabricateScandal).unwrap()
        };
        let base = preview(w.state());
        w.congress_mut()
            .resolutions
            .push(crate::state::congress::Resolution {
                target: crate::state::congress::Target::Operation(Mission::FabricateScandal),
                support: true,
            });
        let pact = preview(w.state());
        assert_eq!(pact.turns, 16);
        assert!(pact.chances.unwrap().success > base.chances.unwrap().success);
        let linguist = rules
            .promotions
            .iter()
            .find(|p| p.key == "spy_linguist")
            .unwrap()
            .kind;
        w.edit_spies(ROME, |a| {
            a[0].as_mut().unwrap().promotions.insert(linguist.index());
        });
        assert_eq!(preview(w.state()).turns, 12);
        let card = rules
            .policies
            .iter()
            .find(|p| p.key == "machiavellianism")
            .unwrap()
            .kind;
        w.player_mut(ROME).unwrap().active_policies_mut().push(card);
        assert_eq!(preview(w.state()).turns, 8);
    }
    let mut sim = loaded(&state);
    sim.execute(ROME, operate(0, Mission::FabricateScandal))
        .unwrap();
    assert_eq!(end(sim.state(), 0), sim.state().turn() + 16);
    let (sim, _) = resolve(sim.state(), end(sim.state(), 0), 215);
    let records = sim
        .state()
        .players()
        .get(ROME)
        .unwrap()
        .espionage
        .missions();
    assert_eq!(records.len(), 1);
    assert_eq!(
        (
            records[0].target,
            records[0].city,
            records[0].mission,
            records[0].level
        ),
        (minor, city, Mission::FabricateScandal, 2)
    );
    assert!(
        sim.state()
            .players()
            .get(CHINA)
            .unwrap()
            .espionage
            .missions()
            .is_empty()
    );
    assert_eq!(sim.state().suzerain(minor), Some(ROME));
    assert_eq!(sim.state().diplomacy().get(CHINA, minor).envoys_sent, 1);
    let china = sim.state().players().get(CHINA).unwrap();
    assert_eq!(china.governor_at(city), None);
    assert_eq!(china.governors.neutralized[Amani as usize], 0);
}

#[test]
fn governor_departure_aborts_but_new_fallout_does_not_cancel_neutralization() {
    use c6_rules::GovernorKind::Victor;
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = contact(&mut w, CHINA);
    recruit(&mut w, ROME);
    w.player_mut(CHINA).unwrap().set_governor_titles(1);
    w.set_active_player(CHINA);
    let mut sim = loaded(w.state());
    sim.execute(
        CHINA,
        Command::Progression(ProgressionOrder::AssignGovernor {
            governor: Victor,
            city,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    state.world_mut(&mut context).set_active_player(ROME);
    let mut sim = loaded(&state);
    sim.execute(ROME, dispatch(0, city)).unwrap();
    let (mut sim, _) = resolve(sim.state(), end(sim.state(), 0), 0);
    sim.execute(ROME, operate(0, Mission::NeutralizeGovernor))
        .unwrap();
    let mut state = sim.snapshot();
    state.world_mut(&mut context).unassign_governor(CHINA, city);
    let (_, events) = resolve(&state, state.turn() + 1, 215);
    assert!(matches!(
        events.as_slice(),
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Aborted,
            ..
        }]
    ));
    let mut state = sim.snapshot();
    let plot = state.cities().get(city).unwrap().plot;
    state.world_mut(&mut context).set_fallout(plot, 10);
    let (after, _) = resolve(&state, end(&state, 0), 215);
    let china = after.state().players().get(CHINA).unwrap();
    assert_eq!(china.governor_at(city), None);
    assert_eq!(china.governors.neutralized[Victor as usize], 7);
}

#[test]
fn roman_end_turn_resolves_qins_spy_on_activation_before_rome_can_recover_loyalty() {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = capital(w.state(), ROME);
    let center = w.state().cities().get(city).unwrap().plot;
    recruit(&mut w, CHINA);
    w.set_met(CHINA, ROME);
    w.update_player_sight(CHINA, |p, _, _| {
        p.discovered.insert(center.index());
    });
    w.set_active_player(CHINA);
    let mut sim = loaded(w.state());
    sim.execute(CHINA, dispatch(0, city)).unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    let arrival = agent(w.state(), CHINA, 0)
        .station
        .unwrap()
        .assignment
        .unwrap()
        .completes;
    w.set_turn(arrival);
    spies::settle(&mut w, CHINA);
    let mut sim = loaded(w.state());
    sim.execute(CHINA, operate(0, Mission::FomentUnrest))
        .unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.set_turn(arrival + 8);
    w.set_active_player(ROME);
    // Roman intelligence records first contact at deactivation, drawing
    // one citizen name. Qin previews a border plot before the mission roll.
    *w.gameplay_rng() = seed(215, 2);
    let mut sim = loaded(w.state());
    sim.execute(
        ROME,
        Command::Progression(ProgressionOrder::ChooseTech {
            tech: TechKind::Mining,
        }),
    )
    .unwrap();
    sim.execute(
        ROME,
        Command::City(CityOrder::SetProduction {
            city,
            item: ProductionItem::Unit(UnitKind::Warrior),
        }),
    )
    .unwrap();
    let mut resumed = loaded(sim.state());
    let events = sim.execute(ROME, Command::EndTurn).unwrap().events;
    assert_eq!(
        resumed.execute(ROME, Command::EndTurn).unwrap().events,
        events
    );
    assert_eq!(sim.state(), resumed.state());
    assert_eq!(sim.state().active_player(), CHINA);
    assert!(events.iter().any(|e| matches!(
        e,
        GameEvent::SpyMissionResolved {
            player: CHINA,
            mission: Mission::FomentUnrest,
            outcome: Outcome::Success,
            ..
        }
    )));
    assert_eq!(sim.state().cities().get(city).unwrap().loyalty, 80);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}
mod activation;
mod capacity;
mod sovereignty;
