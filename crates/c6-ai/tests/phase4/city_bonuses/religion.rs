use super::super::collections;
use super::*;
use c6_core::{NaturalWonderKind, ReligionId};
use c6_sim::progression::{religion, works};
use c6_state::ProductionItem;

fn faith(w: &mut WorldMut<'_>, founder: PlayerId, holy_city: CityId) -> ReligionId {
    let (r, i) = stock_rules();
    w.insert_religion(c6_state::Religion {
        id: ReligionId::NONE,
        founder,
        holy_city,
        founder_belief: i.belief_tithe,
        follower_belief: r
            .beliefs
            .iter()
            .find(|d| d.key == "reliquaries")
            .unwrap()
            .id,
        worship: None,
        enhancer: None,
    })
}

#[test]
fn kandy_gives_one_relic_per_wonder_and_scales_only_faith_with_reliquaries() {
    let (r, i) = stock_rules();
    let (sim, home) = scenario(&[Major, Major, Minor, Minor], |w| {
        let home = found(w, A, 2);
        found(w, B, 18);
        faith(w, A, home);
        effect(w, C, CityState::Kandy);
        effect(w, PlayerId::new(3), CityState::Anshan);
        collections::venue(w, home, 3, "temple");
        for x in [7, 8] {
            w.set_natural_wonder(plot(x), NaturalWonderKind::new(0));
        }
        spawn(w, A, i.scout, 6);
        home
    });
    let city = sim.state().cities().get(home).unwrap();
    assert_eq!(city.works.len(), 1);
    let (y, t) = works::owner_output(r, sim.state(), city);
    assert_eq!((y.science, y.faith, t), (100, 1800, 24));
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_natural_wonder(plot(11), NaturalWonderKind::new(1));
    spawn(&mut w, A, i.scout, 10);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(r, &mut w, &mut rt);
    let city = w.state().cities().get(home).unwrap();
    assert_eq!(city.works.len(), 2);
    assert_ne!(city.works[0].relic, city.works[1].relic);
    w.add_envoys(B, C, 3);
    let (y, t) = works::owner_output(r, w.state(), w.state().cities().get(home).unwrap());
    assert_eq!((y.science, y.faith, t), (200, 2400, 48));
}

#[test]
fn kandy_cannot_bank_an_unplaced_relic_before_founding_a_capital() {
    let (r, i) = stock_rules();
    let (sim, home) = scenario(&[Major, Major, Minor], |w| {
        effect(w, C, CityState::Kandy);
        found(w, B, 18);
        w.set_natural_wonder(plot(8), NaturalWonderKind::new(0));
        spawn(w, A, i.scout, 7);
        let mut rt = SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(r, w, &mut rt);
        found(w, A, 2)
    });
    assert!(sim.state().cities().get(home).unwrap().works.is_empty());
}

#[test]
fn vatican_uses_foreign_majority_at_publication_and_anshan_grants_writing_science() {
    let (r, _) = stock_rules();
    let (mut sim, (home, near, far, rel, author)) = scenario(&[Major, Major, Minor, Minor], |w| {
        let home = found(w, A, 2);
        let near = found(w, B, 8);
        let far = found(w, B, 13);
        found(w, C, 17);
        found(w, PlayerId::new(3), 22);
        let rel = faith(w, B, far);
        w.edit_city(home, |c| c.found_religion(rel));
        effect(w, C, CityState::VaticanCity);
        effect(w, PlayerId::new(3), CityState::Anshan);
        (home, near, far, rel, collections::creator(w, 2, "sun_tzu"))
    });
    let pressures = |s: &Simulator| {
        [home, near, far].map(|id| s.state().cities().get(id).unwrap().pressure_q8(rel))
    };
    let before = pressures(&sim);
    collections::create(&mut sim, author);
    let after = pressures(&sim);
    assert_eq!(
        [0, 1, 2].map(|j| (after[j] - before[j]) / 256),
        [400, 400, 0]
    );
    let city = sim.state().cities().get(home).unwrap();
    assert_eq!(works::owner_output(r, sim.state(), city).0.science, 200);
}

#[test]
fn fez_credits_the_spreading_unit_owner_once_per_initiation_by_population() {
    let (r, i) = stock_rules();
    scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 2);
        let holy = found(w, B, 13);
        let rel = faith(w, B, holy);
        effect(w, C, CityState::Fez);
        let u = spawn(w, A, i.missionary, 3);
        w.edit_unit(u, |u| u.religion = Some(rel));
        w.edit_city(home, |c| c.population = 3);
        for _ in 0..2 {
            religion::apply_spread(r, w, u, home, rel);
            assert_eq!(w.state().players().get(A).unwrap().science_overflow, 6000);
            assert_eq!(w.state().players().get(B).unwrap().science_overflow, 0);
        }
    });
}

