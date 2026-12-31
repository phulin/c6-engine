//! Seed one's Roman road. Qin holds a damaged Roman outpost, loses it
//! to loyalty, then competes with Rome for the independent city.
use super::*;
use crate::diplomacy::loyalty;
use crate::state::PlayerKind;
use c6_core::{BuildingKind, UnitKind};
use c6_rules::GovernorKind::Victor;

fn occupation() -> (Simulator, CityId, UnitId, PlotId) {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = PlotId::new(16 * 44 + 32);
    let settler = spawn_unit(&mut w, ROME, UnitKind::Settler, site, None);
    let city = lifecycle::apply_found_city(&mut w, ROME, settler, site, String::new());
    let home = capital(w.state(), ROME);
    w.set_city_population_and_food(home, 7, 4000);
    economy::reassign_citizens(&mut w, home);
    w.set_met(CHINA, ROME);
    w.set_war(CHINA, ROME, true);
    lifecycle::ownership::transfer(&mut w, city, CHINA, 50);
    w.set_occupation_claim(CHINA, ROME, true);
    w.set_city_occupation(
        city,
        Some(ROME),
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .occupation_grievances
            .clone(),
        true,
    );
    w.set_city_population_and_food(city, 2, 500);
    w.set_city_military_loyalty(city, 2);
    w.set_city_loyalty(city, 1);
    // Find another Chinese city site five tiles from the occupation.
    let b = w.state().board();
    let g = b.geometry();
    let remote = g
        .neighborhood(site, 5)
        .find(|&p| {
            g.distance(p, site) == 5
                && g.distance(p, w.state().cities().get(home).unwrap().plot) >= 5
                && b.is_passable_land(p)
                && b.owner(p).is_none()
                && b.natural_wonder(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
                && w.state()
                    .cities()
                    .iter()
                    .all(|(_, c)| g.distance(c.plot, p) >= 4)
        })
        .unwrap();
    let settler = spawn_unit(&mut w, CHINA, UnitKind::Settler, remote, None);
    let destination = lifecycle::apply_found_city(&mut w, CHINA, settler, remote, String::new());

    let b = w.state().board();
    let slots: Vec<_> = b
        .geometry()
        .neighborhood(site, 3)
        .filter(|&p| {
            b.is_passable_land(p)
                && b.district(p).is_none()
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .collect();
    let first = slots[0];
    let fort = slots
        .iter()
        .copied()
        .find(|&p| b.geometry().distance(site, p) == 2)
        .unwrap();
    spawn_unit(&mut w, CHINA, UnitKind::Missionary, first, None);
    w.claim_plot_for_city(city, fort);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Encampment,
            plot: fort,
        },
    );
    let district = w.state().board().district(fort).unwrap();
    let policy = r
        .policies
        .iter()
        .find(|p| p.key == "limitanei")
        .unwrap()
        .kind;
    w.add_active_policy(CHINA, policy);
    w.set_governor_titles(CHINA, 1);
    w.appoint_governor(CHINA, Victor);
    w.assign_governor(CHINA, Victor, city);
    let rate = |s: &GameState| {
        loyalty::loyalty_per_turn_q8(crate::World::from_parts(s, &SimRuntime::rebuild(s)), city)
    };
    let baseline = rate(w.state());
    spawn_unit(&mut w, CHINA, UnitKind::Warrior, fort, None);
    assert_eq!(rate(w.state()), baseline + 10 * 256);
    w.set_district_pillaged(district, true);
    assert_eq!(rate(w.state()), baseline);
    let trader = spawn_unit(&mut w, CHINA, UnitKind::Trader, site, None);
    w.set_trade_capacity(CHINA, 1);
    visibility::survey_world(&mut w, CHINA);
    w.set_active_player(CHINA);
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination,
        }),
    );
    (sim, city, trader, first)
}

