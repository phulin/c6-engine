use super::*;
use c6_core::BuildingKind;
use c6_core::UnitKind;
use c6_rules::{PlantProject, disasters::accident_weight};
use c6_sim::state::ProductionItem::RepairBuilding;

fn plant(w: &mut WorldMut<'_>, city: CityId, kind: BuildingKind, x: u32) {
    let r = stock_rules();
    economy::complete_item(
        w,
        city,
        District {
            kind: c6_core::DistrictKind::IndustrialZone,
            plot: plot(x),
        },
    );
    w.add_city_building(city, BuildingKind::Factory);
    economy::complete_item(w, city, Building(kind));
    let owner = w.state().cities().get(city).unwrap().owner;
    {
        for k in [
            BuildingKind::CoalPowerPlant,
            BuildingKind::OilPowerPlant,
            BuildingKind::NuclearPowerPlant,
        ] {
            w.grant_tech(owner, r.building(k).prereq_tech.unwrap());
        }
    }
}

fn reactor(w: &mut WorldMut<'_>, city: CityId, age: u32) {
    plant(w, city, BuildingKind::NuclearPowerPlant, 3);
    w.set_reactor_ages(age);
}

fn project(create: Option<BuildingKind>) -> ProductionItem {
    Project(
        stock_rules()
            .projects
            .iter()
            .find(|def| match def.plant {
                Some(PlantProject::Recommission(_)) => create.is_none(),
                Some(PlantProject::Convert { create: target, .. }) => create == Some(target),
                _ => false,
            })
            .unwrap()
            .kind,
    )
}

#[test]
fn risk_uses_age_before_increment_and_fills_the_interval_between_storms_and_droughts() {
    let speed = c6_rules::GameSpeed::Standard;
    for (severity, minimum) in [
        (Severity::Minor, 10),
        (Severity::Major, 20),
        (Severity::Extreme, 30),
    ] {
        assert_eq!(
            accident_weight(Intensity::Minimal, severity, minimum - 1, speed),
            None
        );
        assert_eq!(
            accident_weight(Intensity::Minimal, severity, minimum, speed),
            Some(minimum)
        );
        assert_eq!(
            accident_weight(Intensity::Moderate, severity, minimum, speed),
            Some(0)
        );
        assert_eq!(
            accident_weight(Intensity::Hyperreal, severity, minimum + 1, speed),
            Some(1)
        );
    }
    let (mut sim, _) = prepared(|w, city| reactor(w, city, 10));
    let d = roll_round(&mut sim, |rng| rng.below(2000) == 20).unwrap();
    assert_eq!(d.source, Source::Drought);
    assert_eq!(sim.state().climate().disasters.reactors[0].age, 11);
    let d = roll_round(&mut sim, |rng| rng.below(2000) == 20).unwrap();
    assert_eq!(
        (d.source, d.severity),
        (Source::NuclearAccident, Severity::Minor)
    );
    assert_eq!(sim.state().fallout(plot(3)), 1);
    let site = sim.state().climate().disasters.reactors[0];
    assert_eq!((site.last_accident_turn, site.age), (Some(3), 12));
    let d = roll_round(&mut sim, |rng| rng.below(2000) == 20).unwrap();
    assert_eq!(d.source, Source::Drought);
    assert_eq!(sim.state().fallout(plot(3)), 0);
    assert_eq!(sim.state().climate().disasters.reactors[0].age, 13);
}

