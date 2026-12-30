//! Resolve a walled Qin settlement through commands on both sides of the
//! transaction. Each order runs again from the serialized pre-order state.
use super::*;
use crate::diplomacy::{conquest, deals::Order};
use crate::state::{
    StandingOrder,
    air::Base,
    diplomacy::{CitySettlement, Terms, WarCause},
};
use c6_core::{BuildingKind, UnitKind};
use c6_core::{DistrictId, MovementPoints};
use c6_rules::{DistrictRole, Era};

fn district(
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: c6_core::DistrictKind,
    plot: PlotId,
) -> DistrictId {
    economy::complete_item(w, city, ProductionItem::District { kind, plot });
    w.state().board().district(plot).unwrap()
}

fn repair() -> ProductionItem {
    ProductionItem::Project(
        stock_rules()
            .projects
            .iter()
            .find(|p| p.repair_outer_defenses)
            .unwrap()
            .kind,
    )
}

fn accept(sim: &mut Simulator, to: PlayerId, terms: Terms) {
    let from = sim.state().active_player();
    replay(sim, Command::Deal(Order::Offer { to, terms }));
    let mut s = sim.snapshot();
    s.world_mut(&mut crate::SimRuntime::setup())
        .set_active_player(to);
    *sim = ready(s);
    replay(sim, Command::Deal(Order::Accept { from }));
}

#[test]
fn returning_a_walled_occupation_restores_each_outer_pool_only_after_damage_is_clamped() {
    let r = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().plot;
    let fort = district(&mut w, city, c6_core::DistrictKind::Encampment, ring[0]);
    w.begin_war(ROME, CHINA, WarCause::Formal);
    w.set_active_player(ROME);
    w.set_city_hp(city, 1);
    let unit = spawn_unit(&mut w, ROME, UnitKind::Musketman, ring[3], None);
    let mut sim = ready(s);
    replay(&mut sim, attack(unit, center));
    replay(&mut sim, decide(city, CaptureDisposition::Keep));

    // Rome built walls during the occupation. Both sites have just
    // suffered different amounts of shelling when the peace talks start.
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_turn(15);
    economy::create_building(&mut w, city, BuildingKind::AncientWalls);
    w.set_city_combat_state(
        city,
        89,
        25,
        w.state().cities().get(city).unwrap().outer_max_hp,
        w.state().cities().get(city).unwrap().strikes_remaining,
    );
    w.set_district_hp(fort, 47);
    w.set_district_outer_walls(
        fort,
        0,
        w.state().districts().get(fort).unwrap().outer_max_hp,
    );
    w.set_district_last_damage_turn(fort, Some(15));
    for steel in [false, true] {
        let mut branch = s.clone();
        if steel {
            {
                branch
                    .world_mut(&mut context)
                    .grant_tech(CHINA, r.urban_defenses.unwrap().0)
            };
        }
        let mut sim = ready(branch);
        let mut terms = conquest::peace_terms(sim.state(), ROME, CHINA).unwrap();
        terms.peace.as_mut().unwrap()[0].settlement = CitySettlement::Return;
        accept(&mut sim, CHINA, terms);
        let s = sim.state();
        let c = s.cities().get(city).unwrap();
        let d = s.districts().get(fort).unwrap();
        assert_eq!(c.owner, CHINA);
        assert!(!c.occupied && c.has_building(BuildingKind::AncientWalls));
        assert_eq!((c.hp, d.hp, d.last_damage_turn), (89, 47, None));
        assert_eq!(
            (c.outer_hp, d.outer_hp),
            if steel { (325, 300) } else { (100, 100) }
        );
        assert_eq!(economy::can_produce(r, s, city, repair()).is_ok(), steel);
        assert_ne!(
            s.board().city_owner(s.units().get(unit).unwrap().plot),
            Some(city)
        );
        replay(&mut sim, decide(city, CaptureDisposition::Keep));
        if steel {
            replay(
                &mut sim,
                Command::City(CityOrder::Produce {
                    append: false,
                    city,
                    item: repair(),
                }),
            );
        }
    }
}

