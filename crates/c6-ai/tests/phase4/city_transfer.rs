use super::*;
use c6_core::{BuildingKind, DistrictId, DistrictKind};
use c6_core::{GovernmentKind, PolicyKind};
use c6_rules::{Leader, WorkKind};
use c6_sim::state::works::{Slot, Work};

fn district(key: &str) -> DistrictKind {
    stock_rules()
        .districts
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

fn building(key: &str) -> BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

fn set_leader(w: &mut WorldMut<'_>, owner: PlayerId, leader: Leader) {
    w.edit_player_facts(owner, |p| {
        p.leader = Some(leader);
    });
    w.edit_player(owner, |p| {
        for &unlock in &stock_rules().leader(Some(leader)).unwrap().unlocks {
            match unlock {
                c6_rules::Unlock::District(d, _) => {
                    p.unique_districts.insert(d.index());
                }
                c6_rules::Unlock::Building(b, _) => {
                    p.unique_buildings.insert(b.index());
                }
                _ => {}
            }
        }
    })
}

fn conquer(setup: impl FnOnce(&mut WorldMut<'_>, CityId)) -> (Simulator, CityId) {
    let (mut sim, (city, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        setup(w, city);
        w.edit_city(city, |c| c.hp = 1);
        w.set_war(A, B, true);
        (city, spawn(w, A, c6_core::UnitKind::Warrior, 7))
    });
    attack(&mut sim, attacker, 8);
    assert_eq!(sim.state().pending_capture().unwrap().city, city);
    assert_eq!(sim.state().cities().get(city).unwrap().owner, A);
    (sim, city)
}

fn insert(
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
    completed: bool,
) -> DistrictId {
    let defensible = stock_rules().district(kind).defensible;
    w.insert_district(c6_sim::state::District {
        id: DistrictId::NONE,
        city,
        kind,
        plot,
        construction_cost: 113,
        suspended_progress: 72,
        suspended_fraction: 0,
        repair_air_slots: 0,
        extra_regional_range: 0,
        extra_regional_production: 0,
        extra_regional_entertainment: 0,
        strikes_remaining: 0,
        last_damage_turn: None,
        completed,
        pillaged: false,
        hp: if defensible { 83 } else { 0 },
        max_hp: if defensible { 100 } else { 0 },
        outer_hp: 0,
        outer_max_hp: 0,
    })
}

#[test]
fn conquest_floors_survivors_and_the_ottoman_override_only_changes_conquest() {
    for (pop, expected) in [(1, 1), (2, 1), (3, 2), (5, 3), (12, 9), (13, 9)] {
        let (sim, city) = conquer(|w, id| w.edit_city(id, |c| c.population = pop));
        assert_eq!(sim.state().cities().get(city).unwrap().population, expected);
    }
    let (sim, city) = conquer(|w, id| {
        set_leader(w, A, Leader::Suleiman);
        w.edit_city(id, |c| c.population = 13);
    });
    assert_eq!(sim.state().cities().get(city).unwrap().population, 13);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let amenities = |s: &GameState| economy::city_net_amenities(sim.rules(), s, city);
    let delta = |s: &GameState| {
        c6_sim::diplomacy::loyalty::loyalty_per_turn_q8(
            c6_sim::World::from_parts(sim.rules(), s, sim.runtime()),
            city,
        )
    };
    let bonuses = (amenities(w.state()), delta(w.state()));
    w.edit_city(city, |c| c.original_owner = A);
    assert_eq!(amenities(w.state()), bonuses.0 - 1);
    assert_eq!(delta(w.state()), bonuses.1 - 4 * 256);
}

#[test]
fn unfinished_district_and_plaza_are_removed_from_city_arena_and_board() {
    let gov = building("gov_tall");
    let (sim, city) = conquer(|w, id| {
        insert(w, id, DistrictKind::HolySite, plot(9), false);
        insert(w, id, district("government"), PlotId::new(2 * 24 + 8), true);
        w.add_city_building(id, gov);
        w.edit_player(B, |p| {
            p.government_legacies
                .insert(GovernmentKind::Oligarchy.index());
            p.set_government(GovernmentKind::Autocracy);
            p.active_policies_mut().push(PolicyKind::OligarchicLegacy);
            p.last_policy_change = Some(1);
        });
    });
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert_eq!(c.districts.len(), 1);
    assert_eq!(
        s.players().get(A).unwrap().specialty_districts_constructed,
        0
    );
    assert!(!c.has_building(gov));
    let old = s.players().get(B).unwrap();
    assert!(
        !old.government_legacies
            .contains(GovernmentKind::Oligarchy.index())
    );
    assert!(!old.has_policy(PolicyKind::OligarchicLegacy));
    assert!(old.last_policy_change.is_none());
    assert_eq!(
        s.districts().iter().filter(|(_, d)| d.city == city).count(),
        1
    );
    for location in [plot(9), PlotId::new(2 * 24 + 8)] {
        assert!(s.board().district(location).is_none());
        assert_eq!(s.board().owner(location), Some(A));
    }
}

#[test]
fn surviving_district_keeps_its_cost_pillage_and_damage_across_civilizations() {
    let seowon = district("seowon");
    for (leader, source, target) in [
        (A, DistrictKind::Campus, seowon),
        (B, seowon, DistrictKind::Campus),
    ] {
        let (sim, city) = conquer(|w, id| {
            set_leader(w, leader, Leader::Seondeok);
            let site = insert(w, id, source, plot(9), true);
            w.edit_district(site, |d| d.pillaged = true);
            w.add_city_building(id, BuildingKind::Library);
        });
        let state = sim.state();
        let id = state.board().district(plot(9)).unwrap();
        let d = state.districts().get(id).unwrap();
        assert_eq!(
            (d.kind, d.construction_cost, d.suspended_progress),
            (target, 113, 0)
        );
        assert_eq!(
            state
                .players()
                .get(A)
                .unwrap()
                .specialty_districts_constructed,
            1
        );
        // Neither Campus nor Seowon defines HitPoints. GetMaxDamage
        // also gates outer defenses on a positive garrison capacity.
        assert_eq!((d.hp, d.max_hp, d.outer_hp, d.outer_max_hp), (0, 0, 0, 0));
        assert!(d.pillaged);
        assert!(
            state
                .cities()
                .get(city)
                .unwrap()
                .has_building(BuildingKind::Library)
        );
        assert_eq!(
            economy::production_cost_hundredths(
                sim.rules(),
                state,
                A,
                c6_sim::state::ProductionItem::RepairDistrict(id)
            ),
            2900
        );
    }
}

#[test]
fn encampment_and_ikanda_keep_garrison_damage_on_conversion() {
    let encampment = DistrictKind::Encampment;
    let ikanda = district("ikanda");
    for (leader, source, target) in [(A, encampment, ikanda), (B, ikanda, encampment)] {
        let (sim, _) = conquer(|w, id| {
            set_leader(w, leader, Leader::Shaka);
            insert(w, id, source, plot(10), true);
        });
        let state = sim.state();
        let d = state
            .districts()
            .get(state.board().district(plot(10)).unwrap())
            .unwrap();
        assert_eq!((d.kind, d.hp, d.max_hp), (target, 83, 100));
        assert_eq!((d.outer_hp, d.outer_max_hp), (0, 0));
    }
}

#[test]
fn buildings_follow_the_recipient_and_replaced_works_seek_an_open_slot() {
    let marae = building("marae");
    let (sim, city) = conquer(|w, id| {
        set_leader(w, A, Leader::Kupe);
        insert(w, id, DistrictKind::TheaterSquare, plot(9), true);
        w.add_city_building(id, BuildingKind::Amphitheater);
        w.edit_works(id, |works| {
            works.push(Work {
                relic: None,
                authorship: None,
                artifact: None,
                kind: WorkKind::Writing,
                creator: UnitId::new(51),
                slot: Slot {
                    city: id,
                    venue: c6_sim::state::works::Venue::Building(BuildingKind::Amphitheater),
                    index: 1,
                },
                movable_on: 15,
            })
        });
    });
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    assert!(c.has_building(marae));
    assert!(!c.has_building(BuildingKind::Amphitheater));
    assert!(c.works.is_empty());
    let capital = s.players().get(A).unwrap().capital;
    let work = s.cities().get(capital).unwrap().works[0];
    assert_eq!(
        work.slot,
        Slot {
            city: capital,
            venue: c6_sim::state::works::Venue::Building(BuildingKind::Palace),
            index: 0
        }
    );
    assert_eq!(work.creator, UnitId::new(51));
}

#[test]
fn combat_destroys_palace_works_before_choosing_the_largest_unoccupied_successor() {
    let (sim, city) = conquer(|w, id| {
        for (x, pop, occupied) in [(12, 9, true), (16, 5, false), (20, 5, false)] {
            let seat = found(w, B, x);
            w.edit_city(seat, |c| {
                c.population = pop;
                c.occupied = occupied;
            });
        }
        w.edit_works(id, |works| {
            works.push(Work {
                relic: None,
                authorship: None,
                artifact: None,
                kind: WorkKind::Art,
                creator: UnitId::new(42),
                slot: Slot {
                    city: id,
                    venue: c6_sim::state::works::Venue::Building(BuildingKind::Palace),
                    index: 0,
                },
                movable_on: 8,
            })
        });
    });
    let s = sim.state();
    let former = s.cities().get(city).unwrap();
    assert!(former.works.is_empty());
    assert!(!former.has_building(BuildingKind::Palace));
    let seat = s.players().get(B).unwrap().capital;
    let c = s.cities().get(seat).unwrap();
    assert_eq!(c.plot, plot(16));
    assert!(c.has_building(BuildingKind::Palace));
    assert!(c.works.is_empty());
    assert!(
        !former
            .venues
            .contains(&c6_sim::state::works::Venue::Building(BuildingKind::Palace))
    );
}

#[test]
fn captured_palgums_and_navigation_schools_convert_both_ways_including_other_unique_replacements() {
    use Leader::{Hammurabi, Joao, Saladin};
    let palgum = building("palgum");
    let school = building("navigation_school");
    let madrasa = building("madrasa");
    for (from, to, old, new) in [
        (Hammurabi, Joao, palgum, BuildingKind::WaterMill),
        (Joao, Hammurabi, BuildingKind::WaterMill, palgum),
        (Joao, Hammurabi, school, BuildingKind::University),
        (Hammurabi, Joao, BuildingKind::University, school),
        (Saladin, Joao, madrasa, school),
        (Joao, Saladin, school, madrasa),
    ] {
        let (sim, city) = conquer(|w, id| {
            set_leader(w, A, to);
            set_leader(w, B, from);
            w.set_river(plot(8), c6_core::Direction::East);
            insert(w, id, DistrictKind::Campus, plot(9), true);
            w.add_city_building(id, BuildingKind::Library);
            w.add_city_building(id, old);
            w.edit_city(id, |c| {
                c.building_eras.push((old, c6_rules::Era::Classical))
            });
        });
        let c = sim.state().cities().get(city).unwrap();
        assert!(c.has_building(new), "{from:?} -> {to:?}");
        assert!(!c.has_building(old));
        assert!(c.building_eras.contains(&(new, c6_rules::Era::Classical)));
        assert!(!c.building_eras.iter().any(|&(k, _)| k == old));
    }
}

#[test]
fn district_slots_reuse_vacancies_and_skip_incomplete_sites_on_transfer() {
    let (sim, city) = conquer(|w, id| {
        let home = w.state().players().get(A).unwrap().capital;
        let vacancy = insert(w, home, DistrictKind::Campus, plot(3), true);
        insert(w, home, DistrictKind::HolySite, plot(1), true);
        w.remove_district(vacancy);
        insert(w, id, DistrictKind::HolySite, plot(9), false);
        insert(w, id, district("aerodrome"), PlotId::new(2 * 24 + 8), true);
    });
    let s = sim.state();
    let p = s.players().get(A).unwrap();
    let sites = &s.cities().get(city).unwrap().districts;
    assert_eq!(sites.len(), 2);
    assert_eq!(p.district_slot(sites[0]), Some(1));
    assert_eq!(p.district_slot(sites[1]), Some(3));
    assert_eq!(p.districts_in_slot_order().count(), 4);
    assert_eq!(
        s.players()
            .get(B)
            .unwrap()
            .districts_in_slot_order()
            .count(),
        0
    );
}
