//! The default Trajan/Qin opening, with individual branches for timing boundaries.
use super::*;
use c6_ai::{HeuristicPolicy, MatchSnapshot, NpcDriver, Policy};
use c6_core::{BuildingKind, DistrictKind, ImprovementKind, TechKind, UnitKind};
use c6_core::{ResourceKind, Rng};
use c6_rules::{GovernorKind::Magnus, GovernorPromotion::Provision, Leader};
use c6_sim::BuilderAction::{HarvestResource, RemoveFeature};
use c6_sim::state::{
    ProductionItem::*,
    income::{CENT, TICK},
};

fn start() -> Simulator {
    Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
}

fn restore(s: &GameState) -> Simulator {
    let bytes = bincode::serialize(s).unwrap();
    let sim = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
    assert_eq!(sim.state(), s);
    sim
}

fn setup(owner: PlayerId, pop: u16) -> (GameState, CityId, Vec<PlotId>) {
    let r = stock_rules();
    let mut s = start().snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let settler = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == owner && u.kind == UnitKind::Settler)
        .unwrap()
        .0;
    let center = lifecycle::can_found_city(r, w.state(), owner, settler).unwrap();
    let city = lifecycle::apply_found_city(&mut w, owner, settler, center, String::new());
    let b = w.state().board();
    let ring: Vec<_> = b
        .geometry()
        .city_plots(center)
        .filter(|&p| {
            p != center
                && b.city_owner(p) == Some(city)
                && b.is_passable_land(p)
                && b.natural_wonder(p).is_none()
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .collect();
    w.edit_city(city, |c| c.population = pop);
    economy::reassign_citizens(&mut w, city);
    (s, city, ring)
}

fn replay(sim: &mut Simulator, actor: PlayerId, cmd: Command) -> Vec<Notice> {
    let mut other = restore(sim.state());
    let events = sim.execute_with_notices(actor, cmd.clone()).unwrap();
    assert_eq!(events, other.execute_with_notices(actor, cmd).unwrap());
    assert_eq!(sim.state(), other.state());
    events
}

#[test]
fn rainforest_completes_settler_then_credits_food_under_the_new_threshold() {
    let item = Unit(UnitKind::Settler);
    for (turns, promoted, paid, credit) in [
        (4, true, true, 1000),
        (5, false, true, 1500),
        (5, true, false, 1500),
    ] {
        let (mut s, city, plots) = setup(A, 2);
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.edit_governors(A, |g, sites| {
            sites[Magnus as usize] = city;
            g.earned[Magnus as usize] = 1 | if promoted { Provision.bit() } else { 0 };
            g.sites.push((Magnus, city, turns));
        });
        let site = plots[0];
        w.set_terrain(site, Terrain::Plains, false);
        w.set_feature(site, Feature::Rainforest);
        w.set_resource(site, ResourceKind::NONE);
        let builder = spawn_at(&mut w, A, UnitKind::Builder, site);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::BronzeWorking.index());
        let mut sim = restore(&s);
        for &p in plots[..2].iter().rev() {
            sim.execute(A, manage(city, p)).unwrap();
        }
        sim.execute(
            A,
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item,
            }),
        )
        .unwrap();
        let mut s = sim.snapshot();
        s.world_mut(&mut context).edit_city(city, |c| {
            c.food_stored = 500;
            c.queue[0].progress = c.queue[0].cost - credit;
        });
        let mut sim = restore(&s);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let reward = view.builder_action_yields(builder, RemoveFeature).unwrap();
        assert_eq!((reward.production, reward.food), (credit, credit));
        let events = replay(
            &mut sim,
            A,
            Command::Unit(UnitOrder::BuilderAction {
                builder,
                action: RemoveFeature,
            }),
        );
        let sizes: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                Notice::CityPopulation(row) if row.city == city => Some(row.population),
                _ => None,
            })
            .collect();
        assert_eq!(sizes, if paid { vec![1, 2] } else { vec![2] });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let c = v.own_city(city).unwrap();
        assert_eq!(
            (c.population, c.food_stored, c.food_fraction),
            (2, 500 + credit - if paid { 1500 } else { 0 }, 0)
        );
        assert_eq!(c.worked_plots.len(), 2);
        assert_eq!(
            c.locked_plots,
            if paid { &plots[1..2] } else { &plots[..2] }
        );
        assert!(v.owned_units().any(|(_, u)| u.kind == UnitKind::Settler));
    }
}

