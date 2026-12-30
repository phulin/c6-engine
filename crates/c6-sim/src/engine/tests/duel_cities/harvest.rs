//! Seed-one Duel. Stage terrain and progress, then use player orders.
use super::*;
use crate::{
    BuilderAction::{self, *},
    CityOrder, Command, GameEvent, UnitOrder,
};
use c6_core::{ImprovementKind, PolicyKind, TechKind, UnitKind, WonderKind};
use c6_core::{PlotId, ResourceKind, UnitId};
use c6_rules::{Feature, GovernorKind, Terrain};

fn ring(s: &GameState, city: CityId) -> Vec<PlotId> {
    let c = s.cities().get(city).unwrap();
    let b = s.board();
    c.territory
        .iter()
        .copied()
        .filter(|&p| {
            p != c.plot
                && b.is_passable_land(p)
                && b.natural_wonder(p).is_none()
                && !s.units().iter().any(|(_, u)| u.plot == p)
        })
        .collect()
}

fn load(s: &GameState) -> Simulator {
    let saved = serde_json::to_vec(s).unwrap();
    let state = serde_json::from_slice(&saved).unwrap();
    assert_eq!(s, &state);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

fn act(unit: UnitId, action: BuilderAction) -> Command {
    Command::Unit(UnitOrder::BuilderAction {
        builder: unit,
        action,
    })
}

fn magnus(w: &mut WorldMut<'_>, city: CityId) {
    let g = GovernorKind::Magnus;
    w.edit_governors(ROME, |gov, posts| {
        gov.earned[g as usize] = 1;
        posts[g as usize] = city;
        gov.sites.push((g, city, 5));
    });
}

#[test]
fn pyramids_pay_the_last_charge_worker_before_the_charge_is_spent() {
    for action in [RemoveFeature, HarvestResource] {
        let mut state = duel();
        let city = capital(&state, CHINA);
        let plots = ring(&state, city);
        let (plot, site) = (plots[0], plots[1]);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_active_player(CHINA);
        w.set_terrain(plot, Terrain::Desert, false);
        w.set_feature(plot, Feature::None);
        w.set_resource(plot, ResourceKind::NONE);
        w.set_terrain(site, Terrain::Tundra, false);
        w.set_feature(site, Feature::Woods);
        w.set_resource(site, ResourceKind::Deer);
        let builder = spawn_unit(&mut w, CHINA, UnitKind::Builder, site, None);
        assert_eq!(w.state().units().get(builder).unwrap().charges, 4);
        w.edit_unit(builder, |u| u.charges = 1);
        for tech in [
            TechKind::Mining,
            TechKind::AnimalHusbandry,
            TechKind::Masonry,
        ] {
            w.player_mut(CHINA).unwrap().techs.insert(tech.index());
        }
        let mut sim = load(w.state());
        let item = ProductionItem::Wonder {
            kind: WonderKind::Pyramids,
            plot,
        };
        sim.execute(
            CHINA,
            Command::City(CityOrder::SetProduction { city, item }),
        )
        .unwrap();
        sim.execute(
            CHINA,
            Command::City(CityOrder::QueueProduction {
                city,
                item: ProductionItem::Unit(UnitKind::Scout),
            }),
        )
        .unwrap();
        let mut state = sim.snapshot();
        state.world_mut(&mut context).edit_city(city, |c| {
            c.queue[0].progress = c.queue[0].cost - 1000;
            c.queue[0].fraction = 25;
            c.production_overflow = 400;
        });
        let mut sim = load(&state);
        let report = sim.execute(CHINA, act(builder, action)).unwrap();
        assert!(
            report
                .events
                .contains(&GameEvent::ProductionCompleted { city, item })
        );
        let index = report
            .events
            .iter()
            .position(|event| matches!(event, GameEvent::ProductionCompleted { .. }))
            .unwrap();
        assert!(
            matches!(report.events[..index].last(), Some(GameEvent::Builder(row)) if row.unit == builder)
        );
        let changes: Vec<_> = report
            .events
            .iter()
            .filter_map(|event| match event {
                GameEvent::Builder(row) if row.unit == builder => Some(row.change),
                _ => None,
            })
            .collect();
        use crate::state::reports::BuilderChange::{self, Charges};
        assert_eq!(
            changes,
            [
                if action == RemoveFeature {
                    BuilderChange::RemoveFeature { plot: site }
                } else {
                    BuilderChange::HarvestResource { plot: site }
                },
                Charges {
                    previous: 1,
                    remaining: 2
                },
                Charges {
                    previous: 2,
                    remaining: 1
                }
            ]
        );
        let s = sim.state();
        assert_eq!(s.wonder_city(WonderKind::Pyramids), Some(city));
        let old = s.units().get(builder).unwrap();
        assert_eq!(old.charges, 1);
        assert!(old.movement.is_zero() && old.acted_this_turn);
        assert!(
            s.units()
                .iter()
                .any(|(_, u)| u.owner == CHINA && u.kind == UnitKind::Builder && u.charges == 5)
        );
        assert_eq!(
            s.board().feature(site) == Feature::Woods,
            action == HarvestResource
        );
        assert_eq!(
            s.board().resource(site) == Some(ResourceKind::Deer),
            action == RemoveFeature
        );
        let c = s.cities().get(city).unwrap();
        // Three techs, 3% progress. The 25 production credit alone
        // can overflow. The existing four production cannot do so twice.
        assert_eq!((c.production_overflow, c.overflow_fraction), (1500, 25));
        assert_eq!(c.active_order().unwrap().progress, 0);
    }
}

#[test]
fn legion_chop_uses_magnus_then_agoge_and_replays_through_activation() {
    let r = stock_rules();
    let mut state = duel();
    let city = capital(&state, ROME);
    let site = ring(&state, city)[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let legion = r
        .leader(Some(Leader::Trajan))
        .unwrap()
        .unit(UnitKind::Swordsman);
    let unit = spawn_unit(&mut w, ROME, legion, site, None);
    w.set_terrain(site, Terrain::Tundra, false);
    w.set_feature(site, Feature::Woods);
    w.set_resource(site, ResourceKind::Deer);
    magnus(&mut w, city);
    let p = w.player_mut(ROME).unwrap();
    p.techs.insert(TechKind::Mining.index());
    p.techs.insert(TechKind::AnimalHusbandry.index());
    p.civics.insert(c6_core::CivicKind::Craftsmanship.index());
    p.active_policies_mut()
        .extend([PolicyKind::Agoge, PolicyKind::GodKing]);
    p.set_current_tech(Some(TechKind::Pottery));
    let mut sim = load(&state);
    let item = ProductionItem::Unit(UnitKind::Warrior);
    sim.execute(ROME, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    sim.execute(
        ROME,
        Command::City(CityOrder::QueueProduction {
            city,
            item: ProductionItem::Unit(UnitKind::Scout),
        }),
    )
    .unwrap();
    assert!(sim.validate(ROME, &act(unit, HarvestResource)).is_err());
    assert!(sim.validate(ROME, &act(unit, PlantForest)).is_err());
    let before = sim.state().cities().get(city).unwrap().worked_plots.clone();
    let plan = economy::actions::prepare_builder_action(r, sim.state(), ROME, unit, RemoveFeature)
        .unwrap();
    assert_eq!(plan.yields.production, 3400);
    let mut resumed = load(sim.state());
    let cmd = act(unit, RemoveFeature);
    let events = sim.execute(ROME, cmd.clone()).unwrap().events;
    assert_eq!(resumed.execute(ROME, cmd).unwrap().events, events);
    assert_eq!(sim.state(), resumed.state());
    // 34 * 1.5 completes the 40-cost warrior. No bonus production carries.
    assert!(events.contains(&GameEvent::ProductionCompleted { city, item }));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.worked_plots, before);
    assert_eq!(c.production_overflow, 0);
    assert_eq!(c.active_order().unwrap().progress, 0);
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.charges, 0);
    assert!(u.movement.is_zero());
    assert_eq!(sim.state().board().resource(site), Some(ResourceKind::Deer));
    let mut resumed = load(sim.state());
    assert_eq!(
        sim.execute(ROME, Command::EndTurn).unwrap().events,
        resumed.execute(ROME, Command::EndTurn).unwrap().events
    );
    assert_eq!(sim.state(), resumed.state());
    assert_eq!(sim.state().active_player(), CHINA);
}

#[test]
fn swapped_rainforest_rewards_its_new_owner_and_only_assigns_the_new_worker() {
    let r = stock_rules();
    let mut state = duel();
    let first = capital(&state, ROME);
    let home = state.cities().get(first).unwrap().plot;
    let b = state.board();
    let g = b.geometry();
    let clear = |p| {
        b.owner(p).is_none()
            && b.is_passable_land(p)
            && b.natural_wonder(p).is_none()
            && !b.has_camp(p)
            && !b.has_goody(p)
            && !state.units().iter().any(|(_, u)| u.plot == p)
    };
    let (outpost, plot) = g
        .neighborhood(home, 4)
        .filter(|&p| {
            g.distance(home, p) == 4
                && clear(p)
                && state
                    .cities()
                    .iter()
                    .all(|(_, c)| g.distance(c.plot, p) >= 4)
        })
        .find_map(|p| {
            g.neighborhood(home, 2)
                .find(|&q| clear(q) && g.distance(p, q) == 2)
                .map(|q| (p, q))
        })
        .unwrap();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let settler = spawn_unit(&mut w, ROME, UnitKind::Settler, outpost, None);
    lifecycle::can_found_city(r, w.state(), ROME, settler).unwrap();
    let city = lifecycle::apply_found_city(&mut w, ROME, settler, outpost, String::new());
    w.claim_plot_for_city(first, plot);
    w.set_terrain(plot, Terrain::Grassland, false);
    w.set_feature(plot, Feature::Rainforest);
    w.set_resource(plot, ResourceKind::NONE);
    let builder = spawn_unit(&mut w, ROME, UnitKind::Builder, plot, None);
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::BronzeWorking.index());
    magnus(&mut w, city);
    let mut sim = load(w.state());
    let preview = |s: &GameState| {
        economy::actions::prepare_builder_action(r, s, ROME, builder, RemoveFeature).unwrap()
    };
    assert_eq!(preview(sim.state()).yields.food, 1000);
    sim.execute(ROME, Command::City(CityOrder::SwapTileOwner { city, plot }))
        .unwrap();
    let plan = preview(sim.state());
    assert_eq!(plan.city, city);
    assert_eq!((plan.yields.food, plan.yields.production), (1500, 1500));
    // The existing citizen keeps a low-yield assignment through growth.
    let mut s = sim.snapshot();
    let poor = ring(&s, city)[0];
    let mut w = s.world_mut(&mut context);
    w.set_terrain(poor, Terrain::Tundra, false);
    w.set_feature(poor, Feature::None);
    w.set_resource(poor, ResourceKind::NONE);
    w.edit_city(city, |c| {
        c.worked_plots = vec![poor];
        c.food_stored = 100;
    });
    let mut sim = load(&s);
    sim.execute(ROME, act(builder, RemoveFeature)).unwrap();
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(
        (c.population, c.food_stored, c.production_overflow),
        (2, 100, 1500)
    );
    assert_eq!(c.worked_plots.len(), 2);
    assert!(c.worked_plots.contains(&poor));
    let source = sim.state().cities().get(first).unwrap();
    assert_eq!(
        (
            source.population,
            source.food_stored,
            source.production_overflow
        ),
        (1, 0, 0)
    );
    assert!(!source.territory.contains(&plot));
}

