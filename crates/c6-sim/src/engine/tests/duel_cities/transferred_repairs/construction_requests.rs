use super::*;
use crate::state::ConstructionRequest as Request;
use crate::{CityOrder, Command, UnitOrder};
use c6_core::{DistrictKind, UnitKind, WonderKind};
use c6_core::{ResourceKind, UnitId};
use c6_rules::{Feature, Terrain};

fn checkpoint(s: &GameState) -> Simulator {
    let mut s = reload(s);
    let mut context = crate::SimRuntime::setup();
    visibility::refresh_all(&mut s.world_with_rules(stock_rules(), &mut context));
    Simulator::from_snapshot(s).with_runtime_verification(true)
}

fn fixture(owner: PlayerId) -> (Simulator, CityId, [PlotId; 3]) {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, owner);
    let c = s.cities().get(id).unwrap();
    let sites: Vec<_> = s
        .board()
        .geometry()
        .city_plots(c.plot)
        .filter(|&q| {
            q != c.plot
                && c.territory.contains(&q)
                && s.board().natural_wonder(q).is_none()
                && !s.units().iter().any(|(_, u)| u.plot == q)
        })
        .collect();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(owner);
    w.player_mut(owner)
        .unwrap()
        .techs
        .insert(r.wonder(WonderKind::Pyramids).prereq_tech.unwrap().index());
    for &q in &sites {
        w.set_terrain(q, Terrain::Desert, false);
        w.set_feature(q, Feature::None);
        w.set_resource(q, ResourceKind::NONE);
    }
    (checkpoint(w.state()), id, [sites[0], sites[1], sites[2]])
}

fn request(city: CityId, plot: Option<PlotId>, append: bool) -> Command {
    Command::City(CityOrder::Construct {
        city,
        request: Request::Wonder {
            kind: WonderKind::Pyramids,
            plot,
        },
        append,
    })
}
fn set(city: CityId, item: ProductionItem) -> Command {
    Command::City(CityOrder::SetProduction { city, item })
}
fn builder(w: &mut WorldMut<'_>, plot: PlotId) -> UnitId {
    spawn_unit(w, CHINA, UnitKind::Builder, plot, None)
}
fn front(sim: &Simulator, city: CityId) -> ProductionOrder {
    sim.state().cities().get(city).unwrap().queue[0]
}

#[test]
fn automatic_location_rechecks_the_ring_and_skips_tiles_requiring_clearing() {
    let (mut sim, city, [a, b, c]) = fixture(ROME);
    sim.execute(ROME, set(city, Unit(UnitKind::Scout))).unwrap();
    sim.execute(ROME, request(city, None, true)).unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    assert!(w.state().board().wonder_sites().is_empty());
    w.set_terrain(a, Terrain::Grassland, false);
    w.set_resource(b, ResourceKind::Wheat);
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Pottery.index());
    let mut sim = checkpoint(w.state());
    sim.execute(
        ROME,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    assert_eq!(
        front(&sim, city).item,
        Wonder {
            kind: WonderKind::Pyramids,
            plot: c
        }
    );
    assert_eq!(sim.state().board().resource(b), Some(ResourceKind::Wheat));
}

#[test]
fn invalidated_explicit_tail_drops_without_consuming_overflow_or_moving_the_site() {
    let (mut sim, city, [a, b, _]) = fixture(ROME);
    let item = Wonder {
        kind: WonderKind::Pyramids,
        plot: a,
    };
    sim.execute(ROME, set(city, item)).unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    invest(&mut w, city, 1234);
    let mut sim = checkpoint(w.state());
    sim.execute(ROME, set(city, Unit(UnitKind::Scout))).unwrap();
    sim.execute(ROME, request(city, Some(b), true)).unwrap();
    sim.execute(
        ROME,
        Command::City(CityOrder::QueueProduction {
            city,
            item: Unit(UnitKind::Builder),
        }),
    )
    .unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.set_terrain(b, Terrain::Grassland, false);
    let cost = price(w.state(), city, Unit(UnitKind::Scout));
    assert_eq!(
        invest(&mut w, city, cost + 643),
        Some(Unit(UnitKind::Scout))
    );
    let mut sim = checkpoint(w.state());
    assert_eq!(front(&sim, city).item, Unit(UnitKind::Builder));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.production_overflow, 643);
    assert_eq!(c.suspended[0].progress, 1234);
    assert!(c.construction_requests.is_empty());
    sim.execute(ROME, request(city, None, false)).unwrap();
    assert_eq!(front(&sim, city).item, item);
    assert_eq!(front(&sim, city).progress, 1234);
}