#[test]
fn settler_purchase_retries_idle_workers_before_payment_and_provision_keeps_minimum_size() {
    for (pop, turns) in [(1, 5), (2, 4), (2, 5)] {
        let (mut s, city, plots) = setup(A, pop);
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_treasury(A, 100000, 0);
        w.edit_governors(A, |g, posts| {
            posts[Magnus as usize] = city;
            g.earned[Magnus as usize] = 1 | Provision.bit();
            g.sites.push((Magnus, city, turns));
        });
        let poor = plots[0];
        w.set_terrain(poor, Terrain::Tundra, false);
        w.set_feature(poor, Feature::None);
        w.set_resource(poor, ResourceKind::NONE);
        w.edit_city(city, |c| c.worked_plots = vec![poor]);
        let mut sim = restore(&s);
        let item = Unit(UnitKind::Settler);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let cmd = Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city,
            item,
        });
        if pop == 1 {
            assert!(v.production_cost(city, item).is_none());
            assert!(sim.execute(A, cmd).is_err());
            assert_eq!(sim.state(), &s);
        } else {
            let price = v
                .purchase_cost(city, item, c6_sim::economy::Currency::Gold)
                .unwrap();
            let events = replay(&mut sim, A, cmd);
            let sizes: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    Notice::CityPopulation(row) if row.city == city => Some(row.population),
                    _ => None,
                })
                .collect();
            assert_eq!(sizes, if turns == 5 { vec![2] } else { vec![2, 1] });
            let v = PlayerView::from_simulator(&sim, A).unwrap();
            let c = v.own_city(city).unwrap();
            assert_eq!(c.population, if turns == 5 { 2 } else { 1 });
            // The zero modifier fills the idle job even with Provision.
            // Payment then forces a full reassignment of the remaining citizen.
            assert_eq!(c.worked_plots.len(), usize::from(c.population));
            assert_eq!(c.worked_plots.contains(&poor), turns == 5);
            assert_eq!(v.player().gold, 100000 - price);
        }
    }
}

#[test]
fn exhausted_food_plot_stays_locked_until_a_full_assignment_pass() {
    let (mut s, city, plots) = setup(A, 1);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let p = plots[0];
    w.set_terrain(p, Terrain::Desert, false);
    w.set_resource(p, ResourceKind::Wheat);
    w.set_feature(p, Feature::None);
    w.player_mut(A)
        .unwrap()
        .techs
        .insert(TechKind::Pottery.index());
    let builder = spawn_at(&mut w, A, UnitKind::Builder, p);
    let mut sim = restore(&s);
    sim.execute(A, manage(city, p)).unwrap();
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let credit = v
        .builder_action_yields(builder, HarvestResource)
        .unwrap()
        .food;
    replay(
        &mut sim,
        A,
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: HarvestResource,
        }),
    );
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!((c.population, c.food_stored), (2, credit - 1500));
    assert_eq!(c.locked_plots, [p]);
    assert!(c.worked_plots.contains(&p));
    assert_eq!(c.worked_plots.len(), 2);
    sim.execute(A, focus(city, Focus::Food)).unwrap();
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.locked_plots.is_empty() && !c.worked_plots.contains(&p));
}