#[test]
fn occupied_outpost_breaks_away_then_rejects_or_rejoins_the_founder() {
    let (mut sim, city, trader, first) = occupation();
    end(&mut sim);
    while sim.state().active_player() != ROME {
        end(&mut sim);
    }
    end(&mut sim);
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    let free = c.owner;
    assert_eq!(s.players().get(free).unwrap().kind, PlayerKind::FreeCities);
    assert_eq!((c.occupied, c.loyalty, c.military_loyalty), (false, 100, 0));
    assert!(!s.diplomacy().get(CHINA, ROME).occupies_original_city);
    assert!(s.players().get(CHINA).unwrap().governor_at(city).is_none());
    assert_eq!(s.trade_routes().iter().count(), 0);
    let to = s.units().get(trader).unwrap().plot;
    assert_eq!(s.board().owner(to), Some(CHINA));
    assert_eq!(c.districts.len(), 2);
    assert!(s.districts().get(c.districts[1]).unwrap().pillaged);
    let defenders = c.identity.independent.as_ref().unwrap().roster.clone();
    assert_eq!(defenders.len(), 2);
    assert_eq!(s.units().get(defenders[0]).unwrap().plot, first);
    assert_eq!(s.units().get(defenders[0]).unwrap().kind, UnitKind::Warrior);

    while sim.state().active_player() != free {
        end(&mut sim);
    }
    let c = sim.state().cities().get(city).unwrap();
    // The Chinese site is the first eligible plot on the same fifth
    // ring as Rome. Its claimant is registered before the larger one.
    assert_eq!(c.identity.accumulated, [(CHINA, 128), (ROME, 1792)]);
    let mut s = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    // Resume just before the next two activations. Earlier Chinese
    // pressure offsets two turns of Rome's current advantage.
    {
        let mut w = s.world_mut(&mut context);
        // Only a human gets to accept or reject a loyalty transfer.
        w.set_human_difficulty(ROME, Some(c6_rules::Difficulty::Prince));
        w.set_city_loyalty(city, 1);
        let mut accumulated = w
            .state()
            .cities()
            .get(city)
            .unwrap()
            .identity
            .accumulated
            .clone();
        accumulated[0].1 += 2 * (1792 - 128);
        w.set_city_identity_accumulated(city, accumulated);
    }
    let mut sim = ready(s);
    end(&mut sim);
    while sim.state().active_player() != free {
        end(&mut sim);
    }
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.loyalty_q8(), 0);
    assert_eq!(c.identity.accumulated, [(CHINA, 3584), (ROME, 3584)]);
    end(&mut sim);
    assert_eq!(
        sim.state()
            .players()
            .get(sim.state().active_player())
            .unwrap()
            .kind,
        PlayerKind::Barbarian
    );
    end(&mut sim);
    recapture(sim.snapshot(), city, free, &defenders);
    while sim.state().pending_capture().is_none() {
        assert!(sim.state().turn() < 6);
        end(&mut sim);
    }
    let s = sim.state();
    assert_eq!(s.active_player(), ROME);
    assert_eq!(s.pending_capture().unwrap().city, city);
    assert!(defenders.iter().all(|&id| s.units().get(id).is_none()));
    for choice in [CaptureDisposition::Raze, CaptureDisposition::Liberate] {
        assert!(sim.validate(ROME, &decide(city, choice)).is_err());
    }
    let mut refusal = ready(sim.snapshot());
    replay(&mut refusal, decide(city, CaptureDisposition::Reject));
    let c = refusal.state().cities().get(city).unwrap();
    assert_eq!((c.owner, c.loyalty), (free, 100));
    assert!(c.identity.rejected.contains(ROME.index()));
    assert_eq!(c.identity.accumulated, [(CHINA, 3712)]);
    assert_eq!(c.identity.independent.as_ref().unwrap().roster.len(), 2);
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.owner, ROME);
    assert!(c.identity.accumulated.is_empty() && !c.occupied);
}