#[test]
fn camp_creation_reallocates_but_maintenance_preserves_jobs_and_charges() {
    let r = stock_rules();
    let mut state = duel();
    let city = capital(&state, ROME);
    let sites = ring(&state, city);
    let (plot, poor) = (sites[0], sites[1]);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::AnimalHusbandry.index());
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::Mining.index());
    w.set_terrain(poor, Terrain::Tundra, false);
    w.set_feature(poor, Feature::None);
    w.set_resource(poor, ResourceKind::NONE);
    w.set_terrain(plot, Terrain::Grassland, true);
    w.set_resource(plot, ResourceKind::Deer);
    w.set_feature(plot, Feature::Woods);
    w.edit_city(city, |c| c.worked_plots = vec![poor]);
    let builder = spawn_unit(&mut w, ROME, UnitKind::Builder, plot, None);
    let mut sim = load(w.state());
    let before = economy::plot_yields(r, sim.state(), plot, Some(ROME));
    let result = sim
        .execute(
            ROME,
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: ImprovementKind::Camp,
            }),
        )
        .unwrap();
    use crate::state::reports::{BuilderChange, BuilderReport};
    let event = |change| {
        GameEvent::Builder(BuilderReport {
            player: ROME,
            unit: builder,
            change,
        })
    };
    let start = result
        .events
        .iter()
        .position(|e| {
            *e == event(BuilderChange::Improved {
                plot,
                improvement: ImprovementKind::Camp,
            })
        })
        .unwrap();
    let end = result
        .events
        .iter()
        .position(|e| {
            *e == event(BuilderChange::Charges {
                previous: 3,
                remaining: 2,
            })
        })
        .unwrap();
    assert!(
        result.events[start + 1..end]
            .iter()
            .any(|e| matches!(e,GameEvent::CityPlot(row) if row.plot==plot))
    );
    assert_eq!(sim.state().cities().get(city).unwrap().worked_plots, [plot]);
    assert_eq!(
        economy::plot_yields(r, sim.state(), plot, Some(ROME)),
        before + r.improvement(ImprovementKind::Camp).yields
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.edit_unit(builder, |u| {
        u.movement = u.movement_start;
        u.acted_this_turn = false;
    });
    w.edit_city(city, |c| c.worked_plots = vec![poor]);
    w.set_improvement_pillaged(plot, true);
    for action in [RepairImprovement, RemoveImprovement] {
        let mut sim = load(&s);
        for blocked in [HarvestResource, RemoveFeature] {
            assert!(sim.execute(ROME, act(builder, blocked)).is_err());
        }
        assert_eq!(sim.state(), &s);
        let result = sim.execute(ROME, act(builder, action)).unwrap();
        assert!(
            result
                .events
                .iter()
                .all(|e| !matches!(e, GameEvent::Builder(_)))
        );
        let unit = sim.state().units().get(builder).unwrap();
        assert_eq!(unit.charges, 2);
        assert!(unit.movement.is_zero());
        let b = sim.state().board();
        assert_eq!(b.feature(plot), Feature::Woods);
        assert_eq!(b.resource(plot), Some(ResourceKind::Deer));
        assert_eq!(
            b.improvement(plot),
            (action == RepairImprovement).then_some(ImprovementKind::Camp)
        );
        assert!(!b.is_improvement_pillaged(plot));
        assert_eq!(sim.state().cities().get(city).unwrap().worked_plots, [poor]);
    }
}

