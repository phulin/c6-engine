//! Staged Information era on the default Duel. From the ballot onward the
//! same command stream advances every seat through a full standard session.
use super::*;
use c6_ai::{HeuristicPolicy, MatchRunner, MatchSnapshot, Policy};
use c6_core::{BuildingKind, DistrictKind, ResourceKind, UnitKind};
use c6_core::{Rng, Yields};
use c6_rules::PlantProject;
use c6_sim::state::{
    climate::{Consumption, Fuel},
    congress::{Competition, Entrant},
};

const ACCORDS: Kind = Kind::ClimateAccords;

fn programs() -> [ProductionItem; 3] {
    let r = stock_rules();
    let capture = r.projects.iter().find(|d| d.recapture.is_some()).unwrap();
    let convert = r
        .projects
        .iter()
        .find(|d| matches!(d.plant,Some(PlantProject::Convert{create,..}) if create==BuildingKind::OilPowerPlant))
        .unwrap();
    let retire = r
        .projects
        .iter()
        .find(|d| d.plant == Some(PlantProject::Decommission(BuildingKind::OilPowerPlant)))
        .unwrap();
    [
        ProductionItem::Project(convert.kind),
        ProductionItem::Project(retire.kind),
        ProductionItem::Project(capture.kind),
    ]
}

fn session() -> Simulator {
    let r = stock_rules();
    let mut state = opening();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_world_era(Era::Information);
    w.set_turn(391);
    // The prior Games lockout leaves the Accords as the sole eligible draw.
    {
        let c = w.congress_mut();
        c.next_session = 391;
        c.competitions.push(Competition {
            kind: Kind::WorldGames,
            stage: Stage::Completed,
            start: 361,
            end: 390,
            entrants: vec![
                Entrant {
                    player: A,
                    score: 0,
                },
                Entrant {
                    player: B,
                    score: 0,
                },
            ],
        });
    };
    for actor in [A, B] {
        let city = capital(w.state(), actor);
        let plot = nearby(w.state(), city, 1, 1);
        let center = w.state().cities().get(city).unwrap().plot;
        economy::complete_item(
            &mut w,
            city,
            ProductionItem::District {
                kind: DistrictKind::IndustrialZone,
                plot,
            },
        );
        for k in [
            BuildingKind::Workshop,
            BuildingKind::Factory,
            BuildingKind::CoalPowerPlant,
        ] {
            economy::complete_item(&mut w, city, ProductionItem::Building(k));
        }
        // Stage high production in Rome to finish several 400-cost projects.
        if actor == A {
            w.add_fertility(center, Yields::whole(0, 55, 0, 0, 0, 0));
            // Guard the Industrial Zone throughout conversion, retirement and
            // recapture. This infantry also supplies the unit emissions under test.
            spawn_at(&mut w, A, UnitKind::Infantry, plot);
        }
        let p = w.player_mut(actor).unwrap();
        p.set_current_tech(Some(c6_core::TechKind::Rocketry));
        p.set_current_civic(Some(r.civics.last().unwrap().kind));
        p.set_gold(1_000_000);
        p.techs.insert(
            r.building(BuildingKind::OilPowerPlant)
                .prereq_tech
                .unwrap()
                .index(),
        );
        p.civics.insert(
            r.projects
                .iter()
                .find(|d| d.recapture.is_some())
                .unwrap()
                .prereq_civic
                .unwrap()
                .index(),
        );
        p.strategic_stock[ResourceKind::Coal.index()] = 50;
        p.strategic_stock[ResourceKind::Oil.index()] = 50;
    }
    // Historical coal leaves the world just below phase I after the
    // light-deforestation adjustment. No scores have been assigned.
    {
        let c = w.climate_mut();
        c.first_consumption = Some(300);
        c.modifier_percent = -20;
        c.deforestation_points = -91;
        c.power_emissions = 190 * 3280;
        let a = c.account_mut(B);
        a.current = 623;
        a.fuels.push(Fuel {
            resource: ResourceKind::Coal,
            total: Consumption {
                raw_q8: 190 * 256,
                weighted_q8: 190 * 256,
            },
            turn: Consumption::default(),
        });
    };
    refresh(&mut w);
    congress::advance(&mut w);
    assert_eq!(
        w.state().congress().agenda.last(),
        Some(&Issue::Competition(ACCORDS))
    );
    restore(&state)
}

