use super::*;
use PlayerKind::{CityState as Minor, Major};
use c6_core::{BuildingKind, UnitKind};
use c6_rules::{CityState, Leader};
use c6_sim::CityOrder;
use c6_sim::diplomacy::loyalty::loyalty_per_turn_q8;
use c6_sim::state::ProductionItem::{Building, Unit as Train};

fn building(key: &str) -> c6_core::BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}
fn base(w: &mut WorldMut<'_>, identity: CityState) -> CityId {
    let city = found(w, A, 2);
    found(w, B, 15);
    found(w, C, 21);
    w.edit_player(C, |player| player.city_state = Some(identity));
    w.set_met(A, C);
    w.add_envoys(A, C, 3);
    city
}
fn fill(w: &mut WorldMut<'_>, city: CityId, first: &str) {
    w.edit_city(city, |c| {
        for key in [first, "armory", "military_academy"] {
            c.buildings.insert(building(key).index());
        }
    });
}

#[test]
fn ngazargamu_discounts_gold_and_faith_for_non_civilian_land_units_only() {
    let r = stock_rules();
    let d = PlayerId::new(3);
    let (mut sim, city) = scenario(&[Major, Major, Minor, Minor], |w| {
        let home = base(w, CityState::Ngazargamu);
        found(w, d, 9);
        w.edit_player(d, |player| player.city_state = Some(CityState::Lahore));
        w.set_met(A, d);
        w.add_envoys(A, d, 3);
        fill(w, home, "stable");
        // Purchase quotes require a legal training site and unlocked units.
        w.set_terrain(plot(1), Terrain::Coast, false);
        w.edit_player(A, |player| player.set_gold(6400));
        let kind = r
            .districts
            .iter()
            .find(|d| d.role == c6_rules::DistrictRole::Aerodrome)
            .unwrap()
            .kind;
        economy::complete_item(
            w,
            home,
            c6_sim::state::ProductionItem::District {
                kind,
                plot: plot(3),
            },
        );
        let resource = r.unit(UnitKind::Bomber).prereq_resource.unwrap();
        w.edit_player(A, |player| player.strategic_stock[resource.index()] = 20);
        home
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let nihang = r
        .units
        .iter()
        .find(|u| u.city_state_unlock == Some(CityState::Lahore))
        .unwrap()
        .kind;
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Unit(nihang),
            c6_sim::economy::Currency::Faith
        ),
        Some(8000)
    );
    assert_eq!(
        view.purchase_cost(
            city,
            Train(UnitKind::BatteringRam),
            c6_sim::economy::Currency::Gold
        ),
        None
    );
    // Record the progression-scaled faith price before unlocking the gold purchases.
    let mut state = sim.snapshot();
    {
        let mut context = c6_sim::SimRuntime::setup();
        let mut world = state.world_mut(&mut context);
        world.edit_player_facts(A, |player| {
            for kind in [UnitKind::BatteringRam, UnitKind::Galley, UnitKind::Bomber] {
                player
                    .techs
                    .insert(r.unit(kind).prereq_tech.unwrap().index());
            }
        })
    }
    sim = Simulator::from_snapshot(state);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Unit(nihang),
            c6_sim::economy::Currency::Faith
        ),
        Some(8500)
    );
    for (k, percent) in [
        (UnitKind::Warrior, 40),
        (UnitKind::BatteringRam, 40),
        (UnitKind::Builder, 100),
        (UnitKind::Galley, 100),
        (UnitKind::Bomber, 100),
    ] {
        let full = i64::from(r.unit(k).cost) * 4;
        let price = full * percent / 100;
        assert_eq!(
            view.purchase_cost(city, Train(k), c6_sim::economy::Currency::Gold),
            Some((price - price % 5) * 100),
            "price for {}",
            r.unit(k).key
        );
    }
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city,
            item: Train(UnitKind::Warrior),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().gold, 400);
}

#[test]
fn preslav_counts_active_tiers_locally_and_handles_ordu_and_ties() {
    let r = stock_rules();
    for first in ["barracks", "stable", "ordu"] {
        let (sim, city) = scenario(&[Major, Major, Minor], |w| {
            let city = base(w, CityState::Preslav);
            fill(w, city, first);
            city
        });
        let value = |s: &GameState| {
            loyalty_per_turn_q8(
                c6_sim::World::from_parts(r, s, &SimRuntime::rebuild(s)),
                city,
            )
        };
        let mut s = sim.snapshot();
        let full = value(&s);
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_city(city, |c| {
                c.pillaged_buildings.insert(building("armory").index());
            });
        let damaged = value(&s);
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .add_envoys(B, C, 3);
        assert_eq!(damaged - value(&s), 4 * 256);
        assert_eq!(full - damaged, 2 * 256);
    }
}