#[test]
fn qin_specialist_starvation_charges_the_full_deficit_only_below_zero() {
    let (mut s, city, plots) = setup(B, 3);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let p = plots[0];
    economy::complete_item(
        &mut w,
        city,
        District {
            kind: DistrictKind::Campus,
            plot: p,
        },
    );
    for k in [
        BuildingKind::Library,
        BuildingKind::University,
        BuildingKind::ResearchLab,
    ] {
        w.add_city_building(city, k);
    }
    w.set_active_player(B);
    let mut sim = restore(&s);
    for n in 1..=3 {
        assert_eq!(
            c6_sim::economy::citizens::next_lock(sim.rules(), sim.state(), B, city, p),
            Some(n)
        );
        sim.execute(B, manage(city, p)).unwrap();
    }
    let v = PlayerView::from_simulator(&sim, B).unwrap();
    let loss = -v
        .own_city(city)
        .and_then(|_| c6_sim::economy::growth_forecast(sim.rules(), sim.state(), city))
        .unwrap()
        .change_q8;
    assert!(loss > 0);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .own_city(city)
            .and_then(|_| c6_sim::economy::growth_forecast(sim.rules(), sim.state(), city))
            .is_none()
    );
    for delta in [-1, 0, 1] {
        let mut s = sim.snapshot();
        let mut w = s.world_mut(&mut context);
        w.set_active_player(A);
        let food = (loss + delta) * TICK;
        w.edit_city(city, |c| {
            c.food_stored = (food / CENT) as i32;
            c.food_fraction = (food % CENT) as u8;
            c.loyalty = 25;
        });
        let mut test = restore(&s);
        let view = PlayerView::from_simulator(&test, B).unwrap();
        let f = view
            .own_city(city)
            .and_then(|_| c6_sim::economy::growth_forecast(test.rules(), test.state(), city))
            .unwrap();
        assert_eq!(f.surplus_q8, -loss);
        assert_eq!(f.change_q8, -loss);
        assert_eq!(f.turns_until_growth, None);
        // Fixed-point division erases the extra tick for a loss above one.
        assert_eq!(f.turns_until_starvation, Some(1));
        let events = replay(&mut test, A, Command::EndTurn);
        assert!(!events.iter().any(|e| matches!(e, Notice::CityGrowth(_))));
        let c = test.state().cities().get(city).unwrap();
        let owner = PlayerView::from_simulator(&test, B).unwrap();
        assert_eq!(
            owner.own_city(city).unwrap().growth_notices.starvation,
            Some(test.state().turn())
        );
        assert!(
            PlayerView::from_simulator(&test, A)
                .unwrap()
                .own_city(city)
                .is_none()
        );
        let pop = if delta < 0 { 2 } else { 3 };
        assert_eq!(c.population, pop);
        assert_eq!(c.locked_plots, vec![p; pop as usize]);
        assert_eq!(c.worked_plots, c.locked_plots);
        let expected = if delta < 0 {
            2400 * CENT - loss * TICK
        } else {
            delta * TICK
        };
        assert_eq!(
            i64::from(c.food_stored) * CENT + i64::from(c.food_fraction),
            expected
        );
    }
}

#[test]
fn district_entertainment_and_half_housing_change_rates_only_while_operating() {
    let r = stock_rules();
    for key in [
        "dam",
        "entertainment_complex",
        "water_entertainment_complex",
    ] {
        let (mut s, city, plots) = setup(A, 5);
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let housing = |s: &GameState| economy::city_housing(r, s, city);
        let net = |s: &GameState| economy::city_net_amenities(r, s, city);
        let h = housing(w.state());
        assert_eq!(net(w.state()), -1);
        w.set_improvement(plots[0], ImprovementKind::Farm);
        assert_eq!(housing(w.state()), h);
        w.set_improvement(plots[1], ImprovementKind::Pasture);
        assert_eq!(housing(w.state()), h + 1);
        w.set_improvement_pillaged(plots[0], true);
        assert_eq!(housing(w.state()), h);
        let kind = r.districts.iter().find(|d| d.key == key).unwrap().kind;
        let plot = plots[2];
        economy::complete_item(&mut w, city, District { kind, plot });
        let id = w.state().board().district(plot).unwrap();
        assert_eq!(net(w.state()), 0, "{key}");
        assert_eq!(housing(w.state()), h + if key == "dam" { 3 } else { 0 });
        w.edit_district(id, |d| d.pillaged = true);
        assert_eq!((net(w.state()), housing(w.state())), (-1, h));
        economy::complete_item(&mut w, city, RepairDistrict(id));
        assert_eq!(net(w.state()), 0);
    }
}