#[test]
fn catastrophic_accident_damages_the_industrial_zone_only_and_preserves_reactor_for_recommissioning()
 {
    let (mut sim, (city, unit, worker)) = prepared(|w, city| {
        reactor(w, city, 31);
        (
            city,
            spawn(w, A, UnitKind::Warrior, 3),
            spawn(w, A, UnitKind::Builder, 3),
        )
    });
    // Storms 20, minor 21, major 11, catastrophic 1. The district's
    // population roll is fourth. The land damage range has width 30.
    let d = roll_round(&mut sim, |rng| {
        if rng.below(2000) != 52 {
            return false;
        }
        for _ in 0..3 {
            rng.below(100);
        }
        if rng.below(100) >= 80 {
            return false;
        }
        rng.below(100);
        rng.below(100);
        rng.below(30) >= 20
    })
    .unwrap();
    assert_eq!(
        (d.source, d.severity, d.plot),
        (Source::NuclearAccident, Severity::Extreme, plot(3))
    );
    assert_eq!((d.population_lost, d.units_lost), (1, 1));
    let s = sim.state();
    assert_eq!(
        economy::building_progress_q8(
            s,
            s.cities().get(city).unwrap(),
            BuildingKind::NuclearPowerPlant
        ),
        360 * 256
    );
    assert_eq!(sim.state().fallout(plot(3)), 19);
    assert_eq!(sim.state().fallout(plot(2)), 0);
    assert!(sim.state().units().get(worker).is_none());
    assert!((51..=60).contains(&sim.state().units().get(unit).unwrap().hp));
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.has_building(BuildingKind::NuclearPowerPlant));
    assert!(!c.has_operating_building(BuildingKind::NuclearPowerPlant));
    let district = sim.state().board().district(plot(3)).unwrap();
    assert!(sim.state().districts().get(district).unwrap().pillaged);
    assert!(
        economy::can_produce(sim.state(), city, ProductionItem::RepairDistrict(district)).is_err()
    );
    // Recommissioning takes place at the city center, not in the zone.
    let order = project(None);
    set(&mut sim, city, order);
    assert_eq!(credit(&mut sim, city, 40000), Some(order));
    let site = sim.state().climate().disasters.reactors[0];
    assert_eq!((site.age, site.last_accident_turn), (0, Some(2)));
    assert!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .has_operating_building(BuildingKind::NuclearPowerPlant)
    );
    assert!(sim.state().districts().get(district).unwrap().pillaged);
    let s = sim.state();
    assert_eq!(
        economy::building_progress_q8(
            s,
            s.cities().get(city).unwrap(),
            BuildingKind::NuclearPowerPlant
        ),
        480 * 256
    );
    assert_eq!(sim.state().fallout(plot(3)), 19);
}

#[test]
fn major_accident_cannot_shorten_existing_fallout() {
    for (old, expected) in [(0, 9), (18, 17)] {
        let (mut sim, _) = prepared(|w, city| {
            reactor(w, city, 21);
            w.set_fallout(plot(3), old);
        });
        let d = roll_round(&mut sim, |rng| rng.below(2000) == 31).unwrap();
        assert_eq!(
            (d.source, d.severity),
            (Source::NuclearAccident, Severity::Major)
        );
        assert_eq!(sim.state().fallout(plot(3)), expected);
    }
}

#[test]
fn converting_a_pillaged_reactor_preserves_its_building_credit() {
    let kind = BuildingKind::NuclearPowerPlant;
    let (mut sim, city) = prepared(|w, city| {
        reactor(w, city, 28);
        w.pillage_building(city, kind);
        city
    });
    let order = project(Some(BuildingKind::OilPowerPlant));
    set(&mut sim, city, order);
    assert_eq!(credit(&mut sim, city, 30000), Some(order));
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert!(!c.has_building(kind));
    assert_eq!(economy::building_progress_q8(s, c, kind), 360 * 256);
}

#[test]
fn conversion_consumes_on_completion_and_rebuilding_starts_a_new_reactor() {
    let (mut sim, city) = prepared(|w, city| {
        reactor(w, city, 28);
        city
    });
    let mut old = BuildingKind::NuclearPowerPlant;
    for (new, cost) in [
        (BuildingKind::CoalPowerPlant, 20000),
        (BuildingKind::OilPowerPlant, 30000),
        (BuildingKind::NuclearPowerPlant, 40000),
    ] {
        let order = project(Some(new));
        assert!(economy::can_produce(sim.state(), city, project(Some(old))).is_err());
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(
            view.iter_producible_items(city)
                .collect::<Vec<_>>()
                .contains(&order)
        );
        set(&mut sim, city, order);
        assert_eq!(credit(&mut sim, city, cost - 100), None);
        assert!(sim.state().cities().get(city).unwrap().has_building(old));
        assert_eq!(credit(&mut sim, city, 100), Some(order));
        let c = sim.state().cities().get(city).unwrap();
        assert!(!c.has_building(old));
        assert!(c.has_operating_building(new));
        old = new;
    }
}