// Branch on the same turn that would otherwise resolve the tie. A
// military return from independence prompts even the founder to decide.
fn recapture(mut s: GameState, city: CityId, free: PlayerId, defenders: &[UnitId]) {
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assert_eq!(w.state().active_player(), ROME);
    let plot = w.state().cities().get(city).unwrap().plot;
    let b = w.state().board();
    let from = b
        .geometry()
        .neighborhood(plot, 1)
        .skip(1)
        .find(|&p| b.is_passable_land(p) && !w.state().units().iter().any(|(_, u)| u.plot == p))
        .unwrap();
    w.set_city_hp(city, 1);
    let warrior = spawn_unit(&mut w, ROME, UnitKind::Warrior, from, None);
    let mut sim = ready(s);
    replay(&mut sim, attack(warrior, plot));
    let s = sim.state();
    assert_eq!(s.pending_capture().unwrap().previous_owner, free);
    assert!(defenders.iter().all(|&id| s.units().get(id).is_none()));
    assert!(
        sim.validate(ROME, &decide(city, CaptureDisposition::Reject))
            .is_err()
    );
    for choice in [
        CaptureDisposition::Raze,
        CaptureDisposition::LiberatePrevious,
    ] {
        assert!(sim.validate(ROME, &decide(city, choice)).is_ok());
    }
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!((c.owner, c.loyalty, c.occupied), (ROME, 50, false));
    assert!(c.identity.accumulated.is_empty() && c.identity.independent.is_none());
    assert!(!s.diplomacy().get(ROME, free).occupies_original_city);
}

#[test]
fn independence_drops_the_conquest_charge_and_invalidates_the_disputed_plot() {
    use crate::state::congress::{Emergency, EmergencyKey, EmergencyKind, Entrant, Stage};
    let (sim, city, _, _) = occupation();
    let mut s = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_city_occupation_grievances(city, vec![(ROME, 75)]);
    let mut sim = ready(s);
    end(&mut sim);
    while sim.state().active_player() != ROME {
        end(&mut sim);
    }
    end(&mut sim);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(
        w.state().players().get(c.owner).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert!(c.occupation_grievances.is_empty());
    let plot = c.plot;
    let key = EmergencyKey {
        kind: EmergencyKind::Military,
        target: CHINA,
    };
    // Duel never qualifies on its own. Inject an outstanding discussion
    // to exercise the same activation review after a loyalty transfer.
    w.propose_emergency(Emergency {
        key,
        stage: Stage::Proposed,
        objective: Some(plot),
        victim: Some(ROME),
        progress: 0,
        forced_failure: false,
        success: false,
        start: 1,
        end: 0,
        entrants: vec![Entrant {
            player: ROME,
            score: 0,
        }],
    });
    w.submit_emergency_discussion(ROME, key);
    crate::diplomacy::congress::emergency::review(&mut w, ROME);
    let g = w.state().congress();
    assert_eq!(g.emergency(key).unwrap().stage, Stage::Rejected);
    assert!(g.proposals.is_empty());
    assert_eq!(g.decided_proposals, [(ROME, key)]);
}

#[test]
fn rebellion_copies_walls_after_rebuilding_the_pillaged_encampment() {
    let (sim, city, _, _) = occupation();
    let mut s = sim.snapshot();
    let fort = s.cities().get(city).unwrap().districts[1];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    economy::create_building(&mut w, city, BuildingKind::AncientWalls);
    w.set_city_outer_hp(city, 0);
    w.set_district_hp(fort, 0);
    w.set_district_outer_walls(
        fort,
        35,
        w.state().districts().get(fort).unwrap().outer_max_hp,
    );
    let mut sim = ready(s);
    end(&mut sim);
    while sim.state().active_player() != ROME {
        end(&mut sim);
    }
    end(&mut sim);
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    let d = s.districts().get(fort).unwrap();
    assert_eq!(
        s.players().get(c.owner).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert!(d.pillaged && c.has_building(BuildingKind::AncientWalls));
    assert_eq!((c.outer_hp, d.outer_hp, d.hp), (100, 100, 0));
}
