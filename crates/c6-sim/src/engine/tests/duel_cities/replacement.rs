//! A coastal holy city in the default Duel, with both seats replayed
//! through the siege, disposition and first activation after replacement.
use super::*;
use crate::{
    CityOrder, CombatOrder, Command, MovementOrder, ProgressionOrder, ReligionOrder, UnitOrder,
    progression::{culture, works},
};
use c6_core::{PlotId, RouteTier, UnitId};
use c6_rules::Terrain;

fn ready(mut state: GameState) -> Simulator {
    let mut rt = SimRuntime::rebuild(&state);
    visibility::refresh_all(
        stock_rules().0,
        &mut state.world_mut(&mut DeltaLog::new()),
        &mut rt,
    );
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

mod collections;
mod displacement;
mod grants;
mod handover;
mod holy_sites;
mod improvement_control;
mod placement;

fn replay(sim: &mut Simulator, cmd: Command) {
    replay_events(sim, cmd);
}

fn replay_events(sim: &mut Simulator, cmd: Command) -> Vec<crate::GameEvent> {
    let actor = sim.state().active_player();
    let state = serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    assert_eq!(sim.state(), &state);
    let mut saved = Simulator::from_snapshot(state).with_runtime_verification(true);
    let report = sim
        .execute(actor, cmd.clone())
        .unwrap_or_else(|e| panic!("{actor:?} {cmd:?}: {e:?}"));
    assert_eq!(saved.execute(actor, cmd).unwrap(), report);
    assert_eq!(sim.state(), saved.state());
    report.events
}

fn end(sim: &mut Simulator) {
    let i = stock_rules().1;
    let owner = sim.state().active_player();
    for ob in sim.obligations(owner) {
        use crate::Obligation::*;
        match ob {
            ChooseTech => replay(
                sim,
                Command::Progression(ProgressionOrder::ChooseTech { tech: i.pottery }),
            ),
            ChooseProduction(city) => replay(
                sim,
                Command::City(CityOrder::SetProduction {
                    city,
                    item: ProductionItem::Unit(i.scout),
                }),
            ),
            _ => panic!("{ob:?}"),
        }
    }
    replay(sim, Command::EndTurn);
}

fn attack(attacker: UnitId, plot: PlotId) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker,
        plot,
        mode: AttackMode::Melee,
    })
}
fn decide(city: CityId, disposition: CaptureDisposition) -> Command {
    Command::City(CityOrder::ResolveCapture { city, disposition })
}

