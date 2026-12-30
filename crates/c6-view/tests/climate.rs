//! Global statistics stay public while identities and local damage respect sight.
use c6_core::ResourceKind;
use c6_core::{PlayerId, PlotId};
use c6_rules::{Leader, stock_rules};
use c6_sim::state::climate::{Consumption, Fuel};
use c6_sim::{SimRuntime, Simulator};
use c6_view::{
    PlayerView,
    climate::{Contributor, FuelFootprint},
};

#[test]
fn climate_screen_separates_historical_majors_from_current_fuel_users() {
    let r = stock_rules();
    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    let low = PlotId::new(697);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_flooded(low, true);
    {
        let c = w.climate_mut();
        c.phase = 6;
        c.next_ice_loss_turns = Some(10);
        c.next_sea_rise_turns = Some(10);
        for actor in [a, b] {
            c.account_mut(actor).fuels.push(Fuel {
                resource: ResourceKind::Oil,
                total: Consumption {
                    raw_q8: 768,
                    weighted_q8: 384,
                },
                turn: Consumption {
                    raw_q8: 256,
                    weighted_q8: 128,
                },
            });
        }
        c.account_mut(b).captured = 50000;
    };
    let rt = SimRuntime::rebuild(w.state());
    let v = PlayerView::new(c6_sim::World::from_parts(r, w.state(), &rt), b).unwrap();
    assert_eq!(v.flooded(low), None);
    let forecast = v.climate_forecast();
    assert_eq!(forecast.flooded_tiles, 1);
    assert_eq!(forecast.next_ice_loss_turns, Some(10));
    assert_eq!(forecast.ice_loss_percent, 70);
    assert_eq!(
        v.climate_contributors().collect::<Vec<_>>(),
        [
            Contributor {
                player: None,
                co2: 1
            },
            Contributor {
                player: Some(b),
                co2: -48
            },
        ]
    );
    assert_eq!(
        v.world_fuel_footprints().collect::<Vec<_>>(),
        [FuelFootprint {
            resource: ResourceKind::Oil,
            co2: 2,
            turn_co2: 0,
            turn_consumption: 2
        }]
    );
    w.set_met(a, b);
    w.set_alive(a, false);
    w.climate_mut().phase = 7;
    w.submerge_lowland(low);
    let rt = SimRuntime::rebuild(w.state());
    let v = PlayerView::new(c6_sim::World::from_parts(r, w.state(), &rt), b).unwrap();
    assert_eq!(v.climate_contributors().next().unwrap().player, Some(a));
    assert_eq!(v.world_co2(), -47);
    assert_eq!(v.world_fuel_footprints().next().unwrap().co2, 1);
    let forecast = v.climate_forecast();
    assert_eq!(forecast.flooded_tiles, 0);
    assert_eq!(forecast.submerged_tiles, 1);
    assert_eq!(forecast.ice_loss_percent, 85);
    assert_eq!(forecast.sea_level_cm, 350);
    assert_eq!(forecast.next_ice_loss_turns, None);
    assert_eq!(forecast.next_sea_rise_turns, None);
    assert_eq!(v.submerged(low), None);
}
