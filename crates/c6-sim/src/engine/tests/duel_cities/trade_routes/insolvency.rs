//! Default Duel, staged unlocks and balances. Replay commands from JSON
//! across the order, tax, fuel and end-of-round boundaries.
use super::*;
use crate::state::income::{CENT, TICK};
use crate::{CityOrder, ProgressionOrder};
use c6_core::{BuildingKind, ResourceKind, TechKind, UnitKind};

fn issue(sim: &mut Simulator, cmd: Command) -> Vec<GameEvent> {
    let actor = sim.state().active_player();
    let mut replay = checkpoint(sim.state());
    let report = sim.execute(actor, cmd.clone()).unwrap();
    assert_eq!(report, replay.execute(actor, cmd).unwrap());
    assert_eq!(sim.state(), replay.state());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    report.events
}

fn bill(state: &GameState) -> i64 {
    let r = stock_rules();
    economy::treasury::gold_budget(r, state, ROME).maintenance
}

fn land(s: &GameState, owner: PlayerId) -> Vec<PlotId> {
    let c = s.cities().get(capital(s, owner)).unwrap();
    s.board()
        .geometry()
        .neighborhood(c.plot, 3)
        .filter(|&p| {
            p != c.plot
                && s.board().is_passable_land(p)
                && !s.units().iter().any(|(_, u)| u.plot == p)
        })
        .collect()
}

fn opening_orders(sim: &mut Simulator) {
    for city in sim
        .state()
        .players()
        .get(sim.state().active_player())
        .unwrap()
        .cities
        .clone()
    {
        issue(
            sim,
            Command::City(CityOrder::SetProduction {
                city,
                item: ProductionItem::Unit(UnitKind::Scout),
            }),
        );
    }
    issue(
        sim,
        Command::Progression(ProgressionOrder::ChooseTech {
            tech: TechKind::Pottery,
        }),
    );
}

#[test]
fn elite_forces_keeps_the_route_and_charges_the_disbanded_escort_for_oil_once() {
    let r = stock_rules();
    let (mut state, origin, port, _, trader) = crossing();
    let plots = land(&state, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    unlock(&mut w);
    w.set_world_era(Era::Industrial);
    w.player_mut(ROME).unwrap().ages_mut().age = c6_rules::Age::Dark;
    policy(&mut w, ROME, "elite_forces");
    assert_eq!(bill(w.state()), 0);
    let troops: Vec<_> = plots
        .iter()
        .take(4)
        .map(|&plot| spawn_unit(&mut w, ROME, UnitKind::Infantry, plot, None))
        .collect();
    let ram = spawn_unit(&mut w, ROME, UnitKind::BatteringRam, plots[0], None);
    w.link_escort(troops[0], ram);
    w.player_mut(ROME).unwrap().strategic_stock_mut()[ResourceKind::Oil.index()] = 3;
    w.player_mut(ROME).unwrap().set_gold(0);
    let mut sim = checkpoint(w.state());
    issue(
        &mut sim,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination: port,
        }),
    );
    assert_eq!(bill(sim.state()), 3500);
    opening_orders(&mut sim);
    issue(&mut sim, Command::EndTurn);
    opening_orders(&mut sim);
    let budget = economy::treasury::gold_budget(r, sim.state(), ROME);
    let mut events = issue(&mut sim, Command::EndTurn);
    while sim.state().active_player() != ROME {
        events.extend(issue(&mut sim, Command::EndTurn));
    }
    let s = sim.state();
    let p = s.players().get(ROME).unwrap();
    assert!(
        events.contains(&GameEvent::Bankruptcy {
            player: ROME,
            deficit: -budget.net(),
            amenity_loss: 2
        }),
        "{budget:?} {events:?}"
    );
    assert!(events.contains(&GameEvent::UnitDisbanded {
        player: ROME,
        unit: troops[0]
    }));
    assert_eq!(p.gold_precise(), 0);
    assert!(s.units().get(ram).unwrap().escort.is_none());
    assert!(s.units().get(trader).is_some());
    assert!(s.trade_itinerary(origin, port).is_some());
    assert_eq!(bill(s), 2700);
    assert!(p.shortages.contains(ResourceKind::Oil.index()));
    for &id in &troops[1..] {
        assert_eq!(s.units().get(id).unwrap().fuel_penalty, 5);
    }
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.player_mut(ROME).unwrap().set_gold(10000);
    w.player_mut(ROME).unwrap().strategic_stock_mut()[ResourceKind::Oil.index()] = 3;
    let mut sim = checkpoint(w.state());
    for _ in 0..sim.state().players().len() {
        issue(&mut sim, Command::EndTurn);
    }
    let s = sim.state();
    let p = s.players().get(ROME).unwrap();
    assert_eq!(p.bankruptcy_amenities, 0);
    assert!(!p.shortages.contains(ResourceKind::Oil.index()));
    assert_eq!(s.units().get(troops[1]).unwrap().fuel_penalty, 0);
}