#[test]
fn naval_conquest_keeps_the_temple_or_releases_the_holy_plot_for_a_new_settlement() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let beijing = s.cities().get(home).unwrap().plot;
    let b = s.board();
    let g = b.geometry();
    let (plot, water, site, approach) = g
        .neighborhood(beijing, 8)
        .find_map(|p| {
            if !b.is_passable_land(p)
                || b.is_hills(p)
                || b.natural_wonder(p).is_some()
                || b.has_camp(p)
                || b.has_goody(p)
                || s.cities().iter().any(|(_, c)| g.distance(c.plot, p) < 4)
                || g.neighborhood(p, 1)
                    .any(|q| b.owner(q).is_some() || s.units().iter().any(|(_, u)| u.plot == q))
            {
                return None;
            }
            let water = g
                .neighborhood(p, 1)
                .skip(1)
                .find(|&q| b.terrain(q).is_water())?;
            if b.terrain(water) != Terrain::Coast || !b.is_navigable_water(water) {
                return None;
            }
            let mut land = g.neighborhood(p, 1).skip(1).filter(|&q| {
                b.is_passable_land(q)
                    && b.natural_wonder(q).is_none()
                    && !b.has_camp(q)
                    && !b.has_goody(q)
                    && !b.crosses_river(q, p)
            });
            Some((p, water, land.next()?, land.next()?))
        })
        .unwrap();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_active_player(CHINA);
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
    visibility::survey_world(r, &mut w, CHINA);
    let settler = spawn_unit(r, &mut w, CHINA, i.settler, plot, None);
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        }),
    );
    let city = sim.state().city_at_plot(plot).unwrap().0;
    // Stage a developed settlement and siege. Start the route and found
    // the religion with Qin before handing the turn to Trajan.
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    w.edit_city(city, |c| {
        c.population = 4;
        c.hp = 1;
    });
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind: i.holy_site,
            plot: site,
        },
    );
    for kind in [i.shrine, i.temple] {
        economy::create_building(r, &mut w, city, kind);
    }
    w.player_mut(CHINA).unwrap().set_trade_capacity(1);
    w.player_mut(CHINA)
        .unwrap()
        .set_pantheon(Some(i.belief_religious_settlements));
    let prophet = spawn_unit(r, &mut w, CHINA, i.great_prophet, site, None);
    works::relic(
        r,
        &mut w,
        CHINA,
        prophet,
        c6_state::works::RelicSource::ReligiousUnit,
    );
    let relic = w.state().cities().get(city).unwrap().works[0];
    let trader = spawn_unit(r, &mut w, CHINA, i.trader, plot, None);
    let galley = spawn_unit(r, &mut w, ROME, i.galley, water, None);
    let replacement = spawn_unit(r, &mut w, ROME, i.settler, approach, None);
    w.set_route(approach, RouteTier::Ancient);
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Religion(ReligionOrder::FoundReligion {
            prophet,
            founder_belief: i.belief_tithe,
            follower_belief: i.belief_work_ethic,
        }),
    );
    replay(
        &mut sim,
        Command::City(CityOrder::SetCitizenFocus {
            city,
            focus: CitizenFocus::Faith,
        }),
    );
    replay(
        &mut sim,
        Command::City(CityOrder::ManageCitizen { city, plot: site }),
    );
    replay(
        &mut sim,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination: home,
        }),
    );
    let religion = sim.state().players().get(CHINA).unwrap().religion.unwrap();
    assert_eq!(
        culture::city_tourism_per_turn(r, sim.state(), city),
        Some(16)
    );
    assert!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .locked_plots
            .contains(&site)
    );
    end(&mut sim);
    while sim.state().active_player() != ROME {
        end(&mut sim);
    }
    assert!(sim.state().trade_itinerary(city, home).is_some());
    replay(&mut sim, attack(galley, plot));
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!(s.units().get(galley).unwrap().plot, plot);
    assert_eq!((c.owner, c.population, c.loyalty), (ROME, 3, 50));
    assert_eq!(c.owner_before_occupation, Some(CHINA));
    assert_eq!(c.citizen_focus, CitizenFocus::Balanced);
    assert!(c.locked_plots.is_empty());
    assert_eq!(c.worked_plots.len(), 3);
    assert!(
        c.worked_plots
            .iter()
            .all(|&p| s.board().city_owner(p) == Some(city))
    );
    assert!(
        c.territory
            .iter()
            .all(|&p| s.board().owner(p) == Some(ROME))
    );
    assert!(c.trading_posts.contains(ROME.index()));
    assert!(s.trade_routes().is_empty() && s.trade_itinerary(city, home).is_none());
    let returned = s.units().get(trader).unwrap();
    assert_eq!(returned.plot, beijing);
    assert!(returned.movement.is_zero());
    assert_eq!(c.works, [relic]);
    assert_eq!(works::owner_output(r, s, c).0.faith, 400);
    assert_eq!(culture::city_tourism_per_turn(r, s, city), Some(8));
    assert_eq!(s.religions().get(religion).unwrap().holy_city, city);
    assert_eq!(c.majority_religion(), Some(religion));
    assert!(economy::city_yields(r, s, city).faith >= 400);
    assert!(
        sim.validate(ROME, &decide(city, CaptureDisposition::Liberate))
            .is_err()
    );
    let mut keep = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    replay(&mut keep, decide(city, CaptureDisposition::Keep));
    assert!(keep.state().cities().get(city).unwrap().occupied);
    assert!(
        keep.state()
            .diplomacy()
            .get(ROME, CHINA)
            .occupies_original_city
    );
    assert_eq!(keep.state().units().get(galley).unwrap().plot, plot);
    end(&mut keep);
    assert_eq!(keep.state().active_player(), CHINA);
    assert_eq!(keep.state().cities().get(city).unwrap().works, [relic]);

    let old = c.territory.clone();
    replay(&mut sim, decide(city, CaptureDisposition::Raze));
    let s = sim.state();
    assert!(s.cities().get(city).is_none());
    assert!(
        old.iter()
            .all(|&p| s.board().owner(p).is_none() && !s.board().has_structure(p))
    );
    assert_eq!(s.units().get(galley).unwrap().plot, water);
    assert!(s.religions().get(religion).unwrap().holy_city.is_none());
    assert!(!s.available_relics().contains(relic.relic.unwrap() as usize));
    assert!(!s.diplomacy().get(ROME, CHINA).occupies_original_city);
    replay(
        &mut sim,
        Command::Movement(MovementOrder::MoveUnit {
            unit: replacement,
            to: plot,
        }),
    );
    replay(
        &mut sim,
        Command::Unit(UnitOrder::FoundCity {
            settler: replacement,
            name: String::new(),
        }),
    );
    let s = sim.state();
    let (new, c) = s.city_at_plot(plot).unwrap();
    assert_ne!(new, city);
    assert_eq!(s.religions().get(religion).unwrap().holy_city, new);
    assert_eq!(
        (c.owner, c.original_owner, c.population, c.loyalty),
        (ROME, ROME, 1, 100)
    );
    assert!(c.works.is_empty() && c.majority_religion().is_none());
    assert!(c.has_building(i.monument) && !c.has_building(i.temple));
    assert_eq!(c.worked_plots.len(), 1);
    assert_eq!(culture::city_tourism_per_turn(r, s, new), Some(0));
    end(&mut sim);
    assert_eq!(sim.state().active_player(), CHINA);
    assert_eq!(
        sim.state().religions().get(religion).unwrap().holy_city,
        new
    );
}

