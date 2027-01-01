//! Regional effects across seed one's Chinese settlements.
use super::*;
use crate::economy::power;
use crate::state::ProductionItem::{Project, RepairBuilding};
use c6_core::{BuildingKind, DistrictId, DistrictKind, PlotId};
use c6_core::{ResourceKind, UnitKind};
use c6_rules::GovernorPromotion as Promotion;

fn building(key: &str) -> BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}
fn district(w: &mut WorldMut<'_>, city: CityId, kind: DistrictKind) -> DistrictId {
    let c = w.state().cities().get(city).unwrap();
    let plot = c
        .territory
        .iter()
        .copied()
        .find(|&p| {
            p != c.plot && w.state().board().district(p).is_none() && !c.worked_plots.contains(&p)
        })
        .unwrap();
    economy::complete_item(w, city, ProductionItem::District { kind, plot });
    w.state().board().district(plot).unwrap()
}
fn found(w: &mut WorldMut<'_>, origin: PlotId, distance: u16) -> CityId {
    let b = w.state().board();
    let g = b.geometry();
    let p = g
        .neighborhood(origin, distance)
        .find(|&p| {
            g.distance(origin, p) == u32::from(distance)
                && b.is_passable_land(p)
                && b.owner(p).is_none()
                && b.resource(p).is_none()
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
                && w.state()
                    .cities()
                    .iter()
                    .all(|(_, c)| g.distance(c.plot, p) >= 4)
        })
        .unwrap();
    let settler = spawn_unit(w, CHINA, UnitKind::Settler, p, None);
    lifecycle::apply_found_city(w, CHINA, settler, p, String::new())
}
fn promote(w: &mut WorldMut<'_>, city: CityId, title: Promotion) {
    let g = title.governor();
    w.set_governor_assignment(CHINA, g, city);
    w.add_governor_earned_bits(CHINA, g, 1 | title.bit());
    w.ensure_governor_site(CHINA, g, city, g.turns_to_establish());
}
fn policy(w: &mut WorldMut<'_>, key: &str) {
    let k = stock_rules()
        .policies
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind;
    w.add_active_policy(CHINA, k);
}

mod building_lines;
#[test]
fn last_coal_after_naval_upkeep_crosses_the_second_sea_threshold_on_wrap() {
    use crate::climate;
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(30);
    let iz = district(&mut w, home, DistrictKind::IndustrialZone);
    let site = w.state().districts().get(iz).unwrap().plot;
    let remote = found(&mut w, site, 6);
    for k in [BuildingKind::Factory, BuildingKind::CoalPowerPlant] {
        w.add_city_building(home, k);
    }
    w.pillage_building(home, BuildingKind::Factory);
    for k in [BuildingKind::Factory, BuildingKind::ResearchLab] {
        w.add_city_building(remote, k);
    }
    promote(&mut w, remote, Promotion::Industrialist);
    let governor = Promotion::Industrialist.governor();
    w.set_governor_site_turns(CHINA, governor, governor.turns_to_establish() - 1);
    let sea = w
        .state()
        .board()
        .geometry()
        .neighborhood(site, 12)
        .find(|&p| w.state().board().is_navigable_water(p) && w.state().board().owner(p).is_none())
        .unwrap();
    let ship = spawn_unit(&mut w, CHINA, UnitKind::Ironclad, sea, None);
    w.set_gold(CHINA, 100000);
    w.set_strategic_stock(CHINA, ResourceKind::Coal, 2);
    // 285 coal at 3280 each leave 934 footprint units before the 20% discount.
    climate::consume(
        &mut w,
        CHINA,
        ResourceKind::Coal,
        285,
        climate::Usage::Power,
    );
    climate::advance(&mut w);
    assert_eq!(w.state().climate().phase, 1);
    assert_eq!(
        w.state().climate().total_co2(r, w.state().game_speed()),
        747
    );
    visibility::refresh_all(&mut w);
    let mut live = Simulator::from_snapshot(s);
    let mut resumed = super::climate_duel::checkpoint(live.state());
    for sim in [&mut live, &mut resumed] {
        sim.finish_activation(ROME);
        sim.advance_to_decisions().unwrap();
        let s = sim.state();
        let player = s.players().get(CHINA).unwrap();
        assert_eq!(s.units().get(ship).unwrap().fuel_penalty, 0);
        assert_eq!(player.strategic_amount(ResourceKind::Coal), 0);
        assert_eq!(player.power_fuel, [(ResourceKind::Coal, 1)]);
        assert_eq!(s.cities().get(remote).unwrap().temporary_power(), 5);
        let fuel = &s.climate().account(CHINA).unwrap().fuels[0];
        assert_eq!((fuel.turn.raw_q8, fuel.turn.weighted_q8), (512, 384));
        assert_eq!(s.climate().phase, 1);
    }
    assert_eq!(live.state(), resumed.state());
    resumed = super::climate_duel::checkpoint(live.state());
    for sim in [&mut live, &mut resumed] {
        let count = sim.state().climate().disasters.history.len();
        for _ in 0..sim.state().players().slot_count() {
            if sim.state().active_player() == ROME {
                break;
            }
            sim.finish_activation(sim.state().active_player());
            sim.advance_to_decisions().unwrap();
        }
        assert!(
            sim.state().climate().disasters.history[count..]
                .iter()
                .all(|d| !d.plot.is_some())
        );
        assert!(sim.state().board().flooded_count() > 0);
        sim.finish_activation(ROME);
        sim.advance_to_decisions().unwrap();
        let s = sim.state();
        assert_eq!(s.units().get(ship).unwrap().fuel_penalty, 20);
        assert_eq!(s.cities().get(remote).unwrap().temporary_power(), 0);
        assert_eq!(s.climate().account(CHINA).unwrap().fuels[0].turn.raw_q8, 0);
    }
    assert_eq!(live.state(), resumed.state());
}

