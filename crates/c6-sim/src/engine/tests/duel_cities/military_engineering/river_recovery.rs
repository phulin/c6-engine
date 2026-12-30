//! Distinguish the generated floodplain, the river banks and the live crossings.
use super::*;
use crate::state::climate::Lowland;
use crate::{BuilderAction, climate::coast};

#[test]
fn a_shared_bank_blocks_a_second_dam_on_either_floodplain() {
    let (mut sim, city, [a, b], _) = stage();
    let District { plot, .. } = a else {
        unreachable!()
    };
    sim.execute(ROME, order(city, a)).unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.set_river(plot, Direction::West);
    w.add_floodplain_edge(plot, 2, Direction::West.bit());
    assert_eq!(w.state().board().floodplain(plot).unwrap().river, 1);
    let mut sim = checkpoint(w.state());
    let queue = Command::City(CityOrder::QueueProduction { city, item: b });
    assert!(sim.validate(ROME, &queue).is_err());
    let cost = front(&sim, city).cost;
    assert_eq!(credit(&mut sim, city, cost), Some(a));
    assert!(sim.validate(ROME, &order(city, b)).is_err());
}

#[test]
fn breach_follows_a_tributary_to_another_owners_shared_bank_then_repairs_restore_supply() {
    let r = stock_rules();
    let (mut sim, city, [a, _], _) = stage();
    let District { plot, .. } = a else {
        unreachable!()
    };
    sim.execute(ROME, order(city, a)).unwrap();
    let cost = front(&sim, city).cost;
    assert_eq!(credit(&mut sim, city, cost), Some(a));
    let dam = site(sim.state(), a);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let other = capital(w.state(), CHINA);
    let c = w.state().cities().get(other).unwrap();
    let bank = *c
        .territory
        .iter()
        .find(|&&p| {
            p != c.plot
                && w.state().board().is_passable_land(p)
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap();
    w.set_river(plot, Direction::West);
    w.add_river_bank(plot, 91);
    w.set_river(bank, Direction::East);
    w.set_river(bank, Direction::West);
    w.set_floodplain(bank, 90, Direction::East.bit());
    w.add_floodplain_edge(bank, 91, Direction::West.bit());
    w.set_resource(bank, c6_core::ResourceKind::Wine);
    w.set_improvement(bank, c6_core::ImprovementKind::Plantation);
    let builder = spawn_unit(&mut w, CHINA, c6_core::UnitKind::Builder, bank, None);
    let charges = w.state().units().get(builder).unwrap().charges;
    economy::reconcile_luxury_amenities(&mut w);
    let before = w.state().cities().get(other).unwrap().luxury_amenities;
    assert!(before > 0);
    disasters::breach_dam(&mut w, dam);
    assert!(w.state().board().is_improvement_pillaged(bank));
    assert_eq!(
        w.state().cities().get(other).unwrap().luxury_amenities,
        before - 1
    );
    let mut sim = checkpoint(w.state());
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let repair = |s: &GameState| {
        economy::actions::prepare_builder_action(
            r,
            s,
            CHINA,
            builder,
            BuilderAction::RepairImprovement,
        )
    };
    w.set_lowland(bank, Lowland::OneMeter);
    w.set_flooded(bank, true);
    assert!(repair(w.state()).is_err());
    let barrier = r
        .buildings
        .iter()
        .find(|d| d.blocks_coastal_flooding)
        .unwrap()
        .kind;
    economy::complete_item(&mut w, other, ProductionItem::Building(barrier));
    assert_eq!(
        w.state().cities().get(other).unwrap().luxury_amenities,
        before - 1
    );
    let plan = repair(w.state()).unwrap();
    economy::actions::apply_builder_action(&mut w, CHINA, plan);
    assert_eq!(
        w.state().cities().get(other).unwrap().luxury_amenities,
        before
    );
    assert_eq!(w.state().units().get(builder).unwrap().charges, charges);
    assert!(w.state().districts().get(dam).unwrap().pillaged);
    let mut sim = checkpoint(w.state());
    let item = RepairDistrict(dam);
    sim.execute(ROME, order(city, item)).unwrap();
    let cost = front(&sim, city).cost;
    assert_eq!(credit(&mut sim, city, cost), Some(item));
    assert!(!sim.state().districts().get(dam).unwrap().pillaged);
}

#[test]
fn submerging_the_far_bank_removes_crossings_but_preserves_the_inland_dam_site() {
    let (mut sim, city, [a, _], _) = stage();
    let District { plot, .. } = a else {
        unreachable!()
    };
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let b = w.state().board();
    let center = w.state().cities().get(city).unwrap().plot;
    let (dir, far) = [Direction::East, Direction::NorthEast]
        .into_iter()
        .map(|d| (d, b.geometry().neighbor(plot, d).unwrap()))
        .find(|&(_, p)| p != center)
        .unwrap();
    let site = b.floodplain(plot).unwrap();
    w.set_lowland(far, Lowland::OneMeter);
    coast::apply(&mut w, 4);
    let b = w.state().board();
    assert!(b.is_submerged(far));
    assert!(!b.has_river_edge(plot, dir));
    assert_eq!(b.floodplain(plot), Some(site));
    let mut sim = checkpoint(w.state());
    sim.execute(ROME, order(city, a)).unwrap();
}