fn direct(v: &PlayerView<'_>, rng: &mut Rng) -> Command {
    let city = v.player().capital;
    let Some(c) = v.own_city(city) else {
        let settler = v
            .owned_units()
            .find(|(u, _)| v.can_found_city(*u))
            .unwrap()
            .0;
        return Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        });
    };
    if c.citizen_focus != Focus::Food {
        return focus(city, Focus::Food);
    }
    if c.population == 1 && c.locked_plots.is_empty() && v.turn() < 5 {
        return manage(city, c.worked_plots[0]);
    }
    if c.population > 1 && !c.locked_plots.is_empty() {
        return manage(city, c.locked_plots[0]);
    }
    match v.iter_obligations().next() {
        Some(Obligation::ChooseTech)
            if v.iter_available_techs()
                .collect::<Vec<_>>()
                .contains(&TechKind::Pottery) =>
        {
            Command::Progression(ProgressionOrder::ChooseTech {
                tech: TechKind::Pottery,
            })
        }
        Some(Obligation::ChooseProduction(city)) => {
            let trained = v.owned_units().any(|(_, u)| u.kind == UnitKind::Settler);
            let item = [
                Building(BuildingKind::Granary),
                Unit(UnitKind::Settler),
                Building(BuildingKind::Monument),
                Unit(UnitKind::Warrior),
            ]
            .into_iter()
            .find(|&x| {
                !(trained && x == Unit(UnitKind::Settler)) && v.production_cost(city, x).is_some()
            })
            .unwrap();
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item,
            })
        }
        Some(_) => HeuristicPolicy::new().choose_command(v, rng),
        None => Command::EndTurn,
    }
}

#[test]
fn command_only_duel_feeds_both_capitals_through_granaries_settlers_and_expansion() {
    let mut sim = start();
    let mut rng = sim.state().rng().policy;
    let mut npc = NpcDriver::new();
    let mut checks = [0; 2];
    let mut growths = [0; 2];
    let mut expansions = [0; 2];
    let mut trained = [0; 2];
    let mut settler_completed = [false; 2];
    let mut checkpoint = 0;
    let mut previous: [Option<(u16, i64, i64, u16, Option<u32>)>; 2] = [None; 2];
    for _ in 0..5000 {
        let actor = sim.state().active_player();
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let k = actor.index();
        if v.turn() >= 55 {
            break;
        }
        let decision = if v.player().kind == PlayerKind::Major {
            let city = v.player().capital;
            if let Some(c) = v.own_city(city) {
                let rate = v
                    .own_city(city)
                    .and_then(|_| c6_sim::economy::growth_forecast(sim.rules(), sim.state(), city))
                    .unwrap();
                let stored = i64::from(c.food_stored) * CENT + i64::from(c.food_fraction);
                if let Some((pop, bank, change, borders, eta)) = previous[k].take() {
                    assert_eq!(c.worked_plots.len(), usize::from(c.population));
                    assert!(c.locked_plots.iter().all(|p| c.worked_plots.contains(p)));
                    if c.culture_border_count > borders {
                        expansions[k] += 1;
                        assert!(eta.is_some());
                    }
                    if c.population > pop {
                        growths[k] += 1;
                        assert_eq!(c.population, pop + 1);
                    }
                    if c.population == pop && rate.change_q8 == change && change >= 0 {
                        // A settler can consume a citizen before growth restores
                        // the starting population in the same activation.
                        let spent = if settler_completed[k] {
                            i64::from(economy::food_threshold_hundredths(pop - 1)) * CENT
                        } else {
                            0
                        };
                        assert_eq!(
                            stored,
                            bank + change * TICK - spent,
                            "turn {} player {k}",
                            v.turn()
                        );
                        checks[k] += 1;
                    }
                }
            }
            let cmd = direct(&v, &mut rng);
            if cmd == Command::EndTurn {
                settler_completed[k] = false;
                let c = v.own_city(city).unwrap();
                let f = v
                    .own_city(city)
                    .and_then(|_| c6_sim::economy::growth_forecast(sim.rules(), sim.state(), city))
                    .unwrap();
                let stored = i64::from(c.food_stored) * CENT + i64::from(c.food_fraction);
                previous[k] = Some((
                    c.population,
                    stored,
                    f.change_q8,
                    c.culture_border_count,
                    v.own_city(city).and_then(|_| {
                        c6_sim::economy::border_turns(sim.rules(), sim.state(), city)
                    }),
                ));
            }
            cmd.into()
        } else {
            npc.decide(&sim)
        };
        // Growth uses assignments after production, before the city
        // works any new tiles. The displayed rates on either side of
        // that step can agree even when the intervening rate differs.
        let events = sim.trace_decision(actor, decision).unwrap();
        for event in events {
            if let c6_sim::Observation::ProductionCompleted { city, item } = event
                && item == Unit(UnitKind::Settler)
            {
                let owner = sim.state().cities().get(city).unwrap().owner;
                trained[owner.index()] += 1;
                settler_completed[owner.index()] = true;
            }
        }
        if sim.state().turn() >= [10, 25, 45, u32::MAX][checkpoint] {
            let snapshot = MatchSnapshot {
                state: sim.snapshot(),
                npc_ai: npc.state().clone(),
                policy_rng: rng,
            };
            let bytes = bincode::serialize(&snapshot).unwrap();
            let other: MatchSnapshot = bincode::deserialize(&bytes).unwrap();
            assert_eq!(snapshot, other);
            sim = Simulator::from_snapshot(other.state);
            npc = NpcDriver::from_state(other.npc_ai);
            rng = other.policy_rng;
            checkpoint += 1;
        }
    }
    assert_eq!(sim.state().turn(), 55);
    assert_eq!(checkpoint, 3);
    for actor in [A, B] {
        let k = actor.index();
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let c = v.own_city(v.player().capital).unwrap();
        eprintln!(
            "{actor:?} population {} growths {} expansions {} stable forecasts {} settlers {}",
            c.population, growths[k], expansions[k], checks[k], trained[k]
        );
        assert!(c.has_building(BuildingKind::Granary));
        assert!(checks[k] >= 35 && growths[k] >= 2 && expansions[k] >= 2 && trained[k] >= 1);
    }
}

