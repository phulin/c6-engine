//! Branches of the seed-one Duel with an Encampment two hexes from Qin.
//! The Roman approach borders both batteries, its support only the fort.
use super::*;
use c6_core::DistrictId;
use c6_rules::Leader;
use c6_sim::combat::{self, strikes::Site};
use c6_state::ProductionItem::{self, Building, District, RepairBuilding, RepairDistrict};

struct Front {
    city: CityId,
    fort: DistrictId,
    target: PlotId,
    approach: PlotId,
    support: PlotId,
}

fn checkpoint(s: GameState) -> Simulator {
    let bytes = bincode::serialize(&s).unwrap();
    let restored = bincode::deserialize(&bytes).unwrap();
    assert_eq!(s, restored);
    Simulator::from_snapshot(restored).with_runtime_verification(true)
}

fn stage<T>(
    tiers: usize,
    setup: impl FnOnce(&mut WorldMut<'_>, &Front) -> T,
) -> (Simulator, Front, T) {
    let (r, i) = stock_rules();
    let mut s = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
    .snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for owner in [A, B, C, PlayerId::new(3)] {
        let units = w.state().players().get(owner).unwrap().units.clone();
        for id in units {
            if w.state().units().get(id).unwrap().kind == i.settler {
                let p = lifecycle::can_found_city(r, w.state(), owner, id).unwrap();
                lifecycle::apply_found_city(r, i, &mut w, owner, id, p, String::new());
            } else if owner == A || owner == B {
                w.remove_unit(id);
            }
        }
    }
    w.set_met(A, B);
    w.set_war(A, B, true);
    let city = w.state().players().get(B).unwrap().capital;
    let center = w.state().cities().get(city).unwrap().plot;
    let b = w.state().board();
    let g = b.geometry();
    let (target, approach, support) = g
        .in_radius(center, 2)
        .filter(|&(p, d)| d == 2 && b.is_passable_land(p) && b.natural_wonder(p).is_none())
        .find_map(|(p, _)| {
            let land = || {
                g.neighborhood(p, 1)
                    .filter(|&q| q != p && b.is_passable_land(q))
            };
            let approach = land().find(|&q| g.distance(center, q) == 1)?;
            let support = land().find(|&q| g.distance(center, q) > 1)?;
            Some((p, approach, support))
        })
        .unwrap();
    w.transfer_territory(city, target);
    let rt = SimRuntime::rebuild(w.state());
    let walls = [i.ancient_walls, i.medieval_walls, i.renaissance_walls];
    w.player_mut(B).unwrap().insert_tech(i.bronze_working);
    for wall in walls {
        w.player_mut(B)
            .unwrap()
            .insert_tech(r.building(wall).prereq_tech.unwrap());
    }
    economy::complete_item(r, &mut w, &rt, city, Building(walls[0]));
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        District {
            kind: i.encampment,
            plot: target,
        },
    );
    let fort = w.state().board().district(target).unwrap();
    for level in 1..=tiers {
        if level > 1 {
            economy::complete_item(r, &mut w, &rt, city, Building(walls[level - 1]));
        }
        let d = w.state().districts().get(fort).unwrap();
        assert_eq!(
            (d.outer_hp, d.outer_max_hp),
            (level as i16 * 100, level as i16 * 100)
        );
    }
    let front = Front {
        city,
        fort,
        target,
        approach,
        support,
    };
    let data = setup(&mut w, &front);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(r, &mut w, &mut rt);
    (checkpoint(s), front, data)
}

fn melee(attacker: UnitId, plot: PlotId) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker,
        plot,
        mode: AttackMode::Melee,
    })
}