#[test]
fn china_takes_bologna_then_rome_returns_the_seat_by_melee_and_liberation() {
    let (r, i) = stock_rules();
    let minor = PlayerId::new(3);
    let mut s = duel();
    let city = capital(&s, minor);
    let plot = s.cities().get(city).unwrap().plot;
    let b = s.board();
    let mut approaches = b
        .geometry()
        .neighborhood(plot, 1)
        .skip(1)
        .filter(|&p| b.is_passable_land(p) && !s.units().iter().any(|(_, u)| u.plot == p));
    let (a, b) = (approaches.next().unwrap(), approaches.next().unwrap());
    drop(approaches);
    let monument = s
        .cities()
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&p| p != plot && p != a && p != b)
        .unwrap();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_active_player(CHINA);
    for (x, y) in [(ROME, CHINA), (CHINA, minor), (ROME, minor)] {
        w.set_met(x, y);
    }
    w.player_mut(CHINA).unwrap().set_envoys_available(1);
    w.set_war(CHINA, minor, true);
    w.complete_wonder(i.pyramids, city, monument);
    economy::wonders::set_damage(r, &mut w, monument, true);
    w.player_mut(minor).unwrap().insert_tech(i.masonry);
    w.set_war(ROME, CHINA, true);
    w.edit_city(city, |c| {
        c.population = 6;
        c.hp = 1;
    });
    let warrior = spawn_unit(r, &mut w, CHINA, i.warrior, a, None);
    // The second assault must clear the half-health city in one hit.
    let assault = r
        .units
        .iter()
        .filter(|u| u.flags.can_capture_cities)
        .max_by_key(|u| u.melee)
        .unwrap()
        .kind;
    let attacker = spawn_unit(r, &mut w, ROME, assault, b, None);
    let mut sim = ready(s);
    replay(&mut sim, attack(warrior, plot));
    assert!(!sim.state().players().get(minor).unwrap().alive);
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!((c.owner, c.population, c.occupied), (CHINA, 4, false));
    assert!(
        !sim.state()
            .diplomacy()
            .get(CHINA, minor)
            .occupies_original_city
    );
    end(&mut sim);
    while sim.state().active_player() != ROME {
        end(&mut sim);
    }
    replay(&mut sim, attack(attacker, plot));
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!((c.owner, c.population, c.original_owner), (ROME, 3, minor));
    assert_eq!(c.owner_before_occupation, Some(CHINA));
    assert!(
        sim.validate(ROME, &decide(city, CaptureDisposition::LiberatePrevious))
            .is_err()
    );
    replay(&mut sim, decide(city, CaptureDisposition::Liberate));
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!((c.owner, c.loyalty, c.occupied), (minor, 100, false));
    assert_eq!(c.owner_before_occupation, Some(minor));
    assert_eq!(c.identity.liberator, Some(ROME));
    let repair = ProductionItem::Wonder {
        kind: i.pyramids,
        plot: monument,
    };
    assert!(economy::can_produce(r, s, city, repair).is_ok());
    assert_eq!(
        economy::city_production_cost_hundredths(r, s, c, repair),
        5500
    );
    assert_eq!(s.operating_wonder_city(i.pyramids), None);
    assert_eq!(s.board().city_owner(monument), Some(city));
    assert!(s.players().get(minor).unwrap().alive);
    assert_eq!(capital(s, minor), city);
    assert!(c.has_building(i.palace));
    assert_eq!(s.effective_envoys(ROME, minor), 2);
    assert!(!s.is_at_war(CHINA, minor));
    assert_eq!(
        crate::diplomacy::can_send_envoy(s, CHINA, minor),
        Err("influence blocked by declaration of war")
    );
    assert!(!s.diplomacy().get(ROME, minor).influence_blocked);
    assert_ne!(s.units().get(attacker).unwrap().plot, plot);
    assert!(!s.diplomacy().get(ROME, CHINA).occupies_original_city);
    end(&mut sim);
    assert_eq!(sim.state().active_player(), CHINA);
    assert_eq!(
        sim.state().cities().get(city).unwrap().identity.liberator,
        Some(ROME)
    );
}