#[test]
fn qin_settler_completes_before_growth_then_the_annexation_reopens_jobs() {
    let (mut s, city, plots) = setup(B, 2);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let c = w.state().cities().get(city).unwrap();
    let home = c.plot;
    let b = w.state().board();
    let next = b
        .geometry()
        .city_plots(home)
        .find(|&p| {
            b.geometry().distance(home, p) == 2
                && b.owner(p).is_none()
                && b.is_passable_land(p)
                && !b.has_goody(p)
                && !b.has_camp(p)
                && b.natural_wonder(p).is_none()
        })
        .unwrap();
    let (first, last) = (plots[0], plots[1]);
    for p in [home, first, last, next] {
        w.set_terrain(p, Terrain::Grassland, false);
        w.set_feature(p, Feature::None);
        w.set_resource(p, ResourceKind::NONE);
    }
    w.set_terrain(first, Terrain::Tundra, false);
    w.set_resource(last, ResourceKind::Cattle);
    w.set_resource(next, ResourceKind::Wheat);
    w.set_feature(next, Feature::Marsh);
    w.edit_city(city, |c| {
        c.food_stored = 1200;
        c.culture_stored = 999;
        c.next_culture_plot = Some(next);
    });
    w.set_active_player(B);
    let mut sim = restore(&s);
    let item = Unit(UnitKind::Settler);
    for cmd in [
        focus(city, Focus::Food),
        manage(city, last),
        manage(city, first),
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    ] {
        sim.execute(B, cmd).unwrap();
    }
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(A);
    w.edit_city(city, |c| c.queue[0].progress = c.queue[0].cost - 100);
    let mut sim = restore(&s);
    let v = PlayerView::from_simulator(&sim, B).unwrap();
    let f = v
        .own_city(city)
        .and_then(|_| c6_sim::economy::growth_forecast(sim.rules(), sim.state(), city))
        .unwrap();
    assert_eq!((f.change_q8, f.turns_until_growth), (512, Some(6)));
    assert_eq!(v.production_turns(city, item), Some(1));
    assert_eq!(
        v.own_city(city).and_then(|_| c6_sim::economy::border_turns(
            sim.rules(),
            sim.state(),
            city
        )),
        Some(1)
    );
    let events = replay(&mut sim, A, Command::EndTurn);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Notice::CityPopulation(_)))
    );
    let v = PlayerView::from_simulator(&sim, B).unwrap();
    let c = v.own_city(city).unwrap();
    // Losing the first lock leaves three surplus food at size one.
    // Exactly 15 food restores size two before the border can grow.
    assert_eq!((c.population, c.food_stored, c.food_fraction), (2, 0, 0));
    assert_eq!(c.locked_plots, [last]);
    assert_eq!(c.culture_border_count, 1);
    assert_eq!(v.visible_owning_city(next), Some(city));
    assert!(c.worked_plots.contains(&next));
}

