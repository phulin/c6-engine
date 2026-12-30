use super::*;
use c6_core::{BuildingKind, ResourceKind, TechKind, UnitKind};
use c6_sim::state::{
    ProductionOrder,
    climate::{Consumption, MapSize},
};

fn industrial(w: &mut WorldMut<'_>, city: CityId) {
    economy::complete_item(
        w,
        city,
        District {
            kind: c6_core::DistrictKind::IndustrialZone,
            plot: plot(3),
        },
    );
}

#[test]
fn climate_charges_only_fuel_paid_and_keeps_unit_fractions_across_turns() {
    let r = stock_rules();
    let (mut sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let other = found(w, B, 17);
        industrial(w, home);
        w.add_city_building(home, BuildingKind::Factory);
        w.add_city_building(home, BuildingKind::CoalPowerPlant);
        w.set_climate_map_size(Some(MapSize::Duel));
        for (owner, city) in [(A, home), (B, other)] {
            w.append_city_order(
                city,
                ProductionOrder {
                    item: Train(UnitKind::Warrior),
                    cost: 100_000,
                    progress: 0,
                    fraction: 0,
                },
            );
            {
                w.set_current_tech(owner, Some(TechKind::Rocketry));
                w.set_current_civic(owner, Some(r.civics.last().unwrap().kind));
            };
        }
        spawn(w, A, UnitKind::Infantry, 4);
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Oil.index()) as u16),
                2,
            );
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Coal.index()) as u16),
                1,
            );
        };
    });
    for turn in 1..=3 {
        sim.execute(A, Command::EndTurn).unwrap();
        sim.execute(B, Command::EndTurn).unwrap();
        let climate = sim.state().climate();
        assert_eq!(climate.power_emissions, 3280);
        assert_eq!(climate.unit_emissions, 980 * turn.min(2));
        let account = climate.account(A).unwrap();
        let oil = account
            .fuels
            .iter()
            .find(|f| f.resource == ResourceKind::Oil)
            .unwrap();
        assert_eq!(oil.turn.weighted_q8, if turn == 3 { 0 } else { 128 });
        assert_eq!(oil.total.raw_q8, turn.min(2) * 256);
        assert_eq!(
            sim.world().climate().account(A).map_or(0, |a| a.co2(
                sim.rules(),
                sim.world().game_speed(),
                false
            )),
            if turn == 1 { 3 } else { 5 }
        );
        assert_eq!(
            sim.world()
                .climate()
                .total_co2(sim.rules(), sim.world().game_speed()),
            sim.world().climate().account(A).map_or(0, |a| a.co2(
                sim.rules(),
                sim.world().game_speed(),
                false
            ))
        );
        assert_eq!(
            sim.world()
                .climate()
                .temperature_change(sim.rules(), sim.world().game_speed()),
            sim.world()
                .climate()
                .total_co2(sim.rules(), sim.world().game_speed()) as f32
                / 500.
        );
        if turn == 2 {
            assert_eq!(climate.first_consumption, Some(2));
            assert_eq!((account.previous, account.current), (0, 3));
            assert_eq!((climate.average_change, climate.worst_change), (1, 3));
            assert_eq!(climate.next_ice_loss_turns, Some(166));
            assert_eq!(climate.next_sea_rise_turns, Some(250));
        }
        let saved = serde_json::to_vec(sim.state()).unwrap();
        sim = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap());
    }
}

#[test]
fn climate_advanced_power_cells_discounts_unit_start_cost_and_upkeep() {
    let r = stock_rules();
    let (sim, _) = setup(|w, city| {
        {
            w.grant_tech(
                A,
                r.techs
                    .iter()
                    .find(|t| t.key == "advanced_power_cells")
                    .unwrap()
                    .kind,
            );
        };
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Oil.index()) as u16),
                4,
            );
        };
        economy::complete_item(w, city, Train(UnitKind::Infantry));
        for _ in 0..4 {
            economy::power::settle(w, A);
        }
    });
    let c = sim.state().climate();
    let a = c.account(A).unwrap();
    assert_eq!(
        a.fuels[0].total,
        Consumption {
            raw_q8: 512,
            weighted_q8: 256
        }
    );
    assert_eq!(c.unit_emissions, 1960);
    assert_eq!(a.co2(r, sim.state().game_speed(), false), 1);
}

#[test]
fn climate_carbon_recapture_requires_civic_and_awards_repeatable_negative_emissions() {
    let r = stock_rules();
    let project = r
        .projects
        .iter()
        .find(|p| p.key == "carbon_recapture")
        .unwrap();
    let item = Project(project.kind);
    let (sim, city) = setup(industrial);
    assert_eq!(
        economy::can_produce(r, sim.state(), city, item),
        Err("missing prerequisite civic")
    );
    let (mut sim, city) = setup(|w, city| {
        industrial(w, city);
        {
            w.grant_civic(A, project.prereq_civic.unwrap())
        };
    });
    for n in 1..=2 {
        set(&mut sim, city, item);
        assert_eq!(credit(&mut sim, city, 40_000), Some(item));
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            sim.world().climate().account(A).map_or(0, |a| a.co2(
                sim.rules(),
                sim.world().game_speed(),
                false
            )),
            -50 * n
        );
        assert_eq!(view.player().diplomatic_favor, 30 * n);
        assert_eq!(
            sim.state().climate().account(A).unwrap().captured,
            50_000 * n
        );
    }
}