#[test]
fn a_gift_evacuation_reserves_the_last_base_and_wakes_the_expelled_guard() {
    let r = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().plot;
    let field = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Aerodrome)
        .unwrap()
        .kind;
    let base = district(&mut w, city, field, ring[0]);
    let lost = spawn_unit(&mut w, CHINA, UnitKind::Bomber, ring[0], None);
    w.base_aircraft(lost, Base::Aerodrome(base));
    let fighter = spawn_unit(&mut w, CHINA, UnitKind::Fighter, center, None);
    w.base_aircraft(fighter, Base::Center(city));
    let guard = spawn_unit(&mut w, CHINA, UnitKind::Warrior, center, None);
    let charge = spawn_unit(&mut w, CHINA, UnitKind::BatteringRam, center, None);
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Movement(MovementOrder::Escort { guard, charge }),
    );
    replay(
        &mut sim,
        Command::Movement(MovementOrder::FortifyUnit { unit: guard }),
    );
    let mut terms = Terms::default();
    terms.give.cities.push(city);
    accept(&mut sim, ROME, terms);
    let s = sim.state();
    assert_eq!(s.cities().get(city).unwrap().owner, ROME);
    assert_eq!(s.flight(fighter).unwrap().base, Base::Center(home));
    assert!(s.units().get(fighter).unwrap().movement.is_zero());
    assert!(s.units().get(lost).is_none());
    let u = s.units().get(guard).unwrap();
    assert_ne!(s.board().city_owner(u.plot), Some(city));
    assert_eq!(u.standing_order, StandingOrder::None);
    assert_eq!(s.units().get(charge).unwrap().plot, u.plot);
    assert!(s.escort_group(guard).members().any(|id| id == charge));
}

#[test]
fn elite_guard_and_tower_pay_the_rebuilt_city_road_only_if_the_attack_succeeds() {
    let r = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().plot;
    w.set_active_player(ROME);
    w.begin_war(ROME, CHINA, WarCause::Formal);
    w.set_era(ROME, Era::Modern);
    w.set_route(ring[3], RouteTier::Modern);
    assert_eq!(w.state().board().route_tier(center), RouteTier::Ancient);
    economy::create_building(&mut w, city, BuildingKind::AncientWalls);
    let guard = spawn_unit(&mut w, ROME, UnitKind::Musketman, ring[3], None);
    let charge = spawn_unit(&mut w, ROME, UnitKind::SiegeTower, ring[3], None);
    let defender = spawn_unit(&mut w, CHINA, UnitKind::Warrior, center, None);
    {
        for key in ["battlecry", "commando", "urban_warfare", "elite_guard"] {
            w.grant_unit_promotion(
                guard,
                r.promotions
                    .iter()
                    .find(|p| p.key == key)
                    .unwrap()
                    .kind
                    .index(),
            );
        }
        w.set_unit_attacks_remaining(guard, 2);
    };
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Movement(MovementOrder::Escort { guard, charge }),
    );
    for won in [false, true] {
        let mut s = sim.snapshot();
        let hp = if won {
            1
        } else {
            s.cities().get(city).unwrap().max_hp
        };
        s.world_mut(&mut context).set_city_hp(city, hp);
        let mut branch = ready(s);
        replay(&mut branch, attack(guard, center));
        let s = branch.state();
        assert_eq!(s.units().get(defender).is_none(), won);
        assert_eq!(
            s.board().route_tier(center),
            if won {
                RouteTier::Modern
            } else {
                RouteTier::Ancient
            }
        );
        for id in [guard, charge] {
            let u = s.units().get(id).unwrap();
            let before = sim.state().units().get(id).unwrap().movement;
            assert_eq!(u.plot, if won { center } else { ring[3] });
            assert_eq!(
                u.movement,
                before.spend(if won {
                    MovementPoints::HALF
                } else {
                    MovementPoints::ONE
                })
            );
        }
        if won {
            replay(&mut branch, decide(city, CaptureDisposition::Keep));
        }
    }
}

#[test]
fn a_fatal_assault_leaves_the_tower_in_place_with_its_movement() {
    let (mut s, city, ring) = grants::settlement();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().plot;
    w.set_active_player(ROME);
    w.begin_war(ROME, CHINA, WarCause::Formal);
    economy::create_building(&mut w, city, BuildingKind::AncientWalls);
    let guard = spawn_unit(&mut w, ROME, UnitKind::Warrior, ring[2], None);
    let charge = spawn_unit(&mut w, ROME, UnitKind::SiegeTower, ring[2], None);
    let defender = spawn_unit(&mut w, CHINA, UnitKind::Musketman, center, None);
    w.set_unit_hp(guard, 1);
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Movement(MovementOrder::Escort { guard, charge }),
    );
    let moves = sim.state().units().get(charge).unwrap().movement;
    replay(&mut sim, attack(guard, center));
    let s = sim.state();
    assert!(s.units().get(guard).is_none() && s.pending_capture().is_none());
    let tower = s.units().get(charge).unwrap();
    assert_eq!(
        (tower.plot, tower.movement, tower.escort),
        (ring[2], moves, None)
    );
    let c = s.cities().get(city).unwrap();
    assert!(c.hp < c.max_hp && c.owner == CHINA);
    assert_eq!(s.units().get(defender).unwrap().plot, center);
}