#[test]
fn planting_waits_for_roman_activation_to_move_workers_and_second_growth_pays_nothing() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let sites = ring(&s, city);
    let (plot, poor) = (sites[0], sites[1]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for (p, t, hills) in [
        (plot, Terrain::Grassland, true),
        (poor, Terrain::Tundra, false),
    ] {
        w.set_terrain(p, t, hills);
        w.set_resource(p, ResourceKind::NONE);
        w.set_feature(p, Feature::None);
    }
    let unit = spawn_unit(&mut w, ROME, UnitKind::Builder, plot, None);
    w.edit_unit(unit, |u| u.charges = 2);
    w.edit_city(city, |c| c.worked_plots = vec![poor]);
    w.player_mut(ROME)
        .unwrap()
        .civics
        .insert(r.forest_planting.unwrap().index());
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::Mining.index());
    let mut sim = load(w.state());
    for owner in [ROME, CHINA] {
        let city = capital(sim.state(), owner);
        sim.execute(
            owner,
            Command::City(CityOrder::SetProduction {
                city,
                item: ProductionItem::Unit(UnitKind::Scout),
            }),
        )
        .unwrap();
        sim.execute(
            owner,
            Command::Progression(crate::ProgressionOrder::ChooseTech {
                tech: TechKind::Pottery,
            }),
        )
        .unwrap();
        if owner == ROME {
            sim.execute(owner, act(unit, PlantForest)).unwrap();
            assert_eq!(sim.state().cities().get(city).unwrap().worked_plots, [poor]);
        }
        sim.execute(owner, Command::EndTurn).unwrap();
    }
    let mut restored = load(sim.state());
    for _ in 2..sim.state().players().len() {
        let actor = sim.state().active_player();
        assert_ne!(actor, ROME);
        assert_eq!(
            sim.execute(actor, Command::EndTurn).unwrap().events,
            restored.execute(actor, Command::EndTurn).unwrap().events
        );
    }
    assert_eq!(sim.state(), restored.state());
    assert_eq!(sim.state().active_player(), ROME);
    let c = sim.state().cities().get(city).unwrap();
    assert!(!c.worked_plots.contains(&poor));
    let queue = c.queue.clone();
    sim.execute(ROME, act(unit, RemoveFeature)).unwrap();
    assert_eq!(sim.state().cities().get(city).unwrap().queue, queue);
    assert!(sim.state().units().get(unit).is_none());
    assert_eq!(sim.state().board().feature(plot), Feature::None);
}