#[test]
fn valletta_makes_walls_faith_only_and_uses_replacement_costs() {
    let r = stock_rules();
    for (key, cost) in [
        ("ancient_walls", 8000),
        ("tsikhe", 26000),
        ("granary", 13000),
    ] {
        let kind = building(key);
        let (mut sim, city) = scenario(&[Major, Major, Minor], |w| {
            let city = base(w, CityState::Valletta);
            if key == "tsikhe" {
                w.edit_player_facts(A, |p| {
                    p.leader = Some(Leader::Tamar);
                });
                w.edit_player(A, |p| {
                    p.unique_buildings.insert(kind.index());
                });
                w.edit_city(city, |c| {
                    c.buildings.insert(BuildingKind::AncientWalls.index());
                    c.buildings.insert(building("medieval_walls").index());
                    c.outer_max_hp = 200;
                    c.outer_hp = 200;
                });
            }
            w.edit_player(A, |p| {
                p.set_faith(cost);
            });
            if let Some(t) = r.building(kind).prereq_tech {
                w.edit_player_facts(A, |p| {
                    p.techs.insert(t.index());
                });
            }
            city
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.purchase_cost(
                city,
                c6_sim::state::ProductionItem::Building(kind),
                c6_sim::economy::Currency::Faith
            ),
            Some(cost)
        );
        if key != "granary" {
            assert_eq!(
                view.purchase_cost(city, Building(kind), c6_sim::economy::Currency::Gold),
                None
            );
        }
        let cmd = Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city,
            item: c6_sim::state::ProductionItem::Building(kind),
        });
        sim.execute(A, cmd.clone()).unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().faith, 0);
        assert!(sim.state().cities().get(city).unwrap().has_building(kind));
        assert!(sim.validate(A, &cmd).is_err());
    }
}

#[test]
fn valletta_unlocks_encampment_buildings_and_uses_base_cost_for_flood_barriers() {
    use c6_sim::state::{
        climate::Lowland,
        congress::{Resolution, Target},
    };
    let r = stock_rules();
    let (sim, city) = scenario(&[Major, Major, Minor], |w| {
        let city = base(w, CityState::Valletta);
        economy::complete_item(
            w,
            city,
            c6_sim::state::ProductionItem::District {
                kind: c6_core::DistrictKind::Encampment,
                plot: plot(3),
            },
        );
        w.set_lowland(plot(1), Lowland::OneMeter);
        w.set_lowland(plot(3), Lowland::TwoMeters);
        w.edit_player_facts(A, |p| {
            p.techs.insert(c6_core::TechKind::Computers.index());
            p.techs.insert(
                r.building(BuildingKind::Barracks)
                    .prereq_tech
                    .unwrap()
                    .index(),
            );
        });
        w.edit_player(A, |p| {
            p.set_faith(20_000);
        });
        city
    });
    let barrier = building("flood_barrier");
    for (b, price) in [(BuildingKind::Barracks, 18_000), (barrier, 16_000)] {
        let mut game = Simulator::from_snapshot(sim.snapshot());
        let view = PlayerView::from_simulator(&game, A).unwrap();
        assert_eq!(
            view.purchase_cost(
                city,
                c6_sim::state::ProductionItem::Building(b),
                c6_sim::economy::Currency::Faith
            ),
            Some(price)
        );
        game.execute(
            A,
            Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Faith,
                city,
                item: c6_sim::state::ProductionItem::Building(b),
            }),
        )
        .unwrap();
        assert_eq!(game.state().players().get(A).unwrap().faith, 20_000 - price);
    }
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_congress(|congress| {
            congress.resolutions.push(Resolution {
                target: Target::CityStates(CityState::Valletta.category()),
                support: false,
            })
        });
    let game = Simulator::from_snapshot(state);
    assert_eq!(game.state().suzerain(C), Some(A));
    let view = PlayerView::from_simulator(&game, A).unwrap();
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Building(BuildingKind::Barracks),
            c6_sim::economy::Currency::Faith
        ),
        None
    );
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Building(barrier),
            c6_sim::economy::Currency::Faith
        ),
        None
    );
}