#[test]
fn support_checks_the_attacked_site_and_both_hits_consume_their_own_roll() {
    let (_, i) = stock_rules();
    for (tiers, kind, bypass, pct) in [
        (1, i.battering_ram, false, 100),
        (2, i.battering_ram, false, 15),
        (2, i.siege_tower, true, 15),
        (3, i.siege_tower, false, 15),
    ] {
        let (mut sim, f, unit) = stage(tiers, |w, f| {
            spawn_at(w, A, kind, f.support);
            spawn_at(w, A, i.spearman, f.approach)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let center = sim.state().cities().get(f.city).unwrap().plot;
        for p in [center, f.target] {
            let site = v.assault_site(p).unwrap();
            assert_eq!(site.allows_support, tiers < 3);
            assert_eq!(site.support.ram, tiers == 1);
            assert_eq!(site.support.tower, tiers <= 2);
            assert_eq!(
                site.support.allows(stock_rules().0.unit(kind).flags),
                bypass || pct == 100
            );
        }
        let attack = |p| {
            v.iter_legal_attacks(unit)
                .find(|a| a.target_plot == p)
                .unwrap()
                .forecast
        };
        let home = attack(center);
        assert_eq!(home.defender_damage, 1);
        assert_eq!(
            home.wall_damage,
            combat::compute_damage(home.attacker_strength, home.defender_strength, 6, 200) * 15
                / 100
        );
        let hit = attack(f.target);
        let raw =
            |roll| combat::compute_damage(hit.attacker_strength, hit.defender_strength, roll, 100);
        let inner = |roll| if bypass { raw(roll) } else { 1 };
        assert_eq!(
            (hit.defender_damage, hit.wall_damage),
            (inner(6), raw(6) * pct / 100)
        );
        let mut rng = sim.state().rng().gameplay;
        let reply = combat::compute_damage(
            hit.defender_strength,
            hit.attacker_strength,
            rng.below(12) as i32,
            100,
        );
        let hp = inner(rng.below(12) as i32);
        let wall = raw(rng.below(12) as i32) * pct / 100;
        let events = sim.execute(A, melee(unit, f.target)).unwrap().events;
        let actual = events.iter().find_map(|e| match e {
            GameEvent::CombatResolved {
                defender_damage,
                wall_damage,
                attacker_damage,
                ..
            } => Some((*defender_damage, *wall_damage, *attacker_damage)),
            _ => None,
        });
        assert_eq!(actual, Some((hp, wall, reply)));
        let s = sim.state();
        assert_eq!(s.rng().gameplay, rng);
        let d = s.districts().get(f.fort).unwrap();
        assert_eq!(
            (d.hp, d.outer_hp),
            (100 - hp as i16, d.outer_max_hp - wall as i16)
        );
        let c = s.cities().get(f.city).unwrap();
        assert_eq!((c.hp, c.outer_hp), (c.max_hp, c.outer_max_hp));
        assert_eq!(s.units().get(unit).unwrap().plot, f.approach);
    }
}

#[test]
fn qin_can_spend_each_battery_once_across_a_restart() {
    let (_, i) = stock_rules();
    let (mut sim, f, target) = stage(2, |w, f| {
        w.set_active_player(B);
        spawn_at(w, A, i.swordsman, f.approach)
    });
    let city = Command::Combat(CombatOrder::CityStrike {
        city: f.city,
        target,
    });
    let fort = Command::Combat(CombatOrder::DistrictStrike {
        district: f.fort,
        target,
    });
    for (site, cmd) in [(Site::City(f.city), city), (Site::District(f.fort), fort)] {
        let v = PlayerView::from_simulator(&sim, B).unwrap();
        let hit = v.forecast_strike(site, target).unwrap();
        assert!(hit.defender_damage > 0);
        let mut rng = sim.state().rng().gameplay;
        rng.below(12);
        sim.execute(B, cmd.clone()).unwrap();
        assert_eq!(sim.state().rng().gameplay, rng);
        sim = checkpoint(sim.snapshot());
        assert!(sim.validate(B, &cmd).is_err());
        assert!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .forecast_strike(site, target)
                .is_none()
        );
    }
}

#[test]
fn breach_pillages_the_fort_then_repairs_restore_the_district_before_its_buildings() {
    let (r, i) = stock_rules();
    let (mut sim, f, (unit, guard)) = stage(2, |w, f| {
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, f.city, Building(i.barracks));
        w.edit_district(f.fort, |d| {
            d.hp = 1;
            d.outer_hp = 0;
        });
        (
            spawn_at(w, A, i.musketman, f.approach),
            spawn_at(w, B, i.warrior, f.target),
        )
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let hit = v
        .iter_legal_attacks(unit)
        .find(|a| a.target_plot == f.target)
        .unwrap()
        .forecast;
    assert!(hit.pillaged && hit.wall_damage > 0);
    let events = sim.execute(A, melee(unit, f.target)).unwrap().events;
    assert!(events.iter().any(|e| matches!(e,
        GameEvent::CombatResolved { wall_damage, city_captured: None, .. }
            if *wall_damage > 0
    )));
    let s = sim.state();
    assert!(s.units().get(guard).is_none());
    assert_eq!(s.units().get(unit).unwrap().plot, f.target);
    let d = s.districts().get(f.fort).unwrap();
    assert!(d.pillaged && d.hp == 0 && d.last_damage_turn == Some(s.turn()));
    let c = s.cities().get(f.city).unwrap();
    assert_eq!((c.owner, c.outer_hp), (B, 200));
    assert!(c.has_building(i.barracks) && !c.has_operating_building(i.barracks));
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_active_player(B);
    let order = |item| Command::City(CityOrder::SetProduction { city: f.city, item });
    let mut sim = checkpoint(s);
    let repair = RepairDistrict(f.fort);
    assert!(sim.validate(B, &order(repair)).is_err());
    let mut s = sim.snapshot();
    s.world_mut(&mut log).remove_unit(unit);
    sim = checkpoint(s);
    let walls = ProductionItem::Project(
        r.projects
            .iter()
            .find(|d| d.repair_outer_defenses)
            .unwrap()
            .kind,
    );
    assert!(sim.validate(B, &order(walls)).is_err());
    for item in [repair, RepairBuilding(i.barracks), walls] {
        sim.execute(B, order(item)).unwrap();
        let mut s = sim.snapshot();
        let mut w = s.world_mut(&mut log);
        assert_eq!(
            economy::credit_production(r, &mut w, sim.runtime(), f.city, 50000),
            Some(item)
        );
        if item == repair {
            let turn = w.state().turn();
            w.set_turn(turn + 3);
        }
        sim = checkpoint(s);
    }
    let v = PlayerView::from_simulator(&sim, B).unwrap();
    let d = v.own_district(f.fort).unwrap();
    assert!(!d.pillaged && d.outer_hp == 200);
    assert!(
        sim.state()
            .cities()
            .get(f.city)
            .unwrap()
            .has_operating_building(i.barracks)
    );
    assert!(
        v.producible_items(f.city)
            .contains(&Building(i.renaissance_walls))
    );
}

#[test]
fn steel_replaces_both_wall_pools_preserving_distinct_damage_for_the_owner() {
    let (r, i) = stock_rules();
    let (sim, f, unit) = stage(2, |w, f| {
        w.edit_city(f.city, |c| c.outer_hp -= 40);
        w.edit_district(f.fort, |d| d.outer_hp -= 125);
        let tech = r.urban_defenses.unwrap().0;
        w.player_mut(B).unwrap().set_current_tech(Some(tech));
        assert_eq!(
            c6_sim::progression::credit_science(r, w, B, 1_000_000),
            Some(tech)
        );
        spawn_at(w, A, i.siege_tower, f.support);
        spawn_at(w, A, i.swordsman, f.approach)
    });
    let d = PlayerView::from_simulator(&sim, B)
        .unwrap()
        .own_district(f.fort)
        .unwrap();
    assert_eq!((d.outer_hp, d.outer_max_hp), (275, 400));
    let c = sim.state().cities().get(f.city).unwrap();
    assert_eq!((c.outer_hp, c.outer_max_hp), (360, 400));
    let center = PlayerView::from_simulator(&sim, B)
        .unwrap()
        .own_district_at(c.plot)
        .unwrap();
    assert_eq!((center.outer_hp, center.outer_max_hp), (360, 400));
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .own_district(center.id)
            .is_none()
    );
    let hit = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_legal_attacks(unit)
        .find(|a| a.target_plot == f.target)
        .unwrap()
        .forecast;
    let raw = combat::compute_damage(hit.attacker_strength, hit.defender_strength, 6, 100);
    assert_eq!(hit.defender_damage, raw - raw * (275 * 256 / 400) / 256);
}