#[test]
fn ordinary_repairs_preserve_risk_but_city_transfer_registers_a_fresh_plant() {
    let (mut sim, city) = prepared(|w, city| {
        reactor(w, city, 27);
        w.set_reactor_accident_turn(0, Some(1));
        w.pillage_building(city, BuildingKind::NuclearPowerPlant);
        city
    });
    let repair = RepairBuilding(BuildingKind::NuclearPowerPlant);
    let cost = economy::production_cost_hundredths(sim.state(), A, repair);
    set(&mut sim, city, repair);
    assert_eq!(credit(&mut sim, city, cost), Some(repair));
    let reactor = sim.state().climate().disasters.reactors[0];
    assert_eq!((reactor.age, reactor.last_accident_turn), (27, Some(1)));
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_city(city, B);
    let sim = Simulator::from_snapshot(state);
    let reactor = sim
        .state()
        .climate()
        .disasters
        .reactors
        .iter()
        .find(|r| r.city == city)
        .unwrap();
    assert_eq!((reactor.age, reactor.last_accident_turn), (0, None));
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .remove_city(city);
    assert!(state.climate().disasters.reactors.is_empty());
}

#[test]
fn accident_candidates_group_by_severity_then_registration_not_city_order() {
    for (ticket, expected, severity) in [
        (20, 16, Severity::Minor),
        (31, 3, Severity::Minor),
        (42, 16, Severity::Major),
        (43, 3, Severity::Major),
    ] {
        let (mut sim, _) = prepared(|w, city| {
            let other = w.state().players().get(B).unwrap().cities[0];
            plant(w, other, BuildingKind::NuclearPowerPlant, 16);
            plant(w, city, BuildingKind::NuclearPowerPlant, 3);
            w.set_reactor_ages(21);
        });
        let d = roll_round(&mut sim, |rng| rng.below(2000) == ticket).unwrap();
        assert_eq!(
            (d.source, d.plot, d.severity),
            (Source::NuclearAccident, plot(expected), severity)
        );
        for site in &sim.state().climate().disasters.reactors {
            assert_eq!(
                site.last_accident_turn,
                (site.plot == plot(expected)).then_some(2)
            );
        }
    }
}

#[test]
fn climate_accords_require_membership_and_consume_the_correct_plant_at_completion() {
    use c6_rules::CompetitionKind::ClimateAccords;
    use c6_sim::state::congress::{Competition, Entrant, Stage};
    let r = stock_rules();
    let order = |k| {
        Project(
            r.projects
                .iter()
                .find(|d| d.plant == Some(PlantProject::Decommission(k)))
                .unwrap()
                .kind,
        )
    };
    for k in [
        BuildingKind::CoalPowerPlant,
        BuildingKind::OilPowerPlant,
        BuildingKind::NuclearPowerPlant,
    ] {
        let item = order(k);
        let (mut sim, city) = prepared(|w, city| {
            plant(w, city, k, 3);
            w.pillage_building(city, k);
            assert!(economy::can_produce(w.state(), city, item).is_err());
            w.propose_competition(Competition {
                preceding_emergencies: 0,
                kind: ClimateAccords,
                stage: Stage::Active,
                start: 1,
                end: 31,
                entrants: vec![Entrant {
                    player: B,
                    score: 0,
                }],
            });
            assert!(economy::can_produce(w.state(), city, item).is_err());
            w.add_competition_entrant_at(
                0,
                Entrant {
                    player: A,
                    score: 0,
                },
            );
            city
        });
        let available = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_producible_items(city)
            .collect::<Vec<_>>();
        for target in [
            BuildingKind::CoalPowerPlant,
            BuildingKind::OilPowerPlant,
            BuildingKind::NuclearPowerPlant,
        ] {
            assert_eq!(available.contains(&order(target)), target == k);
        }
        set(&mut sim, city, item);
        assert_eq!(credit(&mut sim, city, 39900), None);
        assert!(sim.state().cities().get(city).unwrap().has_building(k));
        let score = |s: &Simulator| {
            s.state()
                .congress()
                .competition(ClimateAccords)
                .unwrap()
                .score(A)
        };
        assert_eq!(score(&sim), Some(0));
        // The final turn of production cannot spend the building after the
        // competition has ended, even if the queue was loaded from a save.
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_competition_stage_at(0, Stage::Completed);
        let mut expired = Simulator::from_snapshot(state);
        assert_ne!(credit(&mut expired, city, 100), Some(item));
        assert!(expired.state().cities().get(city).unwrap().has_building(k));
        assert_eq!(score(&expired), Some(0));
        assert_eq!(credit(&mut sim, city, 100), Some(item));
        assert_eq!(score(&sim), Some(100));
        assert!(!sim.state().cities().get(city).unwrap().has_building(k));
        assert!(sim.state().climate().disasters.reactors.is_empty());
        assert!(economy::can_produce(sim.state(), city, item).is_err());
    }
}