#[test]
fn jerusalem_upgrades_only_the_eligible_source_and_passive_pressure_gives_no_fez_science() {
    let (r, i) = stock_rules();
    for (has_site, active, rate) in [(true, true, 4), (true, false, 2), (false, true, 1)] {
        scenario(&[Major, Major, Minor, Minor], |w| {
            let home = found(w, A, 2);
            let target = found(w, B, 8);
            let holy = found(w, B, 21);
            let rel = faith(w, B, holy);
            w.edit_city(home, |c| c.found_religion(rel));
            if has_site {
                super::local::district(w, home, i.holy_site, 3);
            }
            if active {
                effect(w, C, CityState::Jerusalem);
            }
            effect(w, PlayerId::new(3), CityState::Fez);
            religion::settle_pressure(r, w, B);
            assert_eq!(
                w.state().cities().get(target).unwrap().pressure_q8(rel),
                rate * 256
            );
            assert_eq!(w.state().players().get(A).unwrap().science_overflow, 0);
        });
    }
}

#[test]
fn ayutthaya_uses_nominal_cost_once_and_skips_repairs() {
    let (r, i) = stock_rules();
    scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 2);
        found(w, B, 16);
        effect(w, C, CityState::Ayutthaya);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, home, ProductionItem::Building(i.monument));
        let grant = r.building(i.monument).cost * 10;
        assert_eq!(w.state().players().get(A).unwrap().culture_overflow, grant);
        w.pillage_building(home, i.monument);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, home, ProductionItem::RepairBuilding(i.monument));
        assert!(
            w.state()
                .cities()
                .get(home)
                .unwrap()
                .has_operating_building(i.monument)
        );
        assert_eq!(w.state().players().get(A).unwrap().culture_overflow, grant);
    });
}

#[test]
fn vatican_prefers_founded_faith_and_centers_pressure_on_the_activated_scientist() {
    let (_, i) = stock_rules();
    let (mut sim, (unit, first, other, target)) = scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 2);
        let holy = found(w, B, 18);
        let target = found(w, B, 9);
        let first = faith(w, A, home);
        let other = w.insert_religion(c6_state::Religion {
            id: ReligionId::NONE,
            founder: B,
            holy_city: holy,
            founder_belief: c6_core::BeliefId::NONE,
            follower_belief: i.belief_work_ethic,
            worship: None,
            enhancer: None,
        });
        w.edit_city(home, |c| c.found_religion(other));
        w.edit_city(target, |c| c.found_religion(other));
        effect(w, C, CityState::VaticanCity);
        super::local::district(w, home, i.campus, 3);
        let unit = collections::creator(w, 3, "euclid");
        w.edit_unit(unit, |u| u.charges = 1);
        (unit, first, other, target)
    });
    let before = sim.state().cities().get(target).unwrap().pressure_q8(other);
    sim.execute(A, Command::Unit(UnitOrder::ActivateGreatPerson { unit }))
        .unwrap();
    let city = sim.state().cities().get(target).unwrap();
    assert_eq!(city.pressure_q8(first), 400 * 256);
    assert_eq!(city.pressure_q8(other), before);
}

#[test]
fn grant_speed_scales_nominal_building_cost_and_total_initiation_science() {
    let (r, i) = stock_rules();
    assert_eq!(r.building(i.monument).cost, 60);
    for (speed, amount) in c6_rules::GameSpeed::ALL
        .into_iter()
        .zip([30, 40, 60, 90, 180])
    {
        scenario_at_speed(&[Major, Major, Minor, Minor], speed, |w| {
            let home = found(w, A, 2);
            let holy = found(w, B, 13);
            let rel = faith(w, B, holy);
            effect(w, C, CityState::Fez);
            effect(w, PlayerId::new(3), CityState::Ayutthaya);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(r, w, &rt, home, ProductionItem::Building(i.monument));
            let u = spawn(w, A, i.missionary, 3);
            w.edit_unit(u, |u| u.religion = Some(rel));
            w.edit_city(home, |c| c.population = 3);
            religion::apply_spread(r, w, u, home, rel);
            let p = w.state().players().get(A).unwrap();
            assert_eq!(
                (p.culture_overflow, p.science_overflow),
                (amount * 10, amount * 100)
            );
        });
    }
}
