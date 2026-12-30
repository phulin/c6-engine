use super::*;
use c6_ai::{HeuristicPolicy, NpcDriver, Policy};
use c6_core::{BuildingKind, DistrictKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{CompetitionKind::ClimateAccords, GameSpeed, Leader, PlantProject};
use c6_sim::state::{
    ProductionItem::RepairBuilding,
    congress::{Competition, Entrant, Resolution, Stage, Target},
};

fn project(which: impl Fn(PlantProject) -> bool) -> ProductionItem {
    Project(
        stock_rules()
            .projects
            .iter()
            .find(|p| p.plant.is_some_and(&which))
            .unwrap()
            .kind,
    )
}

fn convert(to: BuildingKind) -> ProductionItem {
    project(|p| matches!(p, PlantProject::Convert { create, .. } if create == to))
}

#[test]
fn prospective_load_can_black_out_a_factory_and_its_neighbor_without_sharing_power_with_qin() {
    let r = stock_rules();
    let (sim, (home, near, foreign)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.player_mut(B).unwrap().leader = Some(Leader::QinShiHuang);
        let home = found(w, A, 6);
        let near = found(w, A, 11);
        let foreign = found(w, B, 2);
        station(w, home, 7, BuildingKind::CoalPowerPlant);
        w.add_city_building(foreign, BuildingKind::Factory);
        economy::complete_item(
            w,
            home,
            District {
                kind: DistrictKind::Campus,
                plot: plot(5),
            },
        );
        w.add_city_building(home, BuildingKind::Library);
        w.add_city_building(home, BuildingKind::University);
        let p = w.player_mut(A).unwrap();
        p.techs.insert(
            r.building(BuildingKind::ResearchLab)
                .prereq_tech
                .unwrap()
                .index(),
        );
        p.strategic_stock[ResourceKind::Coal.index()] = 1;
        (home, near, foreign)
    });
    let before = sim.snapshot();
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let baseline = v.power_forecast(None).unwrap();
    let lab = v
        .power_forecast(Some((home, Building(BuildingKind::ResearchLab))))
        .unwrap();
    assert_eq!(baseline.cities.len(), 2);
    assert_eq!(baseline.cities[1].city, near);
    assert_eq!(baseline.cities[0].temporary, 2);
    assert_eq!(
        (
            lab.cities[0].required,
            lab.cities[0].temporary,
            lab.cities[0].missing
        ),
        (5, 4, 1)
    );
    // The neighboring city lacks an amenity and loses 90% of the
    // three-point regional bonus. The capital loses the full three.
    assert_eq!(
        lab.cities[1].yields.production - baseline.cities[1].yields.production,
        -270
    );
    assert_eq!(
        lab.net_yields.production - baseline.net_yields.production,
        -570
    );
    assert_eq!(lab.net_yields.science - baseline.net_yields.science, 300);
    assert_eq!(lab.net_yields.gold - baseline.net_yields.gold, -300);
    assert!(
        v.power_forecast(Some((foreign, Building(BuildingKind::ResearchLab))))
            .is_none()
    );
    assert_eq!(sim.state(), &before);
    let mut state = before;
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(A).unwrap().strategic_stock[ResourceKind::Coal.index()] = 2;
    w.add_city_building(home, BuildingKind::ResearchLab);
    w.pillage_building(home, BuildingKind::ResearchLab);
    let restored = Simulator::from_snapshot(state);
    let view = PlayerView::from_simulator(&restored, A).unwrap();
    let after = view
        .power_forecast(Some((home, RepairBuilding(BuildingKind::ResearchLab))))
        .unwrap();
    assert_eq!(after.cities[0].temporary, 5);
    assert_eq!(after.fuel, [(ResourceKind::Coal, 2)]);
    assert_eq!(after.net_yields.science - baseline.net_yields.science, 800);
    assert_eq!(after.net_yields.production, baseline.net_yields.production);
}

