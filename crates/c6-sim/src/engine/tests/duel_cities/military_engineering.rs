//! Default Duel with later research and the two river banks staged.
mod river_recovery;
use super::*;
use crate::state::ProductionItem::{District, RepairDistrict};
use crate::{CityOrder, Command, UnitOrder, disasters};
use c6_core::{Direction, ResourceKind, UnitId};
use c6_rules::{DistrictRole, Feature, Terrain};

fn checkpoint(s: &GameState) -> Simulator {
    let mut state: GameState = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
    assert_eq!(s, &state);
    let mut context = crate::SimRuntime::setup();
    visibility::refresh_all(stock_rules().0, &mut state.world_mut(&mut context));
    Simulator::from_snapshot(state).with_runtime_verification(true)
}
type Fixture = (Simulator, CityId, [ProductionItem; 2], [UnitId; 2]);
fn stage() -> Fixture {
    stage_in(false)
}
fn stage_in(outpost: bool) -> Fixture {
    let (r, i) = stock_rules();
    let mut s = duel();
    let mut city = capital(&s, ROME);
    if outpost {
        // Transferring Rome itself ends the default Duel by domination.
        let home = s.cities().get(city).unwrap().plot;
        let b = s.board();
        let g = b.geometry();
        let plot = g
            .neighborhood(home, 4)
            .find(|&p| {
                g.distance(home, p) == 4
                    && b.is_passable_land(p)
                    && b.owner(p).is_none()
                    && !b.has_goody(p)
                    && !b.has_camp(p)
                    && b.natural_wonder(p).is_none()
                    && !s.units().iter().any(|(_, u)| u.plot == p)
                    && s.cities().iter().all(|(_, c)| g.distance(c.plot, p) >= 4)
            })
            .unwrap();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let unit = spawn_unit(r, &mut w, ROME, i.settler, plot, None);
        lifecycle::can_found_city(r, w.state(), ROME, unit).unwrap();
        city = lifecycle::apply_found_city(r, i, &mut w, ROME, unit, plot, String::new());
    }
    let c = s.cities().get(city).unwrap();
    let plots = c
        .territory
        .iter()
        .copied()
        .filter(|&p| {
            p != c.plot
                && s.board().natural_wonder(p).is_none()
                && !s.units().iter().any(|(_, u)| u.plot == p)
        })
        .collect::<Vec<_>>();
    let kind = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Dam)
        .unwrap()
        .kind;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(ROME)
        .unwrap()
        .insert_tech(r.district(kind).prereq_tech.unwrap());
    let sites = [plots[0], plots[1]];
    let workers = [0, 1].map(|n| {
        let p = sites[n];
        w.set_terrain(p, Terrain::Grassland, false);
        w.set_resource(p, ResourceKind::NONE);
        w.set_feature(p, Feature::Floodplains);
        for dir in [Direction::East, Direction::NorthEast] {
            w.set_river(p, dir);
        }
        w.set_floodplain(p, 1 + n as u32, 0x3f);
        spawn_unit(r, &mut w, ROME, i.military_engineer, p, None)
    });
    (
        checkpoint(w.state()),
        city,
        sites.map(|plot| District { kind, plot }),
        workers,
    )
}
fn order(city: CityId, item: ProductionItem) -> Command {
    Command::City(CityOrder::SetProduction { city, item })
}
fn charge(unit: UnitId) -> Command {
    Command::Unit(UnitOrder::DistrictProduction { unit })
}
fn front(sim: &Simulator, city: CityId) -> ProductionOrder {
    sim.state().cities().get(city).unwrap().queue[0]
}
fn credit(sim: &mut Simulator, city: CityId, amount: i32) -> Option<ProductionItem> {
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let result = economy::credit_production(stock_rules().0, &mut w, city, amount);
    *sim = checkpoint(w.state());
    result
}
fn site(s: &GameState, item: ProductionItem) -> c6_core::DistrictId {
    let District { plot, .. } = item else {
        unreachable!()
    };
    s.board().district(plot).unwrap()
}

