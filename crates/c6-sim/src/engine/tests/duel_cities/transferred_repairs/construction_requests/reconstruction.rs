//! Default Duel repairs where the proposed location, progress account,
//! and building location can be three different tiles.
use super::*;
use crate::state::climate::Lowland;
use c6_core::{ResourceKind, UnitKind, WonderKind};

fn flood(sim: &mut Simulator, plot: PlotId) {
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.set_lowland(plot, Lowland::OneMeter);
    climate::coast::apply(&mut w, Lowland::OneMeter.submerge_phase());
    assert!(w.state().board().is_submerged(plot));
    *sim = checkpoint(w.state());
}

fn damaged() -> (Simulator, CityId, [PlotId; 3]) {
    let (mut sim, city, sites) = fixture(ROME);
    let mut w = sim.world_mut();
    w.complete_wonder(WonderKind::Pyramids, city, sites[0]);
    economy::wonders::set_damage(&mut w, sites[0], true);
    (checkpoint(w.state()), city, sites)
}

#[test]
fn two_repairs_have_distinct_markers_and_only_the_current_one_owns_work() {
    let r = stock_rules();
    let (mut sim, city, [a, b, c]) = damaged();
    let item = Wonder {
        kind: WonderKind::Pyramids,
        plot: a,
    };
    let center = sim.state().cities().get(city).unwrap().plot;
    let appeal = |s: &GameState| crate::progression::parks::appeal(r, s, center);
    let base = appeal(sim.state());
    sim.execute(ROME, request(city, Some(b), false)).unwrap();
    assert_eq!(appeal(sim.state()), base + 1);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    assert_eq!(invest(&mut w, city, 22000), Some(item));
    economy::wonders::set_damage(&mut w, a, true);
    let mut sim = checkpoint(w.state());
    sim.execute(ROME, request(city, Some(c), false)).unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    assert_eq!(invest(&mut w, city, 3456), None);
    queue(&mut w, city, Unit(UnitKind::Scout), true);
    let mut sim = checkpoint(w.state());
    for p in [a, b, c] {
        assert_eq!(
            sim.state().completed_wonder_at(p),
            Some(WonderKind::Pyramids)
        );
    }
    let s = sim.state();
    assert_eq!(
        economy::wonder_plots(
            r,
            s,
            s.cities().get(city).unwrap(),
            s.players().get(ROME).unwrap(),
            WonderKind::Pyramids
        )
        .collect::<Vec<_>>(),
        [a]
    );
    flood(&mut sim, b);
    assert_eq!(front(&sim, city).progress, 3456);
    assert_eq!(
        sim.state().board().wonder_repair_plot(WonderKind::Pyramids),
        Some(c)
    );
    flood(&mut sim, c);
    assert_eq!(front(&sim, city).item, Unit(UnitKind::Scout));
    let host = sim.state().cities().get(city).unwrap();
    assert!(host.suspended.is_empty() && host.construction_requests.is_empty());
    assert_eq!(
        sim.state().board().wonder_repair_plot(WonderKind::Pyramids),
        None
    );
    sim.execute(ROME, request(city, None, false)).unwrap();
    assert_eq!(
        (front(&sim, city).item, front(&sim, city).progress),
        (item, 0)
    );
    let mut w = sim.world_mut();
    assert_eq!(invest(&mut w, city, 22000), Some(item));
    assert_eq!(
        w.state().operating_wonder_city(WonderKind::Pyramids),
        Some(city)
    );
}

#[test]
fn secondary_internal_district_extracts_iron_but_does_not_duplicate_the_building() {
    let r = stock_rules();
    let (mut sim, city, [a, b, _]) = damaged();
    sim.execute(ROME, request(city, Some(b), false)).unwrap();
    let mut w = sim.world_mut();
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::BronzeWorking.index());
    let iron = |s: &GameState| {
        economy::stockpile::accumulation(r, s, s.players().get(ROME).unwrap())
            [ResourceKind::Iron.index()]
    };
    let base = iron(w.state());
    for p in [a, b] {
        w.set_resource(p, ResourceKind::Iron);
    }
    let gain = r.resource(ResourceKind::Iron).extraction;
    assert_eq!(iron(w.state()), base + 2 * gain);
    invest(&mut w, city, 900);
    queue(&mut w, city, Unit(UnitKind::Scout), false);
    let mut sim = checkpoint(w.state());
    flood(&mut sim, a);
    let s = sim.state();
    assert_eq!(iron(s), base + gain);
    assert!(s.board().wonder_site(b).is_some());
    assert_eq!(s.completed_wonder_at(b), None);
    assert_eq!(s.wonder_city(WonderKind::Pyramids), None);
    assert!(s.wonder_ever_built(WonderKind::Pyramids));
    assert!(s.cities().get(city).unwrap().suspended.is_empty());
    assert!(sim.validate(ROME, &request(city, None, false)).is_err());
    flood(&mut sim, b);
    assert_eq!(iron(sim.state()), base);
}