struct Industry;
impl Policy for Industry {
    fn choose_command(&mut self, v: &PlayerView<'_>, rng: &mut Rng) -> Command {
        let city = v.player().capital;
        let c = v.own_city(city).unwrap();
        let [convert, retire, capture] = programs();
        let item = if v.actor() == B {
            // China keeps its plant online throughout the competition.
            if c.has_building(BuildingKind::CoalPowerPlant) {
                convert
            } else {
                capture
            }
        } else if c.has_building(BuildingKind::CoalPowerPlant) {
            convert
        } else if c.has_building(BuildingKind::OilPowerPlant) {
            retire
        } else {
            capture
        };
        if c.active_order().is_none_or(|o| o.item != item)
            && v.iter_city_projects(city).any(|k| k == item)
        {
            return Command::City(CityOrder::SetProduction { city, item });
        }
        if v.iter_obligations().next().is_some() {
            HeuristicPolicy::new().choose_command(v, rng)
        } else {
            Command::EndTurn
        }
    }
}
fn policies() -> Vec<Box<dyn Policy>> {
    vec![Box::new(Industry), Box::new(Industry)]
}

fn resume(r: &MatchRunner) -> MatchRunner {
    let bytes = bincode::serialize(&r.snapshot()).unwrap();
    let snapshot: MatchSnapshot = bincode::deserialize(&bytes).unwrap();
    MatchRunner::from_snapshot(snapshot, policies(), true)
}

#[test]
fn coal_to_oil_retirement_and_recapture_through_the_results_session() {
    let mut sim = session();
    let city = capital(sim.state(), A);
    let [convert, retire, capture] = programs();
    vote_all(&mut sim);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.carbon_balance().accords_points, None);
    assert_eq!(view.climate_phase(), 0);
    assert!(view.power_forecast(Some((city, retire))).is_none());
    let switch = view.power_forecast(Some((city, convert))).unwrap();
    assert_eq!(switch.fuel, [(ResourceKind::Oil, 1)]);
    let mut game = MatchRunner::new(sim, policies());
    let mut scores = [0; 2];
    let mut retired = false;
    let mut converted = false;
    let mut captures = 0;
    let mut replay: Option<MatchRunner> = None;
    let mut before = [0; 2];
    for turn in 391..421 {
        let mut orders = Vec::new();
        game.run_until_observed(turn, |id, _, cmd, forced| {
            assert!(!forced);
            orders.push((id, cmd.clone()));
        })
        .unwrap();
        if let Some(other) = &mut replay {
            let mut repeated = Vec::new();
            other
                .run_until_observed(turn, |id, _, cmd, _| repeated.push((id, cmd.clone())))
                .unwrap();
            assert_eq!(orders, repeated);
            assert_eq!(other.snapshot(), game.snapshot());
        }
        let s = game.sim.state();
        assert_eq!(s.turn(), turn + 1);
        let event = s.congress().competition(ACCORDS).unwrap();
        let view = PlayerView::from_simulator(&game.sim, A).unwrap();
        let c = view.own_city(city).unwrap();
        assert_eq!(view.climate_phase(), 1);
        if turn == 420 {
            assert_eq!(event.stage, Stage::Completed);
            assert!(s.congress().agenda.contains(&Issue::DiplomaticVictory));
            assert_eq!(view.carbon_balance().accords_points, None);
            assert!(converted && retired && captures >= 1);
            assert_eq!(points(&game.sim, A), before[0] + 2);
            assert_eq!(points(&game.sim, B), before[1]);
        } else {
            assert_eq!(event.stage, Stage::Active);
            for id in [A, B] {
                let me = s.climate().account(id).unwrap();
                let rival = s.climate().account(if id == A { B } else { A }).unwrap();
                let delta = me.current - me.previous;
                let worst = 0.max(delta).max(rival.current - rival.previous);
                let gain = worst - delta;
                assert_eq!(
                    PlayerView::from_simulator(&game.sim, id)
                        .unwrap()
                        .carbon_balance()
                        .accords_points,
                    Some(gain)
                );
                scores[id.index()] += gain;
            }
            if c.has_building(BuildingKind::OilPowerPlant) && !converted {
                converted = true;
                assert_eq!(view.player().power_fuel, [(ResourceKind::Oil, 1)]);
                let forecast = view.power_forecast(Some((city, retire))).unwrap();
                assert!(forecast.fuel.is_empty());
                assert_eq!(forecast.project_accords_points, 100);
            }
            if converted && !c.has_building(BuildingKind::OilPowerPlant) && !retired {
                retired = true;
                assert!(view.player().power_fuel.is_empty());
                scores[0] += 100;
                let forecast = view.power_forecast(Some((city, capture))).unwrap();
                assert_eq!(
                    (forecast.project_favor, forecast.project_accords_points),
                    (30, 0)
                );
                assert!(forecast.owner_co2 < view.player_co2());
                replay = Some(resume(&game));
            }
            captures = view.carbon_balance().captured / 50;
            before = [points(&game.sim, A), points(&game.sim, B)];
        }
        for id in [A, B] {
            assert_eq!(event.score(id), Some(scores[id.index()]));
        }
    }
    assert_eq!(game.sim.state().climate().unit_emissions, 30 * 980);
    assert!(scores[0] > scores[1]);
    assert!(game.sim.state().climate().power_emissions > 190 * 3280);
}