#[test]
fn resuming_a_campus_rescores_the_open_jobs_without_disturbing_a_lock() {
    let (mut s, city, plots) = setup(A, 2);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(A)
        .unwrap()
        .techs
        .insert(TechKind::Writing.index());
    let (site, locked, rich) = (plots[0], plots[1], plots[2]);
    let c = w.state().cities().get(city).unwrap();
    let poor = c
        .territory
        .iter()
        .copied()
        .find(|&p| {
            p != c.plot && !plots.contains(&p) && w.state().board().natural_wonder(p).is_none()
        })
        .unwrap();
    for p in [site, locked, poor, rich] {
        w.set_terrain(p, Terrain::Grassland, false);
        w.set_resource(p, ResourceKind::NONE);
        w.set_feature(p, Feature::None);
    }
    w.set_terrain(poor, Terrain::Tundra, false);
    let mut sim = restore(&s);
    let item = District {
        kind: DistrictKind::Campus,
        plot: site,
    };
    let build = |item| {
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        })
    };
    for cmd in [
        focus(city, Focus::Food),
        manage(city, locked),
        build(item),
        build(Unit(UnitKind::Scout)),
    ] {
        sim.execute(A, cmd).unwrap();
    }
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_resource(rich, ResourceKind::Cattle);
    w.set_feature(rich, Feature::Marsh);
    w.edit_city(city, |c| c.worked_plots = vec![locked, poor]);
    let mut sim = restore(&s);
    replay(&mut sim, A, build(item));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.locked_plots, [locked]);
    assert_eq!(c.worked_plots, [locked, rich]);
}

#[test]
fn production_priority_can_replace_a_fed_bundle_and_food_focus_recovers_it() {
    let (mut s, city, plots) = setup(A, 2);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = w.state().cities().get(city).unwrap().plot;
    let (lock, food, ore) = (plots[0], plots[1], plots[2]);
    for p in w.state().cities().get(city).unwrap().territory.clone() {
        w.set_resource(p, ResourceKind::NONE);
        w.set_feature(p, Feature::None);
        w.set_terrain(p, Terrain::Desert, false);
    }
    w.set_terrain(home, Terrain::Grassland, false);
    for p in [lock, ore] {
        w.set_terrain(p, Terrain::Desert, true);
    }
    w.set_improvement(ore, ImprovementKind::Mine);
    w.set_terrain(food, Terrain::Grassland, false);
    w.set_resource(food, ResourceKind::Cattle);
    let mut sim = restore(&s);
    sim.execute(A, manage(city, lock)).unwrap();
    for (priority, expected, delta) in [
        (Focus::Production, ore, -512),
        (Focus::Food, food, 128),
        (Focus::Balanced, food, 128),
    ] {
        sim.execute(A, focus(city, priority)).unwrap();
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let c = v.own_city(city).unwrap();
        assert_eq!(c.locked_plots, [lock]);
        assert_eq!(c.worked_plots, [lock, expected]);
        let f = v
            .own_city(city)
            .and_then(|_| c6_sim::economy::growth_forecast(sim.rules(), sim.state(), city))
            .unwrap();
        // Dry Rome has one free housing. Only the positive surplus is halved.
        assert_eq!(v.city_housing(city), Some(3));
        assert_eq!(f.change_q8, delta);
        assert_eq!(f.turns_until_starvation, (delta < 0).then_some(1));
        assert_eq!(f.turns_until_growth, (delta > 0).then_some(48));
    }
}