#[test]
fn neighborhood_repair_keeps_its_first_site_and_loses_all_credit_when_that_district_sinks() {
    let r = stock_rules();
    let k = r.buildings.iter().find(|d| d.key == "food_market").unwrap();
    let (mut sim, city, [a, b, c]) = fixture(ROME);
    let mut w = sim.world_mut();
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(k.prereq_tech.unwrap().index());
    for plot in [a, b, c] {
        economy::complete_item(
            &mut w,
            city,
            District {
                kind: k.district,
                plot,
            },
        );
    }
    economy::create_building(&mut w, city, k.kind);
    w.pillage_building(city, k.kind);
    let mut sim = checkpoint(w.state());
    let construct = |plot| {
        Command::City(CityOrder::Construct {
            city,
            request: Request::Building { kind: k.kind, plot },
            append: false,
        })
    };
    sim.execute(ROME, construct(b)).unwrap();
    let repair = RepairBuilding(k.kind);
    assert_eq!(front(&sim, city).cost, 9500);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    invest(&mut w, city, 700);
    let mut sim = checkpoint(w.state());
    sim.execute(ROME, set(city, Unit(UnitKind::Scout))).unwrap();
    sim.execute(ROME, construct(c)).unwrap();
    let host = sim.state().cities().get(city).unwrap();
    assert_eq!(host.building_plot(k.kind), Some(a));
    assert_eq!(host.construction_plot(k.kind), Some(b));
    assert_eq!(front(&sim, city).progress, 700);
    flood(&mut sim, b);
    let host = sim.state().cities().get(city).unwrap();
    assert!(host.suspended.is_empty() && host.queue.is_empty());
    assert_eq!(host.construction_plot(k.kind), None);
    assert_eq!(host.building_plot(k.kind), Some(a));
    sim.execute(ROME, construct(c)).unwrap();
    assert_eq!(front(&sim, city).cost, 38000);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    assert_eq!(invest(&mut w, city, 38000), Some(repair));
    let host = w.state().cities().get(city).unwrap();
    assert!(host.has_operating_building(k.kind));
    assert_eq!(host.building_plot(k.kind), Some(a));
    assert!(host.repair_plots.is_empty());
    w.pillage_building(city, k.kind);
    queue(&mut w, city, repair, false);
    assert_eq!(price(w.state(), city, repair), 9500);
    assert_eq!(
        w.state()
            .cities()
            .get(city)
            .unwrap()
            .construction_plot(k.kind),
        Some(a)
    );
    let mut sim = checkpoint(w.state());
    flood(&mut sim, a);
    assert!(!sim.state().cities().get(city).unwrap().has_building(k.kind));
    sim.execute(ROME, construct(c)).unwrap();
    assert_eq!(front(&sim, city).item, Building(k.kind));
    let mut w = sim.world_mut();
    assert_eq!(invest(&mut w, city, 38000), Some(Building(k.kind)));
    assert_eq!(
        reload(w.state())
            .cities()
            .get(city)
            .unwrap()
            .building_plot(k.kind),
        Some(c)
    );
}

#[test]
fn another_blast_erases_the_active_marker_but_does_not_debit_live_charges_again() {
    let (mut sim, city, [a, b, _]) = fixture(ROME);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let far = w
        .state()
        .board()
        .geometry()
        .neighborhood(a, 6)
        .find(|&p| {
            w.state().board().geometry().distance(a, p) > 3 && w.state().board().is_passable_land(p)
        })
        .unwrap();
    let unit = spawn_unit(&mut w, ROME, UnitKind::Builder, far, None);
    let charges = |s: &GameState| s.units().get(unit).unwrap().charges;
    let original = charges(w.state());
    w.complete_wonder(WonderKind::Pyramids, city, a);
    economy::wonders::change_existing(&mut w, ROME, WonderKind::Pyramids, true);
    assert_eq!(charges(w.state()), original + 1);
    economy::wonders::set_damage(&mut w, a, true);
    let mut sim = checkpoint(w.state());
    sim.execute(ROME, request(city, Some(b), false)).unwrap();
    let mut w = sim.world_mut();
    invest(&mut w, city, 111);
    strike(&mut w, a);
    let s = reload(w.state());
    assert_eq!(charges(&s), original);
    assert!(s.board().wonder_site(b).is_none());
    assert!(s.cities().get(city).unwrap().suspended.is_empty());
    assert_eq!(s.board().wonder_repair_plot(WonderKind::Pyramids), None);
}