#[test]
fn dissenters_contribute_to_the_benchmark_but_cannot_retire_plants() {
    let mut sim = session();
    for actor in [A, B] {
        for issue in sim.state().congress().agenda.clone() {
            let view = PlayerView::from_simulator(&sim, actor).unwrap();
            let vote = view
                .iter_congress_votes(issue)
                .find(|v| {
                    if issue == Issue::Competition(ACCORDS) {
                        v.choice.support == (actor == A)
                            && v.votes == if actor == A { 2 } else { 1 }
                    } else {
                        v.votes == 1
                    }
                })
                .unwrap();
            sim.execute(actor, Command::Vote(vote)).unwrap();
        }
    }
    let mut runner = MatchRunner::new(sim, policies());
    runner.run_until(392).unwrap();
    let s = runner.sim.state();
    let accords = s.congress().competition(ACCORDS).unwrap();
    assert_eq!(accords.stage, Stage::Active);
    assert_eq!(accords.score(B), None);
    let r = stock_rules();
    let coal = ProductionItem::Project(
        r.projects
            .iter()
            .find(|d| d.plant == Some(PlantProject::Decommission(BuildingKind::CoalPowerPlant)))
            .unwrap()
            .kind,
    );
    for actor in [A, B] {
        let v = PlayerView::from_simulator(&runner.sim, actor).unwrap();
        let city = capital(s, actor);
        assert_eq!(
            v.iter_city_projects(city).any(|item| item == coal),
            actor == A
        );
        assert_eq!(v.power_forecast(Some((city, coal))).is_some(), actor == A);
        assert_eq!(v.carbon_balance().accords_points.is_some(), actor == A);
        assert!(v.power_forecast(Some((city, programs()[2]))).is_some());
    }
    assert_eq!(
        s.climate().worst_change,
        s.climate()
            .footprint_change(A)
            .max(s.climate().footprint_change(B))
    );
}

#[test]
fn next_dispatch_establishes_the_governor_before_burning_fuel() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 16);
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::IndustrialZone,
                plot: plot(3),
            },
        );
        for k in [
            BuildingKind::Factory,
            BuildingKind::ResearchLab,
            BuildingKind::CoalPowerPlant,
        ] {
            w.add_city_building(city, k);
        }
        let promotion = c6_rules::GovernorPromotion::Industrialist;
        let g = promotion.governor();
        w.edit_governors(A, |gov, sites| {
            gov.earned[g as usize] = 1 | promotion.bit();
            sites[g as usize] = city;
            gov.sites.push((g, city, g.turns_to_establish() - 1));
        });
        w.player_mut(A).unwrap().strategic_stock[ResourceKind::Coal.index()] = 2;
        city
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let forecast = v.power_forecast(None).unwrap();
    assert_eq!(forecast.fuel, [(ResourceKind::Coal, 1)]);
    assert_eq!(forecast.owner_co2, 3);
    assert_eq!(forecast.cities[0].temporary, 5);
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.advance_governors(A);
    economy::power::settle(&mut w, A);
    assert_eq!(s.cities().get(city).unwrap().temporary_power(), 5);
    assert_eq!(s.climate().power_emissions, forecast.power_emissions);
    assert_eq!(v.player_co2(), 0);
}

#[test]
fn new_and_repaired_solar_power_are_live_before_any_fuel_dispatch() {
    let r = stock_rules();
    let solar = r
        .improvements
        .iter()
        .find(|d| d.key == "solar_farm")
        .unwrap();
    for repair in [false, true] {
        let (mut sim, (city, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 16);
            let builder = spawn(w, A, UnitKind::Builder, 3);
            w.player_mut(A)
                .unwrap()
                .techs
                .insert(solar.prereq_tech.unwrap().index());
            if repair {
                w.set_improvement(plot(3), solar.kind);
                w.set_improvement_pillaged(plot(3), true);
            }
            (city, builder)
        });
        let cmd = if repair {
            UnitOrder::BuilderAction {
                builder,
                action: c6_sim::BuilderAction::RepairImprovement,
            }
        } else {
            UnitOrder::ImproveTile {
                builder,
                improvement: solar.kind,
            }
        };
        sim.execute(A, Command::Unit(cmd)).unwrap();
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.free_city_power(city), Some(2));
        let power = v.city_power(city).unwrap();
        assert_eq!((power.free, power.temporary, power.missing), (2, 0, 0));
        assert!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .city_power(city)
                .is_none()
        );
        let c = v.own_city(city).unwrap();
        assert!(c.ever_generated_power);
        assert_eq!(c.free_power_at_dispatch, 0);
        assert_eq!(v.player_co2(), 0);
    }
}
