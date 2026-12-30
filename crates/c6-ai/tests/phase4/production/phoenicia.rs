use super::*;
use c6_core::{BuildingKind, DistrictKind, TechKind, UnitKind};
use c6_rules::{Channel, GovernorKind as G, Leader, TargetKind, WorkKind};
use c6_sim::state::works::{Slot, Venue, Work};
use c6_sim::{
    modifiers::{self, EvalContext},
    movement,
};

fn dido(w: &mut WorldMut<'_>) {
    let r = stock_rules();
    let leader = r.leader(Some(Leader::Dido)).unwrap();
    let p = w.player_mut(A).unwrap();
    p.leader = Some(Leader::Dido);
    p.unique_units.insert(leader.unit(UnitKind::Galley).index());
    p.unique_districts
        .insert(leader.district(DistrictKind::Harbor).index());
}

fn port(w: &mut WorldMut<'_>, city: CityId, x: u32, pillaged: bool) {
    let r = stock_rules();
    w.set_terrain(plot(x), Terrain::Coast, false);
    let kind = r
        .leader(Some(Leader::Dido))
        .unwrap()
        .district(DistrictKind::Harbor);
    economy::complete_item(
        w,
        city,
        District {
            kind,
            plot: plot(x),
        },
    );
    if pillaged {
        w.edit_district(w.state().board().district(plot(x)).unwrap(), |d| {
            d.pillaged = true
        });
    }
}

fn relocation() -> ProductionItem {
    let r = stock_rules();
    let kind = r
        .leader(Some(Leader::Dido))
        .unwrap()
        .move_capital_project
        .unwrap();
    let def = r.project(kind);
    assert_eq!(
        (def.collection_index, def.cost, def.progress_target_percent),
        (22, 100, Some(1500))
    );
    Project(kind)
}

#[test]
fn relocation_moves_palace_works_home_and_conquest_target_but_only_evicts_foreign_governors_from_old_capital()
 {
    let r = stock_rules();
    let item = relocation();
    let (mut sim, (old, new, third, minor)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            dido(w);
            w.set_continent(plot(2), 1);
            w.set_continent(plot(7), 2);
            let old = found(w, A, 2);
            let new = found(w, A, 7);
            let third = found(w, A, 12);
            found(w, B, 17);
            let minor = found(w, C, 22);
            for (city, x) in [(old, 3), (new, 8), (third, 13)] {
                port(w, city, x, false)
            }
            w.edit_works(old, |works| {
                works.push(Work {
                    relic: None,
                    authorship: None,
                    artifact: None,
                    kind: WorkKind::Writing,
                    creator: UnitId::new(80),
                    slot: Slot {
                        city: old,
                        venue: Venue::Building(BuildingKind::Palace),
                        index: 0,
                    },
                    movable_on: 11,
                })
            });
            w.assign_governor(A, G::Pingala, old);
            w.assign_governor(B, G::Amani, old);
            w.assign_governor(A, G::Victor, new);
            (old, new, third, minor)
        },
    );
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!view.iter_city_projects(old).any(|p| p == item));
    assert!(view.iter_city_projects(new).any(|p| p == item));
    assert!(view.iter_city_projects(third).any(|p| p == item));
    set(&mut sim, new, item);
    assert!(economy::can_produce(r, sim.state(), third, item).is_err());
    assert_eq!(credit(&mut sim, new, 1_000_000), Some(item));
    let s = sim.state();
    let p = s.players().get(A).unwrap();
    assert_eq!(
        (p.capital, p.original_capital, p.home_continent),
        (new, new, Some(2))
    );
    let from = s.cities().get(old).unwrap();
    let to = s.cities().get(new).unwrap();
    assert!(
        !from.is_original_capital
            && !from.has_building(BuildingKind::Palace)
            && from.works.is_empty()
    );
    assert!(to.is_original_capital && to.has_operating_building(BuildingKind::Palace));
    assert_eq!(to.building_plot(BuildingKind::Palace), Some(to.plot));
    assert_eq!(
        to.works[0].slot,
        Slot {
            city: new,
            venue: Venue::Building(BuildingKind::Palace),
            index: 0
        }
    );
    assert_eq!(to.works[0].movable_on, 11);
    assert!(p.governor_assignments.contains(&old));
    let posts = &s.players().get(B).unwrap().governor_assignments;
    assert!(!posts.contains(&old) && p.governor_assignments.contains(&new));
    assert_eq!(s.players().get(C).unwrap().original_capital, minor);
    let floor = |city| {
        modifiers::sum_i32(
            r,
            s,
            TargetKind::City,
            Channel::LoyaltyFloor,
            &EvalContext::for_city(A, city),
        )
    };
    assert_eq!((floor(old), floor(new)), (0, 100));
    assert!(economy::can_produce(r, s, new, item).is_err());
    assert!(economy::can_produce(r, s, third, item).is_ok());

    // Only ownership of the new original capital can grant domination.
    for (id, owner, winner) in [(old, B, None), (new, C, None), (new, B, Some(B))] {
        let mut after = sim.snapshot();
        after
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .transfer_city(id, owner);
        assert_eq!(
            lifecycle::evaluate_victory(&after).map(|v| v.winner),
            winner
        );
        assert_eq!(
            economy::can_produce(r, &after, third, item).is_ok(),
            id == old
        );
    }
    set(&mut sim, old, item);
    assert_eq!(credit(&mut sim, old, 1_000_000), Some(item));
    assert_eq!(sim.state().players().get(A).unwrap().original_capital, old);
    assert_eq!(
        sim.state().cities().get(old).unwrap().works[0].slot.city,
        old
    );
}