#[test]
fn delayed_exemption_survives_a_save_and_does_not_inflate_demand() {
    let mut state = duel();
    let plots = land(&state, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for (j, &plot) in plots.iter().take(2).enumerate() {
        let id = spawn_unit(&mut w, ROME, UnitKind::Infantry, plot, None);
        w.edit_unit_grants(id, |g| g.ignore_resource_maintenance = j == 0);
        w.delay_unit_death(id);
    }
    let id = spawn_unit(&mut w, ROME, UnitKind::Infantry, plots[2], None);
    w.player_mut(ROME).unwrap().strategic_stock_mut()[ResourceKind::Oil.index()] = 1;
    let mut state = checkpoint(w.state()).snapshot();
    let mut w = state.world_mut(&mut context);
    assert_eq!(bill(w.state()), 600);
    economy::power::military_upkeep(&mut w, ROME);
    assert_eq!(w.state().units().get(id).unwrap().fuel_penalty, 10);
}

#[test]
fn levied_archer_replacement_is_free_but_remains_a_disband_candidate() {
    let mut state = duel();
    let minor = PlayerId::new(2);
    let plot = state.cities().get(capital(&state, minor)).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(ROME, minor);
    w.add_envoys(ROME, minor, 3);
    w.player_mut(ROME).unwrap().set_gold(100000);
    w.player_mut(ROME).unwrap().insert_tech(TechKind::Archery);
    spawn_unit(&mut w, minor, UnitKind::Slinger, plot, None);
    visibility::refresh_all(&mut w);
    let mut sim = checkpoint(w.state());
    issue(
        &mut sim,
        Command::Diplomacy(DiplomacyOrder::Levy { city_state: minor }),
    );
    let slinger = sim.state().diplomacy().levies()[0]
        .units
        .iter()
        .copied()
        .find(|&u| sim.state().units().get(u).unwrap().kind == UnitKind::Slinger)
        .unwrap();
    opening_orders(&mut sim);
    issue(&mut sim, Command::EndTurn);
    opening_orders(&mut sim);
    for _ in 1..sim.state().players().len() {
        issue(&mut sim, Command::EndTurn);
    }
    let events = issue(
        &mut sim,
        Command::Unit(UnitOrder::UpgradeUnit { unit: slinger }),
    );
    let replacement = events
        .iter()
        .find_map(|ev| match ev {
            GameEvent::UnitUpgraded { replacement, .. } => Some(*replacement),
            _ => None,
        })
        .unwrap();
    assert!(sim.state().diplomacy().is_levied(replacement));
    assert_eq!(bill(sim.state()), 0);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.player_mut(ROME).unwrap().set_gold(0);
    economy::treasury::settle(&mut w, ROME, -1000, 0, &mut vec![]);
    assert!(w.state().units().get(replacement).is_none());
    assert!(!w.state().diplomacy().is_levied(replacement));
    assert_eq!(w.state().diplomacy().levies().len(), 1);
}

#[test]
fn retainers_loss_reprices_culture_after_tax_at_the_same_deficit_tier() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let center = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    policy(&mut w, ROME, "retainers");
    let guard = spawn_unit(&mut w, ROME, UnitKind::Archer, center, None);
    w.set_treasury_precise(ROME, 0, 2);
    let before = economy::treasury::budget(r, w.state(), ROME, |_, _| {});
    w.set_treasury_precise(ROME, -1000 * CENT - before.net_precise(), 2);
    let culture = w
        .state()
        .players()
        .get(ROME)
        .unwrap()
        .lifetime_culture_precise();
    let mut sim = checkpoint(w.state());
    let previous = s
        .players()
        .iter()
        .find(|(_, p)| p.kind == crate::state::PlayerKind::Barbarian)
        .unwrap()
        .0;
    sim.finish_activation(previous, &mut vec![]);
    let s = sim.state();
    let after = economy::treasury::budget(r, s, ROME, |_, _| {});
    assert!(s.units().get(guard).is_none());
    assert!(before.total.culture > after.total.culture);
    let p = s.players().get(ROME).unwrap();
    assert_eq!(p.bankruptcy_amenities, 2);
    assert_eq!(
        p.lifetime_culture_precise() - culture,
        after.total.culture * TICK
    );
}

#[test]
fn completed_and_intact_structures_charge_separately_from_the_production_queue() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let plot = land(&s, ROME)[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().districts[0];
    let mut district = *w.state().districts().get(center).unwrap();
    district.kind = c6_core::DistrictKind::Campus;
    district.plot = plot;
    district.completed = false;
    w.claim_plot_for_city(city, plot);
    let campus = w.insert_district(district);
    assert_eq!(bill(w.state()), 0);
    w.edit_district(campus, |d| d.completed = true);
    let item = ProductionItem::Building(BuildingKind::Library);
    let cost = r.building(BuildingKind::Library).cost * 100;
    economy::queue::place_order(
        &mut w,
        city,
        ProductionOrder {
            item,
            cost,
            progress: 0,
            fraction: 0,
        },
        false,
    );
    assert_eq!(bill(w.state()), 100);
    w.edit_city(city, |c| c.queue.clear());
    w.add_city_building(city, BuildingKind::Library);
    assert_eq!(bill(w.state()), 200);
    w.pillage_building(city, BuildingKind::Library);
    assert_eq!(bill(w.state()), 100);
    w.edit_district(campus, |d| d.pillaged = true);
    assert_eq!(bill(w.state()), 0);
}
