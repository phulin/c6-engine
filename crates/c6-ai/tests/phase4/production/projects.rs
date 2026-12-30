use super::*;
use c6_core::ProjectKind;
use c6_core::{BeliefId, BuildingKind, ResourceKind};
use c6_rules::{GreatPersonClass as G, ProjectYield as Yield};

fn project(
    key: &str,
    extra: impl FnOnce(&mut WorldMut<'_>, CityId),
) -> (Simulator, CityId, ProjectKind) {
    let r = stock_rules();
    let def = r.projects.iter().find(|d| d.key == key).unwrap();
    let (mut sim, city) = setup(|w, city| {
        let district = District {
            kind: def.district,
            plot: plot(3),
        };
        economy::complete_item(w, city, district);
        extra(w, city);
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(
        view.iter_producible_items(city)
            .collect::<Vec<_>>()
            .contains(&Project(def.kind))
    );
    set(&mut sim, city, Project(def.kind));
    (sim, city, def.kind)
}

#[test]
fn conversion_uses_q8_rate_and_whole_price_cap_then_expires_at_next_build() {
    for (key, kind, rate, class) in [
        ("encampment_training", Yield::Gold, 38, G::General),
        ("harbor_shipping", Yield::Gold, 38, G::Admiral),
        ("commercial_hub_investment", Yield::Gold, 76, G::Merchant),
        ("campus_research_grants", Yield::Science, 38, G::Scientist),
        ("holy_site_prayers", Yield::Faith, 38, G::Prophet),
    ] {
        let (mut sim, city, k) = project(key, |_, _| {});
        let before = economy::city_yields(sim.rules(), sim.state(), city);
        assert_eq!(credit(&mut sim, city, 2000), None);
        assert_eq!(
            sim.state().cities().get(city).unwrap().project_yields_q8[kind as usize],
            20 * rate
        );
        assert_eq!(credit(&mut sim, city, 3000), Some(Project(k)));
        assert_eq!(
            sim.state().players().get(A).unwrap().project_completions(k),
            1
        );
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.project_yields_q8[kind as usize], 45 * rate);
        assert_eq!(c.production_overflow, 2500);
        let after = economy::city_yields(sim.rules(), sim.state(), city);
        let get = |y: c6_core::Yields| match kind {
            Yield::Faith => y.faith,
            Yield::Gold => y.gold,
            Yield::Science => y.science,
            Yield::Culture => y.culture,
        };
        assert_eq!(get(after) - get(before), 45 * rate * 100 / 256);
        assert_eq!(
            sim.state().players().get(A).unwrap().gp_points[class as usize],
            1000
        );
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        economy::settle_city_activation(&mut w, city);
        assert_eq!(
            w.state().cities().get(city).unwrap().project_yields_q8,
            [0; 4]
        );
    }
}

#[test]
fn festival_scales_price_and_three_point_awards_independently() {
    let (mut sim, city, k) = project("theater_square_festival", |w, _| {
        w.edit_player_facts(A, |p| {
            for i in 0..31 {
                p.civics.insert(c6_core::CivicKind::new(i as u16).index());
            }
        })
    });
    let progress = 3100 / sim.rules().civics.len() as i32;
    let price = (25 + 350 * progress / 100) * 100;
    assert_eq!(credit(&mut sim, city, price - 100), None);
    assert_eq!(credit(&mut sim, city, 100), Some(Project(k)));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(
        c.project_yields_q8[Yield::Culture as usize],
        price / 100 * 38
    );
    let points = sim.state().players().get(A).unwrap().gp_points;
    for class in [G::Artist, G::Musician, G::Writer] {
        assert_eq!(points[class as usize], (5 + 35 * progress / 100) * 100);
    }
}

#[test]
fn carnivals_grant_an_amenity_only_while_active_and_five_point_awards() {
    for key in ["carnival", "water_carnival"] {
        let (mut sim, city, k) = project(key, |w, _| {
            w.edit_player_facts(A, |facts| facts.leader = Some(c6_rules::Leader::Pedro))
        });
        let active = economy::city_net_amenities(sim.rules(), sim.state(), city);
        assert_eq!(credit(&mut sim, city, 2500), Some(Project(k)));
        assert_eq!(
            economy::city_net_amenities(sim.rules(), sim.state(), city),
            active - 1
        );
        let gp = sim.state().players().get(A).unwrap().gp_points;
        for class in [G::Artist, G::Musician, G::Writer, G::Merchant, G::Engineer] {
            assert_eq!(gp[class as usize], 500);
        }
        assert_eq!(gp.iter().sum::<i32>(), 2500);
    }
}

#[test]
fn logistics_bypasses_fuel_dispatch_and_switching_project_removes_power() {
    let r = stock_rules();
    let (mut sim, city, _) = project("industrial_zone_logistics", |w, city| {
        w.add_city_building(city, BuildingKind::Factory);
        w.add_city_building(city, BuildingKind::CoalPowerPlant);
        w.edit_player(A, |player| {
            player.strategic_stock[ResourceKind::Coal.index()] = 1
        });
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    economy::power::settle(&mut w, A);
    assert_eq!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Coal),
        1
    );
    assert!(w.state().cities().get(city).unwrap().fully_powered(r));
    sim = Simulator::from_snapshot(state);
    assert_eq!(credit(&mut sim, city, 1000), None);
    assert_eq!(
        sim.state().cities().get(city).unwrap().project_yields_q8,
        [0; 4]
    );
    let powered = economy::city_yields(r, sim.state(), city);
    set(&mut sim, city, Building(BuildingKind::Monument));
    assert!(!sim.state().cities().get(city).unwrap().fully_powered(r));
    assert_eq!(
        powered.production,
        economy::city_yields(r, sim.state(), city).production + 300
    );
}

#[test]
fn holy_site_prayers_adds_a_hundred_percentage_points_while_active() {
    let (mut sim, city, _) = project("holy_site_prayers", |w, city| {
        found(w, B, 9);
        let prophet = spawn(w, A, c6_core::UnitKind::GreatProphet, 3);
        c6_sim::progression::religion::apply_found_religion(
            w,
            A,
            prophet,
            city,
            BeliefId::Tithe,
            BeliefId::WorkEthic,
        );
    });
    let faith = sim.state().players().get(A).unwrap().religion.unwrap();
    let spread = |sim: &Simulator| {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        c6_sim::progression::religion::settle_pressure(&mut w, A);
        w.state()
            .city_at_plot(plot(9))
            .unwrap()
            .1
            .pressure_q8(faith)
    };
    assert_eq!(spread(&sim), 8 * 256);
    set(&mut sim, city, Building(BuildingKind::Monument));
    assert_eq!(spread(&sim), 4 * 256);
}