#[test]
fn charges_follow_the_shared_dam_account_across_reorder_cancel_and_completion() {
    let (mut sim, city, [a, b], [one, two]) = stage();
    sim.execute(ROME, order(city, a)).unwrap();
    sim.execute(ROME, charge(one)).unwrap();
    let initial = front(&sim, city);
    let ticks = i64::from(initial.cost / 100) * 256 / 5;
    assert_eq!(
        i64::from(initial.progress) * 64 + i64::from(initial.fraction),
        ticks * 25
    );
    sim.execute(
        ROME,
        Command::City(CityOrder::QueueProduction { city, item: b }),
    )
    .unwrap();
    assert!(sim.validate(ROME, &charge(two)).is_err());
    sim.execute(
        ROME,
        Command::City(CityOrder::MoveProduction {
            city,
            from: 1,
            to: 0,
        }),
    )
    .unwrap();
    assert_eq!(front(&sim, city), ProductionOrder { item: b, ..initial });
    assert!(!sim.state().cities().get(city).unwrap().queue[1].has_progress());
    sim.execute(
        ROME,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    assert_eq!(front(&sim, city), initial);
    let mut replay = checkpoint(sim.state());
    for branch in [&mut sim, &mut replay] {
        // The engineer stands on the paused second site while the first is active.
        branch.execute(ROME, charge(two)).unwrap();
        let q = front(branch, city);
        assert_eq!(
            i64::from(q.progress) * 64 + i64::from(q.fraction),
            ticks * 50
        );
        assert_eq!(credit(branch, city, q.cost - q.progress), Some(a));
        branch.execute(ROME, order(city, b)).unwrap();
        assert!(!front(branch, city).has_progress());
        assert!(
            !branch
                .state()
                .districts()
                .get(site(branch.state(), b))
                .unwrap()
                .completed
        );
    }
    assert_eq!(sim.state(), replay.state());
}

#[test]
fn pillage_during_construction_does_not_seed_repair_and_engineers_use_the_full_price() {
    let (mut sim, city, [a, b], [one, two]) = stage();
    sim.execute(ROME, order(city, a)).unwrap();
    let cost = front(&sim, city).cost;
    assert_eq!(credit(&mut sim, city, cost), Some(a));
    let id = site(sim.state(), a);
    sim.execute(ROME, order(city, b)).unwrap();
    sim.execute(
        ROME,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    let (r, _) = stock_rules();
    disasters::pillage_district(
        r,
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        id,
    );
    sim = checkpoint(sim.state());
    sim.execute(ROME, order(city, RepairDistrict(id))).unwrap();
    assert_eq!(front(&sim, city).cost, cost);
    assert!(sim.validate(ROME, &charge(one)).is_err());
    sim.execute(ROME, charge(two)).unwrap();
    let q = front(&sim, city);
    assert_eq!(
        q.progress * 64 + i32::from(q.fraction),
        cost / 100 * 256 / 5 * 25
    );
    assert_eq!(
        credit(&mut sim, city, cost - q.progress),
        Some(RepairDistrict(id))
    );
    disasters::pillage_district(
        r,
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        id,
    );
    sim = checkpoint(sim.state());
    sim.execute(ROME, order(city, RepairDistrict(id))).unwrap();
    assert_eq!(front(&sim, city).cost, cost - cost / 100 * 75 / 100 * 100);
}

#[test]
fn two_pillaged_dams_repair_in_creation_order_and_floods_gate_the_type() {
    let (mut sim, city, [a, b], _) = stage();
    for item in [a, b] {
        sim.execute(ROME, order(city, item)).unwrap();
        let cost = front(&sim, city).cost;
        assert_eq!(credit(&mut sim, city, cost), Some(item));
    }
    let [one, two] = [a, b].map(|x| site(sim.state(), x));
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    for id in [two, one] {
        disasters::pillage_district(stock_rules().0, &mut w, id);
    }
    let p = w.state().districts().get(one).unwrap().plot;
    w.set_lowland(p, crate::state::climate::Lowland::OneMeter);
    w.set_flooded(p, true);
    let mut sim = checkpoint(w.state());
    assert!(
        sim.validate(ROME, &order(city, RepairDistrict(two)))
            .is_err()
    );
    sim.state
        .world_with_rules(&sim.rules, &mut sim.runtime)
        .set_flooded(p, false);
    sim = checkpoint(sim.state());
    sim.execute(ROME, order(city, RepairDistrict(two))).unwrap();
    let cost = front(&sim, city).cost;
    assert_eq!(credit(&mut sim, city, cost), Some(RepairDistrict(one)));
    assert!(sim.state().districts().get(two).unwrap().pillaged);
    sim.execute(ROME, order(city, RepairDistrict(two))).unwrap();
    assert_eq!(credit(&mut sim, city, 0), Some(RepairDistrict(two)));
}

#[test]
fn center_placement_has_no_stored_cost_until_first_repair() {
    let mut s = duel();
    let city = capital(&s, ROME);
    let center = s
        .board()
        .district(s.cities().get(city).unwrap().plot)
        .unwrap();
    for cost in [5400, 1400] {
        s.world_mut(&mut crate::SimRuntime::setup())
            .edit_district(center, |d| d.pillaged = true);
        let mut sim = checkpoint(&s);
        let repair = RepairDistrict(center);
        sim.execute(ROME, order(city, repair)).unwrap();
        assert_eq!(front(&sim, city).cost, cost);
        assert_eq!(credit(&mut sim, city, cost), Some(repair));
        s = sim.snapshot();
    }
}

#[test]
fn acquisition_locks_repairs_to_the_new_owners_tech_and_restores_the_center_route() {
    use c6_core::RouteTier;
    let (r, i) = stock_rules();
    let (mut sim, city, [a, b], [engineer, other]) = stage_in(true);
    sim.execute(ROME, order(city, a)).unwrap();
    let price = front(&sim, city).cost;
    assert_eq!(credit(&mut sim, city, price), Some(a));
    let id = site(sim.state(), a);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    disasters::pillage_district(r, &mut w, id);
    let center = w.state().cities().get(city).unwrap().plot;
    w.player_mut(CHINA)
        .unwrap()
        .set_era(c6_rules::Era::Industrial);
    let p = w.state().units().get(other).unwrap().plot;
    w.set_feature(p, Feature::None);
    let mut player = w.player_mut(ROME).unwrap();
    player.insert_tech(r.improvement(i.fort).prereq_tech.unwrap());
    let mut sim = checkpoint(w.state());
    sim.execute(
        ROME,
        Command::Unit(UnitOrder::ImproveTile {
            builder: other,
            improvement: i.fort,
        }),
    )
    .unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let mut player = w.player_mut(ROME).unwrap();
    player.insert_tech(i.steam_power);
    player.strategic_stock_mut()[i.iron.index()] = 1;
    player.strategic_stock_mut()[i.coal.index()] = 1;
    w.edit_unit(other, |u| u.movement = c6_core::MovementPoints::ONE);
    let mut sim = checkpoint(w.state());
    sim.execute(
        ROME,
        Command::Unit(UnitOrder::BuildRoute { engineer: other }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(other).unwrap().charges, 1);
    assert_eq!(
        sim.state()
            .players()
            .get(ROME)
            .unwrap()
            .strategic_amount(i.iron),
        0
    );
    assert_eq!(
        sim.state()
            .players()
            .get(ROME)
            .unwrap()
            .strategic_amount(i.coal),
        0
    );
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.set_route_pillaged(p, true);
    w.set_improvement_pillaged(p, true);
    w.remove_unit(other);
    w.remove_unit(engineer);
    w.set_active_player(CHINA);
    lifecycle::ownership::transfer(r, &mut w, city, CHINA, 100);
    let mut sim = checkpoint(w.state());
    let board = sim.state().board();
    assert_eq!(board.improvement_owner(p), Some(CHINA));
    assert_eq!(board.improvement(p), Some(i.fort));
    assert!(board.is_improvement_pillaged(p) && board.is_route_pillaged(p));
    assert_eq!(board.route_tier(p), RouteTier::Railroad);
    assert_eq!(board.route(center), RouteTier::Industrial);
    let repair = order(city, RepairDistrict(id));
    assert!(sim.validate(CHINA, &repair).is_err());
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let District { kind, .. } = b else {
        unreachable!()
    };
    w.player_mut(CHINA)
        .unwrap()
        .insert_tech(r.district(kind).prereq_tech.unwrap());
    let unit = spawn_unit(r, &mut w, CHINA, i.military_engineer, p, None);
    let mut sim = checkpoint(w.state());
    sim.execute(CHINA, Command::Unit(UnitOrder::RepairRoute { unit }))
        .unwrap();
    assert_eq!(sim.state().board().route(p), RouteTier::Railroad);
    assert!(sim.state().board().is_improvement_pillaged(p));
    sim.execute(CHINA, repair).unwrap();
    assert_eq!(front(&sim, city).cost, price - price / 100 * 75 / 100 * 100);
}

#[test]
fn submerging_a_paused_site_clears_the_next_unfinished_site_and_its_orders() {
    let (mut sim, city, [a, b], [one, two]) = stage();
    sim.execute(ROME, order(city, a)).unwrap();
    sim.execute(ROME, charge(one)).unwrap();
    sim.execute(ROME, order(city, b)).unwrap();
    let [first, second] = [a, b].map(|item| site(sim.state(), item));
    let (r, i) = stock_rules();
    let backup = ProductionItem::Unit(i.scout);
    sim.execute(
        ROME,
        Command::City(CityOrder::QueueProduction { city, item: backup }),
    )
    .unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let p = w.state().districts().get(first).unwrap().plot;
    let q = w.state().districts().get(second).unwrap().plot;
    w.remove_unit(one);
    w.set_lowland(p, crate::state::climate::Lowland::OneMeter);
    w.set_lowland(q, crate::state::climate::Lowland::ThreeMeters);
    crate::climate::consume(r, &mut w, ROME, i.coal, 768, crate::climate::Usage::Power);
    for phase in 1..=4 {
        w.set_turn(300 + phase);
        crate::climate::advance(r, &mut w, &mut Vec::new());
    }
    let sim = checkpoint(w.state());
    assert!(sim.state().board().is_submerged(p));
    assert!(!sim.state().board().is_submerged(q));
    assert!(sim.state().districts().get(first).is_none());
    assert!(sim.state().districts().get(second).is_none());
    assert!(sim.state().cities().get(city).unwrap().zoning.is_empty());
    assert_eq!(front(&sim, city).item, backup);
    assert!(sim.validate(ROME, &charge(two)).is_err());
}

#[test]
fn a_lost_dam_order_preserves_another_rivers_repair_and_its_charge_fraction() {
    let (mut sim, city, [a, b], [_, worker]) = stage();
    let (r, _) = stock_rules();
    sim.execute(ROME, order(city, a)).unwrap();
    let full = front(&sim, city).cost;
    assert_eq!(credit(&mut sim, city, full), Some(a));
    let dam = site(sim.state(), a);
    // A new construction order can spend existing repair progress.
    disasters::pillage_district(
        r,
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        dam,
    );
    sim = checkpoint(sim.state());
    sim.execute(ROME, order(city, b)).unwrap();
    let unfinished = site(sim.state(), b);
    assert_eq!(front(&sim, city).progress, full / 100 * 75 / 100 * 100);
    let repair = RepairDistrict(dam);
    sim.execute(ROME, order(city, repair)).unwrap();
    sim.execute(ROME, charge(worker)).unwrap();
    let earned = front(&sim, city);
    assert_eq!(
        earned.progress * 64 + i32::from(earned.fraction),
        full / 100 * 256 / 5 * 25
    );
    // Submerging the unfinished sibling removes all orders of the type.
    // The first surviving instance is complete and keeps its repair work.
    economy::district_loss::submerged(
        r,
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        unfinished,
    );
    let mut sim = checkpoint(sim.state());
    assert!(sim.state().cities().get(city).unwrap().queue.is_empty());
    sim.execute(ROME, order(city, repair)).unwrap();
    assert_eq!(front(&sim, city), earned);
    assert_eq!(
        credit(&mut sim, city, earned.cost - earned.progress),
        Some(repair)
    );
}

#[test]
fn neighborhood_repair_requires_the_civic_and_rejects_an_unavailable_replacement() {
    let (r, _) = stock_rules();
    for d in r
        .districts
        .iter()
        .filter(|d| d.role == DistrictRole::Neighborhood)
    {
        let (mut sim, city, [a, _], _) = stage();
        let District { plot, .. } = a else {
            unreachable!()
        };
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        let item = District { plot, kind: d.kind };
        economy::complete_item(r, &mut w, city, item);
        let id = site(w.state(), item);
        disasters::pillage_district(r, &mut w, id);
        let repair = order(city, RepairDistrict(id));
        assert!(checkpoint(w.state()).validate(ROME, &repair).is_err());
        w.player_mut(ROME)
            .unwrap()
            .insert_civic(d.prereq_civic.unwrap());
        let mut sim = checkpoint(w.state());
        assert_eq!(sim.execute(ROME, repair).is_ok(), !d.unique);
    }
}
