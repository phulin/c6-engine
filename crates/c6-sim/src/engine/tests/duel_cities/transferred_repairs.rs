//! Late-game conditions on the two original Duel capitals.
use super::*;
use crate::state::ProductionItem::*;
use crate::{
    climate,
    combat::weapons::{self, Launcher, Strike},
};
use c6_core::PlotId;
use c6_core::{BuildingKind, UnitKind};
use c6_rules::Device;

fn reload(s: &GameState) -> GameState {
    let state: GameState = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
    assert_eq!(s, &state);
    let sim = Simulator::from_snapshot(state);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    sim.snapshot()
}

fn queue(w: &mut WorldMut<'_>, id: CityId, item: ProductionItem, append: bool) {
    let r = stock_rules();
    economy::can_produce(r, w.state(), id, item).unwrap();
    let cost = price(w.state(), id, item);
    economy::queue::place_order(
        w,
        id,
        ProductionOrder {
            item,
            cost,
            progress: 0,
            fraction: 0,
        },
        append,
    );
}

fn price(s: &GameState, id: CityId, item: ProductionItem) -> i32 {
    economy::city_production_cost_hundredths(stock_rules(), s, s.cities().get(id).unwrap(), item)
}

fn invest(w: &mut WorldMut<'_>, id: CityId, amount: i32) -> Option<ProductionItem> {
    economy::credit_production(w, id, amount)
}

fn strike(w: &mut WorldMut<'_>, target: PlotId) {
    let r = stock_rules();
    let origin = capital(w.state(), CHINA);
    let b = w.state().board();
    let plot = b
        .geometry()
        .neighborhood(target, 5)
        .find(|&p| {
            b.geometry().distance(target, p) >= 3
                && b.is_passable_land(p)
                && b.owner(p).is_none()
                && b.natural_wonder(p).is_none()
        })
        .unwrap();
    climate::coast::claim(w, origin, plot);
    w.set_improvement(plot, c6_core::ImprovementKind::MissileSilo);
    w.set_war(CHINA, ROME, true);
    w.edit_arsenal(CHINA, |a| a.weapons = [1, 0]);
    w.update_player_sight(CHINA, |p, _, _| {
        p.discovered.insert(target.index());
    });
    let rt = SimRuntime::rebuild(w.state());
    let attack = Strike {
        launcher: Launcher::Silo(plot),
        target,
        device: Device::Nuclear,
    };
    weapons::validate(crate::World::from_parts(r, w.state(), &rt), CHINA, attack).unwrap();
    assert!(!weapons::apply(w, CHINA, attack));
}

#[test]
fn transfer_reseeds_a_blasted_barrier_once_before_prices_change_and_repairs_resume() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, ROME);
    let center = s.cities().get(id).unwrap().plot;
    let barrier = r
        .buildings
        .iter()
        .find(|b| b.blocks_coastal_flooding)
        .unwrap();
    let repair = RepairBuilding(barrier.kind);
    let build = Building(barrier.kind);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let farm = PlotId::new(697);
    climate::coast::claim(&mut w, id, farm);
    economy::create_building(&mut w, id, barrier.kind);
    queue(&mut w, id, Unit(UnitKind::Warrior), false);
    assert_eq!(invest(&mut w, id, 350), None);
    strike(&mut w, center);
    let c = w.state().cities().get(id).unwrap();
    assert!(c.queue.is_empty() && c.suspended[0].progress == 350);
    assert_eq!(price(w.state(), id, repair), price(w.state(), id, build));
    assert!(economy::can_produce(r, w.state(), id, repair).is_err());
    let mut s = reload(w.state());
    let mut w = s.world_mut(&mut context);
    w.set_fallout(center, 0);
    w.set_flooded(farm, true);
    capture(&mut w, id, CHINA);
    let c = w.state().cities().get(id).unwrap();
    assert!(c.suspended.is_empty() && c.queue.is_empty());
    assert!(!w.state().board().is_flooded(farm));
    assert!(economy::can_produce(r, w.state(), id, repair).is_err());
    w.player_mut(CHINA)
        .unwrap()
        .techs
        .insert(barrier.prereq_tech.unwrap().index());
    let full = price(w.state(), id, build);
    assert!(full >= 8000);
    assert_eq!(price(w.state(), id, repair), full / 4);
    queue(&mut w, id, repair, false);
    assert_eq!(invest(&mut w, id, 250), None);
    queue(&mut w, id, Unit(UnitKind::Warrior), false);
    w.climate_mut().phase = 1;
    let mut s = reload(w.state());
    let mut w = s.world_mut(&mut context);
    assert_eq!(price(w.state(), id, build), 2 * full);
    let due = 2 * full - 3 * full / 4;
    assert_eq!(price(w.state(), id, repair), due);
    queue(&mut w, id, repair, false);
    let order = w.state().cities().get(id).unwrap().queue[0];
    assert_eq!((order.cost, order.progress), (due, 250));
    let engineer = spawn_unit(&mut w, CHINA, UnitKind::MilitaryEngineer, center, None);
    let charge = economy::district_charge::prepare_building(r, w.state(), CHINA, engineer).unwrap();
    assert_eq!(charge.apply(&mut w), None);
    let invested = 250 + 2 * full / 5;
    assert_eq!(
        w.state().cities().get(id).unwrap().queue[0].progress,
        invested
    );
    assert_eq!(invest(&mut w, id, due - invested), Some(repair));
    let c = w.state().cities().get(id).unwrap();
    assert!(c.has_operating_building(barrier.kind));
    assert!(c.barrier_repair_credit.is_none());
    assert_eq!(c.production_overflow, 0);
    assert!(economy::can_produce(r, w.state(), id, repair).is_err());
}

