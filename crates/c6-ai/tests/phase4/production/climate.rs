use super::*;
use c6_state::{
    ProductionOrder,
    climate::{Consumption, MapSize},
};

fn industrial(w: &mut WorldMut<'_>, city: CityId) {
    let (r, ids) = stock_rules();
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        w,
        &rt,
        city,
        District {
            kind: ids.industrial_zone,
            plot: plot(3),
        },
    );
}

#[test]
fn climate_charges_only_fuel_paid_and_keeps_unit_fractions_across_turns() {
    let (r, ids) = stock_rules();
    let (mut sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let other = found(w, B, 17);
        industrial(w, home);
        w.add_city_building(home, ids.factory);
        w.add_city_building(home, ids.coal_plant);
        w.edit_climate(|c| c.map_size = Some(MapSize::Duel));
        for (owner, city) in [(A, home), (B, other)] {
            w.edit_city(city, |c| {
                c.queue.push(ProductionOrder {
                    item: Train(ids.warrior),
                    cost: 100_000,
                    progress: 0,
                    fraction: 0,
                })
            });
            let mut p = w.player_mut(owner).unwrap();
            p.current_tech = Some(ids.rocketry);
            p.current_civic = Some(r.civics.last().unwrap().kind);
        }
        spawn(w, A, ids.infantry, 4);
        let mut p = w.player_mut(A).unwrap();
        p.strategic_stock[ids.oil.index()] = 2;
        p.strategic_stock[ids.coal.index()] = 1;
    });
    for turn in 1..=3 {
        sim.execute(A, Command::EndTurn).unwrap();
        sim.execute(B, Command::EndTurn).unwrap();
        let climate = sim.state().climate();
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(climate.power_emissions, 3280);
        assert_eq!(climate.unit_emissions, 980 * turn.min(2));
        let account = climate.account(A).unwrap();
        let oil = account
            .fuels
            .iter()
            .find(|f| f.resource == ids.oil)
            .unwrap();
        assert_eq!(oil.turn.weighted_q8, if turn == 3 { 0 } else { 128 });
        assert_eq!(oil.total.raw_q8, turn.min(2) * 256);
        assert_eq!(view.player_co2(), if turn == 1 { 3 } else { 5 });
        assert_eq!(view.world_co2(), view.player_co2());
        assert_eq!(view.temperature_change(), view.world_co2() as f32 / 500.);
        if turn == 2 {
            assert_eq!(climate.first_consumption, Some(2));
            assert_eq!((account.previous, account.current), (0, 3));
            assert_eq!((climate.average_change, climate.worst_change), (1, 3));
            assert_eq!(climate.next_ice_loss_turns, Some(166));
            assert_eq!(climate.next_sea_rise_turns, Some(250));
        }
        let saved = serde_json::to_vec(sim.state()).unwrap();
        sim = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap())
            .with_runtime_verification(true);
    }
}

#[test]
fn climate_advanced_power_cells_discounts_unit_start_cost_and_upkeep() {
    let (r, ids) = stock_rules();
    let (sim, _) = setup(|w, city| {
        let mut p = w.player_mut(A).unwrap();
        p.techs.insert(
            r.techs
                .iter()
                .find(|t| t.key == "advanced_power_cells")
                .unwrap()
                .kind
                .index(),
        );
        p.strategic_stock[ids.oil.index()] = 4;
        drop(p);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, Train(ids.infantry));
        for _ in 0..4 {
            economy::power::settle(r, w, A);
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
    assert_eq!(a.co2(r, false), 1);
}

#[test]
fn climate_carbon_recapture_requires_civic_and_awards_repeatable_negative_emissions() {
    let (r, _) = stock_rules();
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
        w.player_mut(A)
            .unwrap()
            .civics
            .insert(project.prereq_civic.unwrap().index());
    });
    for n in 1..=2 {
        set(&mut sim, city, item);
        assert_eq!(credit(&mut sim, city, 40_000), Some(item));
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.player_co2(), -50 * n);
        assert_eq!(view.player().diplomatic_favor, 30 * n);
        assert_eq!(
            sim.state().climate().account(A).unwrap().captured,
            50_000 * n
        );
    }
}