#[test]
fn ships_can_share_an_exit_with_embarked_troops_but_not_another_galley() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let b = s.board();
    let plot = b
        .geometry()
        .neighborhood(s.cities().get(capital(&s, CHINA)).unwrap().plot, 10)
        .find(|&p| {
            b.is_passable_land(p)
                && b.owner(p).is_none()
                && b.natural_wonder(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
                && s.cities()
                    .iter()
                    .all(|(_, c)| b.geometry().distance(c.plot, p) >= 4)
                && b.geometry()
                    .neighborhood(p, 1)
                    .all(|q| !s.units().iter().any(|(_, u)| u.plot == q))
                && b.geometry()
                    .neighborhood(p, 1)
                    .filter(|&q| b.terrain(q) == Terrain::Coast)
                    .count()
                    >= 2
        })
        .unwrap();
    let water: Vec<_> = b
        .geometry()
        .neighborhood(plot, 1)
        .filter(|&p| b.terrain(p).is_water())
        .collect();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let settler = spawn_unit(r, &mut w, CHINA, i.settler, plot, None);
    lifecycle::can_found_city(r, w.state(), CHINA, settler).unwrap();
    let city = lifecycle::apply_found_city(r, i, &mut w, CHINA, settler, plot, String::new());
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
    w.edit_city(city, |c| c.hp = 1);
    let ship = spawn_unit(r, &mut w, ROME, i.galley, water[1], None);
    spawn_unit(r, &mut w, ROME, i.galley, water[0], None);
    let mut sim = ready(s);
    replay(&mut sim, attack(ship, plot));
    assert_eq!(sim.state().units().get(ship).unwrap().plot, plot);
    // Branch at the disposition checkpoint to exercise both stacking
    // cases without moving another unit during the pending decision.
    for blocked in [true, false] {
        let mut s = sim.snapshot();
        let mut w = s.world_mut(&mut log);
        for &p in &water[1..] {
            let kind = if blocked { i.galley } else { i.warrior };
            let unit = spawn_unit(r, &mut w, ROME, kind, p, None);
            w.edit_unit(unit, |u| u.embarked = !blocked);
        }
        let mut branch = ready(s);
        replay(&mut branch, decide(city, CaptureDisposition::Raze));
        assert_eq!(
            branch.state().units().get(ship).map(|u| u.plot),
            (!blocked).then_some(water[1])
        );
    }
}

mod rebellion;
mod recovery;