#[test]
fn relocation_rejects_conquest_and_inactive_or_missing_cothon() {
    let r = stock_rules();
    let item = relocation();
    let (sim, sites) = scenario(&[PlayerKind::Major; 2], |w| {
        dido(w);
        found(w, A, 2);
        let bare = found(w, A, 7);
        let damaged = found(w, A, 12);
        port(w, damaged, 13, true);
        found(w, B, 22);
        let conquered = found(w, B, 17);
        w.transfer_city(conquered, A);
        port(w, conquered, 18, false);
        [bare, damaged, conquered]
    });
    for id in sites {
        assert!(economy::can_produce(r, sim.state(), id, item).is_err());
    }
}

#[test]
fn cothon_local_production_distinguishes_settlers_ships_and_land_units() {
    let r = stock_rules();
    let bireme = r.leader(Some(Leader::Dido)).unwrap().unit(UnitKind::Galley);
    for (kind, pillaged, expected) in [
        (bireme, false, 1500),
        (UnitKind::Settler, false, 1500),
        (UnitKind::Warrior, false, 1000),
        (UnitKind::Settler, true, 1000),
    ] {
        let (mut sim, city) = setup(|w, city| {
            dido(w);
            w.player_mut(A)
                .unwrap()
                .techs
                .insert(TechKind::Sailing.index());
            w.edit_city(city, |c| c.population = 3);
            port(w, city, 3, pillaged);
        });
        set(&mut sim, city, Train(kind));
        assert_eq!(credit(&mut sim, city, 1000), None);
        assert_eq!(work(&sim, city), (expected, 0));
    }
}

#[test]
fn cothon_heals_ships_on_other_tiles_of_its_city_only() {
    let (mut sim, ships) = scenario(&[PlayerKind::Major; 2], |w| {
        dido(w);
        found(w, B, 21);
        let player = w.player_mut(A).unwrap();
        player.set_current_tech(Some(TechKind::Sailing));
        player.set_current_civic(Some(stock_rules().civics.last().unwrap().kind));
        [3, 9, 15].map(|x| {
            let city = found(w, A, x);
            w.edit_city(city, |c| {
                c.queue.push(c6_sim::state::ProductionOrder {
                    item: Train(UnitKind::Warrior),
                    cost: 4000,
                    progress: 0,
                    fraction: 0,
                })
            });
            w.set_terrain(plot(x - 1), Terrain::Coast, false);
            if x != 15 {
                port(w, city, x + 1, x == 9)
            }
            let unit = spawn(w, A, UnitKind::Galley, x - 1);
            w.edit_unit(unit, |u| u.hp = 10);
            unit
        })
    });
    sim.execute(A, Command::EndTurn).unwrap();
    crate::finish_recovery_round(&mut sim);
    assert_eq!(
        ships.map(|id| sim.state().units().get(id).unwrap().hp),
        [100, 30, 30]
    );
}

#[test]
fn plaza_capacity_counts_owned_tiers_and_only_an_operating_district_accelerates_districts() {
    let r = stock_rules();
    for pillaged in [false, true] {
        let (mut sim, city) = setup(|w, city| {
            dido(w);
            w.player_mut(A)
                .unwrap()
                .techs
                .insert(TechKind::Writing.index());
            w.edit_city(city, |c| c.population = 5);
            economy::complete_item(
                w,
                city,
                District {
                    kind: DistrictKind::Government,
                    plot: plot(3),
                },
            );
            for key in ["gov_tall", "gov_spies", "gov_military"] {
                let k = r.buildings.iter().find(|b| b.key == key).unwrap().kind;
                w.add_city_building(city, k);
                if pillaged {
                    w.pillage_building(city, k)
                }
            }
            if pillaged {
                w.edit_district(w.state().board().district(plot(3)).unwrap(), |d| {
                    d.pillaged = true
                });
            }
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.trade_capacity(), if pillaged { 3 } else { 4 });
        set(
            &mut sim,
            city,
            District {
                kind: DistrictKind::Campus,
                plot: plot(1),
            },
        );
        credit(&mut sim, city, 1000);
        assert_eq!(work(&sim, city), (if pillaged { 1000 } else { 1500 }, 0));
    }
}

#[test]
fn settler_crosses_shores_normally_and_gains_two_sight_and_moves_only_at_sea() {
    let r = stock_rules();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        dido(w);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Shipbuilding.index());
        w.set_terrain(plot(7), Terrain::Coast, false);
        spawn(w, A, UnitKind::Settler, 6)
    });
    for x in [7, 8] {
        let plan = movement::prepare_step(sim.world(), A, unit, plot(x)).unwrap();
        assert_eq!(plan.cost, MovementPoints::ONE);
        let path = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .spatial_queries()
            .route(unit, plot(x))
            .unwrap()[0];
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) }),
        )
        .unwrap();
        let u = sim.state().units().get(unit).unwrap();
        assert_eq!(u.movement, path.remaining);
        assert_eq!(u.embarked, x == 7);
        assert_eq!(
            c6_sim::visibility::sight_range(r, sim.state(), u),
            r.unit(UnitKind::Settler).sight as u32 + if x == 7 { 2 } else { 0 }
        );
        assert_eq!(
            movement::max_movement(r, sim.state(), unit),
            MovementPoints::from_whole(if x == 7 { 4 } else { 2 })
        );
    }
}