#[test]
fn each_recipient_pays_separately_and_the_military_can_exhaust_the_preferred_fuel() {
    let r = stock_rules();
    let (sim, (home, near)) = scenario_at_speed(&[PlayerKind::Major; 2], GameSpeed::Epic, |w| {
        let home = found(w, A, 2);
        let near = found(w, A, 8);
        found(w, B, 17);
        station(w, home, 3, BuildingKind::CoalPowerPlant);
        station(w, near, 7, BuildingKind::OilPowerPlant);
        w.add_city_building(near, BuildingKind::ResearchLab);
        for x in [2, 3, 4, 5] {
            spawn(w, A, UnitKind::Infantry, x);
        }
        let p = w.player_mut(A).unwrap();
        p.strategic_stock[ResourceKind::Coal.index()] = 2;
        p.strategic_stock[ResourceKind::Oil.index()] = 3;
        (home, near)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let prediction = view.power_forecast(None).unwrap();
    assert!(
        prediction
            .military_shortages
            .contains(ResourceKind::Oil.index())
    );
    assert_eq!(prediction.fuel, [(ResourceKind::Coal, 2)]);
    assert_eq!(
        prediction
            .deliveries
            .iter()
            .map(|d| (d.host, d.city, d.units, d.power))
            .collect::<Vec<_>>(),
        [(home, home, 1, 2), (home, near, 1, 5)]
    );
    // 3280 / 1.5 truncates to 2186 twice, as opposed to 4373.
    assert_eq!(prediction.power_emissions, 4372);
    let mut state = sim.snapshot();
    economy::power::settle(
        &mut state.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
        A,
    );
    let p = state.players().get(A).unwrap();
    assert_eq!(p.strategic_stock, prediction.stock);
    assert_eq!(state.climate().power_emissions, prediction.power_emissions);
    assert_eq!(state.climate().unit_emissions, prediction.unit_emissions);
}

#[test]
fn conversion_recommission_and_competing_decommission_use_live_queue_eligibility() {
    let r = stock_rules();
    let switch = convert(BuildingKind::NuclearPowerPlant);
    let remove = project(|p| p == PlantProject::Decommission(BuildingKind::NuclearPowerPlant));
    let service = project(|p| p == PlantProject::Recommission(BuildingKind::NuclearPowerPlant));
    let (mut sim, home) = setup(|w, c| {
        station(w, c, 3, BuildingKind::CoalPowerPlant);
        let p = w.player_mut(A).unwrap();
        p.techs.insert(
            r.building(BuildingKind::NuclearPowerPlant)
                .prereq_tech
                .unwrap()
                .index(),
        );
        p.strategic_stock[ResourceKind::Uranium.index()] = 1;
    });
    let preview = |s: &Simulator, item| {
        PlayerView::from_simulator(s, A)
            .unwrap()
            .power_forecast(Some((home, item)))
    };
    let nuclear = preview(&sim, switch).unwrap();
    assert_eq!(nuclear.fuel, [(ResourceKind::Uranium, 1)]);
    assert_eq!(nuclear.cities[0].reactor.unwrap().plot, plot(3));
    assert!(preview(&sim, service).is_none());
    set(&mut sim, home, switch);
    assert_eq!(credit(&mut sim, home, 39900), None);
    let mut blocked = sim.snapshot();
    blocked
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .congress_mut()
        .resolutions
        .push(Resolution {
            target: Target::PowerPlant(BuildingKind::NuclearPowerPlant),
            support: true,
        });
    let mut banned = Simulator::from_snapshot(blocked);
    assert!(preview(&banned, switch).is_none());
    assert_eq!(credit(&mut banned, home, 100), None);
    assert!(
        banned
            .state()
            .cities()
            .get(home)
            .unwrap()
            .has_building(BuildingKind::CoalPowerPlant)
    );
    assert_eq!(credit(&mut sim, home, 100), Some(switch));
    assert!(preview(&sim, remove).is_none());
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    economy::complete_item(&mut w, home, remove);
    assert!(
        w.state()
            .cities()
            .get(home)
            .unwrap()
            .has_building(BuildingKind::NuclearPowerPlant)
    );
    w.pillage_building(home, BuildingKind::NuclearPowerPlant);
    w.climate_mut().disasters.reactors[0].age = 31;
    w.congress_mut().competitions.push(Competition {
        kind: ClimateAccords,
        stage: Stage::Active,
        start: 1,
        end: 31,
        entrants: vec![Entrant {
            player: A,
            score: 0,
        }],
    });
    let damaged = Simulator::from_snapshot(state);
    let reset = preview(&damaged, service).unwrap();
    assert_eq!(reset.cities[0].reactor.unwrap().age, 0);
    assert_eq!(reset.fuel, nuclear.fuel);
    let retired = preview(&damaged, remove).unwrap();
    assert_eq!(retired.cities[0].reactor, None);
    assert_eq!(retired.cities[0].missing, 2);
    assert!(retired.fuel.is_empty());
    assert_eq!(damaged.state().climate().disasters.reactors[0].age, 31);
}

// Start from the actual Duel roster, opening settler and map. Stage only
// industrial infrastructure, research and a final production credit.
fn rome() -> (GameState, CityId) {
    let r = stock_rules();
    let mut sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let settler = sim
        .state()
        .players()
        .get(A)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&u| sim.state().units().get(u).unwrap().kind == UnitKind::Settler)
        .unwrap();
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Rome".into(),
        }),
    )
    .unwrap();
    let city = sim.state().players().get(A).unwrap().capital;
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let p = w.player_mut(A).unwrap();
    for k in [
        BuildingKind::CoalPowerPlant,
        BuildingKind::Factory,
        BuildingKind::Workshop,
    ] {
        p.techs.insert(r.building(k).prereq_tech.unwrap().index());
    }
    p.techs.insert(
        r.district(DistrictKind::IndustrialZone)
            .prereq_tech
            .unwrap()
            .index(),
    );
    p.techs
        .insert(r.resource(ResourceKind::Coal).reveal_tech.unwrap().index());
    p.set_gold(500000);
    p.set_current_tech(Some(TechKind::Rocketry));
    p.set_current_civic(Some(r.civics.last().unwrap().kind));
    let c = w.state().cities().get(city).unwrap();
    let site = c
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            economy::can_produce(
                r,
                w.state(),
                city,
                District {
                    kind: DistrictKind::IndustrialZone,
                    plot,
                },
            )
            .is_ok()
        })
        .unwrap();
    let mine = c
        .territory
        .iter()
        .copied()
        .find(|&plot| plot != site && plot != c.plot && !c.worked_plots.contains(&plot))
        .unwrap();
    w.set_resource(mine, ResourceKind::Coal);
    w.set_improvement(mine, c6_core::ImprovementKind::Mine);
    economy::complete_item(
        &mut w,
        city,
        District {
            kind: DistrictKind::IndustrialZone,
            plot: site,
        },
    );
    w.edit_city(city, |c| c.production_overflow = 30000);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    for kind in [BuildingKind::Workshop, BuildingKind::Factory] {
        sim.execute(
            A,
            Command::City(CityOrder::PurchaseGold {
                city,
                item: Building(kind),
            }),
        )
        .unwrap();
    }
    (sim.snapshot(), city)
}