#[test]
fn fully_powered_project_covers_partial_dispatch_shortfall() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    district(&mut w, home, DistrictKind::IndustrialZone);
    district(&mut w, home, DistrictKind::Campus);
    for k in [
        BuildingKind::Factory,
        BuildingKind::CoalPowerPlant,
        BuildingKind::ResearchLab,
    ] {
        w.add_city_building(home, k);
    }
    let project = r
        .projects
        .iter()
        .find(|p| p.activity.as_ref().is_some_and(|a| a.fully_powered))
        .unwrap();
    for turn in [19, 20, 21] {
        w.set_turn(turn);
        if turn == 20 {
            w.insert_city_order(
                home,
                usize::MAX,
                ProductionOrder {
                    item: Project(project.kind),
                    cost: 10000,
                    progress: 0,
                    fraction: 0,
                },
            );
        } else if turn == 21 {
            w.clear_city_queue(home);
        }
        w.set_strategic_stock(CHINA, ResourceKind::Coal, 1);
        power::dispatch(&mut w, CHINA, None);
        let load = crate::engine::tests::load(w.state(), home);
        assert_eq!(load.missing == 0, turn == 20);
    }
}

#[test]
fn late_factory_waits_for_a_government_that_changes_power() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    district(&mut w, home, DistrictKind::IndustrialZone);
    economy::create_building(&mut w, home, BuildingKind::Factory);
    for (gov, demand, free) in [
        (c6_core::GovernmentKind::DigitalDemocracy, 0, 0),
        (
            r.governments
                .iter()
                .find(|g| g.key == "synthetic_technocracy")
                .unwrap()
                .kind,
            2,
            3,
        ),
    ] {
        crate::progression::government::adopt(&mut w, CHINA, gov);
        let panel = crate::engine::tests::load(w.state(), home);
        assert_eq!((panel.required, panel.free), (demand, free));
    }
}

#[test]
fn cardiff_recalculates_on_harbor_changes_and_shared_patronage() {
    use crate::state::diplomacy::{Deal, Terms};
    use c6_rules::Alliance;
    let mut s = duel();
    let home = capital(&s, CHINA);
    let minor = PlayerId::new(2);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_city_state_identity(minor, Some(CityState::Cardiff));
    w.set_met(ROME, minor);
    w.set_met(CHINA, minor);
    w.add_envoys(ROME, minor, 3);
    w.set_met(ROME, CHINA);
    w.add_deal(Deal {
        from: ROME,
        to: CHINA,
        terms: Terms {
            alliance: Some(Alliance::Economic),
            ..Default::default()
        },
        active: true,
        expires: 31,
    });
    w.set_alliance_points(ROME, CHINA, 959);
    let panel = |w: &WorldMut<'_>| {
        let p = crate::engine::tests::load(w.state(), home);
        (p.free, p.required, p.missing)
    };
    economy::create_building(&mut w, home, BuildingKind::ResearchLab);
    economy::create_building(&mut w, home, BuildingKind::Lighthouse);
    assert_eq!(panel(&w), (0, 0, 0));
    diplomacy::deals::start_round(&mut w);
    assert_eq!(panel(&w), (2, 3, 1));
    assert!(w.state().cities().get(home).unwrap().ever_generated_power);
    economy::create_building(&mut w, home, BuildingKind::Factory);
    economy::create_building(&mut w, home, BuildingKind::Shipyard);
    assert_eq!(panel(&w), (4, 5, 1));
    let pillage = crate::progression::government::pillage_building;
    pillage(&mut w, home, BuildingKind::ResearchLab);
    pillage(&mut w, home, BuildingKind::Shipyard);
    assert_eq!(panel(&w), (2, 2, 0));
    economy::create_building(&mut w, home, BuildingKind::ResearchLab);
    economy::create_building(&mut w, home, BuildingKind::Shipyard);
    assert_eq!(panel(&w), (4, 5, 1));
    pillage(&mut w, home, BuildingKind::Factory);
    w.set_turn(32);
    diplomacy::deals::start_round(&mut w);
    assert_eq!(panel(&w), (0, 3, 3));
}

#[test]
fn khmer_farm_keeps_its_food_until_the_next_aqueduct_is_built() {
    let mut s = duel();
    let city = capital(&s, CHINA);
    let other = capital(&s, ROME);
    let mut context = SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_leader(CHINA, Some(Leader::Jayavarman));
    let aqueduct = district(&mut w, city, DistrictKind::Aqueduct);
    let plot = w.state().districts().get(aqueduct).unwrap().plot;
    let farm = w
        .state()
        .board()
        .geometry()
        .neighborhood(plot, 1)
        .find(|&p| {
            w.state().board().city_owner(p) == Some(city) && w.state().board().district(p).is_none()
        })
        .unwrap();
    w.set_improvement(farm, ImprovementKind::Farm);
    let food = |s: &GameState| economy::plot_yields(s, farm, Some(CHINA)).food;
    let before = food(w.state());
    w.set_district_pillaged(aqueduct, true);
    assert_eq!(food(w.state()), before);
    district(&mut w, other, DistrictKind::Aqueduct);
    assert_eq!(food(w.state()), before - 200);
}