#[test]
fn qin_builder_follows_invested_marker_even_when_the_order_names_another_tile() {
    let (mut sim, city, [a, b, _]) = fixture(CHINA);
    let item = Wonder {
        kind: WonderKind::Pyramids,
        plot: a,
    };
    sim.execute(CHINA, set(city, item)).unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    invest(&mut w, city, 101);
    let [u, v] = [a, b].map(|q| builder(&mut w, q));
    w.set_resource(a, ResourceKind::Wheat);
    let mut sim = checkpoint(w.state());
    sim.execute(CHINA, set(city, Unit(UnitKind::Scout)))
        .unwrap();
    let charge = |unit| Command::Unit(UnitOrder::WonderProduction { unit });
    assert!(sim.validate(CHINA, &charge(u)).is_err());
    assert!(sim.validate(CHINA, &request(city, Some(a), false)).is_err());
    sim.execute(CHINA, request(city, Some(b), false)).unwrap();
    assert_eq!(front(&sim, city).item, item);
    assert!(sim.state().board().wonder_site(b).is_none());
    assert!(sim.validate(CHINA, &charge(v)).is_err());
    sim.execute(CHINA, charge(u)).unwrap();
    assert_eq!(front(&sim, city).progress, 3401);
    let mut w = sim.world_mut();
    assert_eq!(invest(&mut w, city, 18599), Some(item));
    assert_eq!(w.state().board().wonder(a), Some(WonderKind::Pyramids));
    assert!(!w.state().board().has_structure(b));
}

#[test]
fn blast_cleared_repair_reserves_a_second_marker_but_only_restores_original_building() {
    let (mut sim, city, [a, b, _]) = fixture(CHINA);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let item = Wonder {
        kind: WonderKind::Pyramids,
        plot: a,
    };
    economy::complete_item(&mut w, city, item);
    economy::wonders::set_damage(&mut w, a, true);
    let u = builder(&mut w, b);
    let mut sim = checkpoint(w.state());
    sim.execute(CHINA, request(city, Some(b), false)).unwrap();
    assert_eq!(
        sim.state().board().wonder_repair_plot(WonderKind::Pyramids),
        Some(b)
    );
    // Both markers satisfy IsWonderComplete, which blocks Qin's command.
    assert!(
        sim.validate(
            CHINA,
            &Command::Unit(UnitOrder::WonderProduction { unit: u })
        )
        .is_err()
    );
    assert_eq!(front(&sim, city).progress, 0);
    let mut w = sim.world_mut();
    let rng = w.state().rng().gameplay;
    assert_eq!(invest(&mut w, city, 22000), Some(item));
    assert_eq!(w.state().rng().gameplay, rng);
    assert_eq!(
        w.state().board().operating_wonder(a),
        Some(WonderKind::Pyramids)
    );
    assert!(w.state().board().wonder(b).is_none());
    assert!(w.state().board().wonder_site(b).is_some());
    assert_eq!(
        w.state().board().wonder_repair_plot(WonderKind::Pyramids),
        None
    );
}

#[test]
fn neighborhood_loss_clears_type_progress_but_leaves_a_commissioned_market_elsewhere() {
    let r = stock_rules();
    let k = r.buildings.iter().find(|b| b.key == "food_market").unwrap();
    for complete in [false, true] {
        let (mut sim, city, [a, b, _]) = fixture(ROME);
        let mut w = sim.world_mut();
        w.player_mut(ROME)
            .unwrap()
            .techs
            .insert(k.prereq_tech.unwrap().index());
        for plot in [a, b] {
            economy::complete_item(
                &mut w,
                city,
                District {
                    kind: k.district,
                    plot,
                },
            );
        }
        let mut sim = checkpoint(w.state());
        sim.execute(
            ROME,
            Command::City(CityOrder::Construct {
                city,
                request: Request::Building {
                    kind: k.kind,
                    plot: b,
                },
                append: false,
            }),
        )
        .unwrap();
        sim.execute(
            ROME,
            Command::City(CityOrder::QueueProduction {
                city,
                item: Unit(UnitKind::Scout),
            }),
        )
        .unwrap();
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        invest(&mut w, city, if complete { k.cost * 100 } else { 300 });
        let lost = w.state().board().district(a).unwrap();
        economy::district_loss::submerged(&mut w, lost);
        let sim = checkpoint(w.state());
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.building_plot(k.kind), complete.then_some(b));
        assert_eq!(c.has_building(k.kind), complete);
        assert_eq!(c.queue[0].item, Unit(UnitKind::Scout));
        assert!(c.suspended.is_empty() && c.construction_requests.is_empty());
    }
}