#[test]
fn seeded_duel_first_construction_and_repair_each_run_four_activations_and_replay() {
    let (seed, city) = rome();
    for repair in [false, true] {
        let mut state = seed.clone();
        let item = if repair {
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            economy::complete_item(&mut w, city, Building(BuildingKind::CoalPowerPlant));
            w.pillage_building(city, BuildingKind::CoalPowerPlant);
            RepairBuilding(BuildingKind::CoalPowerPlant)
        } else {
            Building(BuildingKind::CoalPowerPlant)
        };
        let saved = bincode::serialize(&state).unwrap();
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        let mut replay = Simulator::from_snapshot(bincode::deserialize(&saved).unwrap())
            .with_runtime_verification(true);
        let mut rng = sim.state().rng().policy;
        let mut npc = NpcDriver::new();
        let mut policies = [HeuristicPolicy::new(), HeuristicPolicy::new()];
        let mut send = |sim: &mut Simulator, cmd: c6_sim::Decision| {
            let actor = sim.state().active_player();
            let start = sim.state().rng().gameplay.call_count();
            let draws = cmd.draws().len() as u32;
            let events = sim.execute_decision(actor, cmd.clone()).unwrap();
            assert!(sim.state().rng().gameplay.call_count() >= start + draws);
            assert_eq!(events, replay.execute_decision(actor, cmd).unwrap());
            assert!(sim.state() == replay.state());
        };
        for round in 0..4 {
            let v = PlayerView::from_simulator(&sim, A).unwrap();
            let expected = v
                .power_forecast((round == 0).then_some((city, item)))
                .unwrap();
            assert_eq!(expected.fuel, [(ResourceKind::Coal, 1)]);
            if round == 0 {
                send(
                    &mut sim,
                    Command::City(CityOrder::SetProduction { city, item }).into(),
                );
            }
            let turn = sim.state().turn();
            for _ in 0..256 {
                let actor = sim.state().active_player();
                if actor == A && sim.state().turn() > turn {
                    break;
                }
                let v = PlayerView::from_simulator(&sim, actor).unwrap();
                let cmd = if actor == A && v.iter_obligations().next().is_none() {
                    Command::EndTurn.into()
                } else if actor == A || actor == B {
                    policies[actor.index()].choose_command(&v, &mut rng).into()
                } else {
                    npc.decide(&sim)
                };
                send(&mut sim, cmd);
            }
            assert_eq!(sim.state().turn(), turn + 1);
            let c = sim.state().cities().get(city).unwrap();
            assert!(c.has_operating_building(BuildingKind::CoalPowerPlant));
            assert_eq!(c.temporary_power(), 2);
            let p = sim.state().players().get(A).unwrap();
            assert_eq!(p.power_fuel, expected.fuel);
            assert_eq!(
                p.strategic_amount(ResourceKind::Coal),
                expected.stock[ResourceKind::Coal.index()]
            );
            assert_eq!(sim.state().climate().power_emissions, (round + 1) * 3280);
        }
    }
}