#[test]
fn a_blast_of_a_second_dam_interrupts_the_types_first_repair_without_erasing_work() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let dam = r
        .districts
        .iter()
        .find(|d| d.role == c6_rules::DistrictRole::Dam)
        .unwrap();
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(dam.prereq_tech.unwrap().index());
    let center = w.state().cities().get(id).unwrap().plot;
    let a = w
        .state()
        .cities()
        .get(id)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&p| p != center && w.state().board().is_passable_land(p))
        .unwrap();
    let b = w
        .state()
        .board()
        .geometry()
        .neighborhood(center, 3)
        .find(|&p| {
            let board = w.state().board();
            board.geometry().distance(center, p) == 3
                && board.owner(p).is_none()
                && board.is_passable_land(p)
                && board.natural_wonder(p).is_none()
        })
        .unwrap();
    climate::coast::claim(&mut w, id, b);
    for (p, river) in [(a, 1), (b, 2)] {
        w.set_feature(p, c6_rules::Feature::Floodplains);
        w.set_floodplain(p, river, 0x3f);
        economy::complete_item(
            &mut w,
            id,
            District {
                kind: dam.kind,
                plot: p,
            },
        );
    }
    let first = w.state().board().district(a).unwrap();
    let second = w.state().board().district(b).unwrap();
    crate::disasters::pillage_district(&mut w, first);
    let repair = RepairDistrict(first);
    queue(&mut w, id, repair, false);
    assert_eq!(invest(&mut w, id, 325), None);
    queue(&mut w, id, Unit(UnitKind::Warrior), true);
    strike(&mut w, b);
    let mut s = reload(w.state());
    let mut w = s.world_mut(&mut context);
    assert!(w.state().districts().get(second).unwrap().pillaged);
    assert_eq!(
        w.state().cities().get(id).unwrap().queue[0].item,
        Unit(UnitKind::Warrior)
    );
    queue(&mut w, id, repair, false);
    assert_eq!(w.state().cities().get(id).unwrap().queue[0].progress, 325);
}

#[test]
fn a_center_blast_promotes_the_repair_successor_before_clearing_production() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, ROME);
    let center = s.cities().get(id).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Pottery.index());
    w.pillage_building(id, BuildingKind::Monument);
    let repair = RepairBuilding(BuildingKind::Monument);
    queue(&mut w, id, repair, false);
    assert_eq!(invest(&mut w, id, 250), None);
    queue(&mut w, id, Building(BuildingKind::Granary), true);
    assert_eq!(
        w.state()
            .cities()
            .get(id)
            .unwrap()
            .building_plot(BuildingKind::Granary),
        None
    );
    strike(&mut w, center);
    let mut s = reload(w.state());
    let c = s.cities().get(id).unwrap();
    assert!(c.queue.is_empty() && c.suspended.is_empty());
    assert_eq!(c.building_plot(BuildingKind::Granary), Some(center));
    assert!(!c.has_building(BuildingKind::Granary));
    assert_eq!(
        price(&s, id, repair),
        r.building(BuildingKind::Monument).cost * 100
    );
    let mut w = s.world_mut(&mut context);
    w.set_fallout(center, 0);
    capture(&mut w, id, CHINA);
    let c = w.state().cities().get(id).unwrap();
    assert_eq!(c.building_plot(BuildingKind::Granary), None);
    assert_eq!(price(w.state(), id, repair), 1500);
    queue(&mut w, id, repair, false);
    assert_eq!(w.state().cities().get(id).unwrap().queue[0].progress, 0);
    assert_eq!(invest(&mut w, id, 1499), None);
    let mut s = reload(w.state());
    let mut w = s.world_mut(&mut context);
    assert_eq!(economy::settle_city_activation(&mut w, id), Some(repair));
    let c = w.state().cities().get(id).unwrap();
    assert!(c.has_operating_building(BuildingKind::Monument));
    assert!(!c.worked_plots.is_empty());
}

mod construction_requests;
mod wonders;