#[test]
fn buying_the_other_neighborhood_exclusion_stops_an_invested_front_immediately() {
    let r = stock_rules();
    let k = r.buildings.iter().find(|b| b.key == "food_market").unwrap();
    let other = r.building(k.excludes[0]);
    let (mut sim, city, [a, b, _]) = fixture(ROME);
    let mut w = sim.world_mut();
    let p = w.player_mut(ROME).unwrap();
    p.set_gold(500000);
    p.techs.insert(k.prereq_tech.unwrap().index());
    p.civics.insert(other.prereq_civic.unwrap().index());
    for plot in [a, b] {
        economy::complete_item(
            &mut w,
            city,
            District {
                kind: k.district,
                plot,
            },
        );
    }
    let mut sim = checkpoint(w.state());
    sim.execute(
        ROME,
        Command::City(CityOrder::Construct {
            city,
            request: Request::Building {
                kind: k.kind,
                plot: b,
            },
            append: false,
        }),
    )
    .unwrap();
    sim.execute(
        ROME,
        Command::City(CityOrder::QueueProduction {
            city,
            item: Unit(UnitKind::Scout),
        }),
    )
    .unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    invest(&mut w, city, 4321);
    let mut sim = checkpoint(w.state());
    sim.execute(
        ROME,
        Command::City(CityOrder::PurchaseGold {
            city,
            item: Building(other.kind),
        }),
    )
    .unwrap();
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.building_plot(other.kind), Some(a));
    assert_eq!(c.queue[0].item, Unit(UnitKind::Scout));
    assert_eq!(c.suspended[0].progress, 4321);
    assert!(sim.validate(ROME, &set(city, Building(k.kind))).is_err());
}

#[test]
fn invested_wonder_repair_uses_no_new_marker_after_interruption() {
    let (mut sim, city, [a, b, _]) = fixture(CHINA);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let item = Wonder {
        kind: WonderKind::Pyramids,
        plot: a,
    };
    economy::complete_item(&mut w, city, item);
    economy::wonders::set_damage(&mut w, a, true);
    queue(&mut w, city, item, false);
    invest(&mut w, city, 700);
    queue(&mut w, city, Unit(UnitKind::Scout), false);
    let u = builder(&mut w, b);
    let mut sim = checkpoint(w.state());
    sim.execute(CHINA, request(city, Some(b), false)).unwrap();
    assert_eq!(front(&sim, city).progress, 700);
    assert!(!sim.state().board().has_structure(b));
    assert!(
        sim.validate(
            CHINA,
            &Command::Unit(UnitOrder::WonderProduction { unit: u })
        )
        .is_err()
    );
    let mut w = sim.world_mut();
    assert_eq!(invest(&mut w, city, 21300), Some(item));
    assert_eq!(
        w.state().board().operating_wonder(a),
        Some(WonderKind::Pyramids)
    );
}

#[test]
fn occupied_district_repair_keeps_its_last_credit_before_promoting_the_successor() {
    let r = stock_rules();
    let (mut sim, city, [a, _, _]) = fixture(ROME);
    let mut w = sim.world_mut();
    w.player_mut(ROME).unwrap().techs.insert(
        r.district(DistrictKind::Campus)
            .prereq_tech
            .unwrap()
            .index(),
    );
    economy::complete_item(
        &mut w,
        city,
        District {
            kind: DistrictKind::Campus,
            plot: a,
        },
    );
    let d = w.state().board().district(a).unwrap();
    crate::disasters::pillage_district(&mut w, d);
    queue(&mut w, city, RepairDistrict(d), false);
    queue(&mut w, city, Unit(UnitKind::Scout), true);
    w.set_war(ROME, CHINA, true);
    let invader = spawn_unit(&mut w, CHINA, UnitKind::Warrior, a, None);
    assert_eq!(invest(&mut w, city, 123), None);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.queue[0].item, Unit(UnitKind::Scout));
    assert_eq!(c.queue[0].progress, 0);
    assert_eq!(
        w.state().districts().get(d).unwrap().suspended_progress,
        123
    );
    assert!(economy::can_produce(r, w.state(), city, RepairDistrict(d)).is_err());
    w.remove_unit(invader);
    queue(&mut w, city, RepairDistrict(d), false);
    assert_eq!(w.state().cities().get(city).unwrap().queue[0].progress, 123);
}

#[test]
fn transferred_wonder_repair_keeps_the_credit_and_never_starts_the_proposed_marker() {
    let r = stock_rules();
    let (mut sim, city, [a, b, _]) = fixture(ROME);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let item = Wonder {
        kind: WonderKind::Pyramids,
        plot: a,
    };
    economy::complete_item(&mut w, city, item);
    economy::wonders::set_damage(&mut w, a, true);
    w.set_war(ROME, CHINA, true);
    capture(&mut w, city, CHINA);
    w.player_mut(CHINA)
        .unwrap()
        .techs
        .insert(r.wonder(WonderKind::Pyramids).prereq_tech.unwrap().index());
    assert!(w.state().board().wonder_repair_credit(WonderKind::Pyramids));
    let request = Request::Wonder {
        kind: WonderKind::Pyramids,
        plot: Some(b),
    };
    let target = economy::construction_target(r, w.state(), city, request).unwrap();
    assert_eq!(target, item);
    let cost = price(w.state(), city, target);
    economy::queue::place_request(
        &mut w,
        city,
        ProductionOrder {
            item: target,
            cost,
            progress: 0,
            fraction: 0,
        },
        false,
        Some(request),
    );
    assert_eq!(cost, 5500);
    assert!(!w.state().board().has_structure(b));
    assert_eq!(invest(&mut w, city, cost), Some(item));
    assert_eq!(
        w.state().board().operating_wonder(a),
        Some(WonderKind::Pyramids)
    );
}

mod reconstruction;