#[test]
fn new_laboratory_changes_tomorrows_extraction_but_not_todays_dispatch_tie() {
    let r = stock_rules();
    let (mut sim, home) = setup(|w, c| {
        let other = found(w, A, 8);
        station(w, c, 3, BuildingKind::CoalPowerPlant);
        station(w, other, 7, BuildingKind::OilPowerPlant);
        economy::complete_item(
            w,
            c,
            District {
                kind: DistrictKind::Campus,
                plot: plot(1),
            },
        );
        w.add_city_building(c, BuildingKind::University);
        w.set_resource(plot(2), ResourceKind::Coal);
        w.set_resource(plot(8), ResourceKind::Oil);
        let p = w.player_mut(A).unwrap();
        p.competition_rewards.lab_accumulation = 1;
        p.techs.insert(
            r.building(BuildingKind::ResearchLab)
                .prereq_tech
                .unwrap()
                .index(),
        );
        for fuel in [ResourceKind::Coal, ResourceKind::Oil] {
            p.techs
                .insert(r.resource(fuel).reveal_tech.unwrap().index());
        }
        w.edit_city(c, |c| c.production_overflow = 44000);
        let p = w.player_mut(B).unwrap();
        p.set_current_tech(Some(TechKind::Rocketry));
        p.set_current_civic(Some(r.civics.last().unwrap().kind));
        let city = p.capital;
        w.edit_city(city, |c| {
            c.queue.push(c6_sim::state::ProductionOrder {
                item: Train(UnitKind::Warrior),
                cost: 100000,
                progress: 0,
                fraction: 0,
            })
        });
    });
    let item = Building(BuildingKind::ResearchLab);
    set(&mut sim, home, item);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let expected = v.power_forecast(Some((home, item))).unwrap();
    assert_eq!(expected.fuel, [(ResourceKind::Oil, 2)]);
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(B);
    let mut game = Simulator::from_snapshot(s).with_runtime_verification(true);
    game.execute(B, Command::EndTurn).unwrap();
    let v = PlayerView::from_simulator(&game, A).unwrap();
    assert_eq!(v.player().power_fuel, expected.fuel);
    assert_eq!(v.player().strategic_stock, expected.stock);
    let next = v.strategic_accumulation();
    assert_eq!(
        (
            next[ResourceKind::Coal.index()],
            next[ResourceKind::Oil.index()]
        ),
        (4, 3)
    );
}

#[test]
fn logistics_after_conversion_keeps_the_host_powered_and_exports_the_first_fuel() {
    let r = stock_rules();
    let order = convert(BuildingKind::OilPowerPlant);
    let logistics = Project(
        r.projects
            .iter()
            .find(|def| def.activity.as_ref().is_some_and(|a| a.fully_powered))
            .unwrap()
            .kind,
    );
    let (mut sim, (home, near)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let near = found(w, A, 8);
        found(w, B, 17);
        station(w, home, 3, BuildingKind::CoalPowerPlant);
        w.add_city_building(near, BuildingKind::ResearchLab);
        let p = w.player_mut(A).unwrap();
        p.techs.insert(
            r.building(BuildingKind::OilPowerPlant)
                .prereq_tech
                .unwrap()
                .index(),
        );
        p.strategic_stock[ResourceKind::Oil.index()] = 1;
        (home, near)
    });
    set(&mut sim, home, order);
    sim.execute(
        A,
        Command::City(CityOrder::QueueProduction {
            city: home,
            item: logistics,
        }),
    )
    .unwrap();
    let forecast = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .power_forecast(Some((home, order)))
        .unwrap();
    assert!(forecast.cities[0].by_project);
    assert_eq!(forecast.cities[0].temporary, 0);
    assert_eq!(forecast.deliveries.len(), 1);
    assert_eq!(
        (forecast.deliveries[0].city, forecast.deliveries[0].power),
        (near, 3)
    );
    assert_eq!(credit(&mut sim, home, 30000), Some(order));
    let mut state = sim.snapshot();
    economy::power::settle(
        &mut state.world_with_rules(r, &mut c6_sim::SimRuntime::setup()),
        A,
    );
    assert_eq!(state.cities().get(near).unwrap().temporary_power(), 3);
    assert_eq!(state.players().get(A).unwrap().power_fuel, forecast.fuel);
}
