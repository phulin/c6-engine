//! Coastal batteries facing carrier patrols and embarked siege formations.
use super::*;
use c6_core::UnitKind;
use c6_rules::{Feature, MilitaryFormation};
use c6_sim::combat::strikes::Site as StrikeSite;
use combat::strikes::Site;

fn kind(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|u| u.key == key)
        .unwrap()
        .kind
}

fn battery(w: &mut WorldMut<'_>, rome: CityId) -> (CityId, PlotId, PlotId) {
    let s = w.state();
    let b = s.board();
    let g = b.geometry();
    let (site, reef, deck) = g
        .in_radius(s.cities().get(rome).unwrap().plot, 30)
        .find_map(|(p, _)| {
            if !b.is_passable_land(p)
                || b.owner(p).is_some()
                || b.improvement(p).is_some()
                || b.natural_wonder(p).is_some()
                || s.cities().iter().any(|(_, c)| g.distance(c.plot, p) < 4)
            {
                return None;
            }
            let mut water = g.neighborhood(p, 1).filter(|&q| {
                b.is_navigable_water(q)
                    && b.owner(q).is_none()
                    && b.natural_wonder(q).is_none()
                    && b.terrain(q) == Terrain::Coast
                    && b.improvement(q).is_none()
            });
            Some((p, water.next()?, water.next()?))
        })
        .unwrap();
    w.set_feature(reef, Feature::Reef);
    w.set_feature(deck, Feature::None);
    let settler = spawn_at(w, A, UnitKind::Settler, site);
    let city = lifecycle::apply_found_city(w, A, settler, site, "Watch".into());
    w.edit_city(city, |c| {
        c.outer_max_hp = 400;
        c.outer_hp = 400;
        c.strikes_remaining = 1;
    });
    w.player_mut(A).unwrap().highest_ranged_strength = 85;
    (city, reef, deck)
}

#[test]
fn a_city_shot_removes_the_patrol_before_the_fleet_is_bombed() {
    let (mut sim, (city, reef, ship, ace, bomber)) = duel(|w, rome, _| {
        let (city, reef, deck) = battery(w, rome);
        let ship = spawn_at(w, B, kind("battleship"), reef);
        let carrier = spawn_at(w, B, UnitKind::AircraftCarrier, deck);
        let ace = plane(w, B, UnitKind::Fighter, Base::Carrier(carrier));
        w.patrol(ace, Some(reef));
        w.edit_unit(ace, |u| u.hp = 1);
        let bomber = plane(w, A, UnitKind::Bomber, Base::Center(city));
        (city, reef, ship, ace, bomber)
    });
    let v = view(&sim);
    let f = c6_sim::combat::air::forecast(sim.world(), v.actor(), bomber, reef).unwrap();
    assert_eq!(f.target, CombatTarget::Unit(ship));
    assert_eq!(f.visible_defense.interceptor, Some(ace));
    assert_eq!(f.combat.defender_strength, 90);
    assert!(f.from_interceptor > 0);
    assert!(
        v.iter_site_strikes(StrikeSite::City(city))
            .any(|id| id == ace)
    );
    assert!(v.forecast_strike(Site::City(city), ship).is_none());
    let hit = v.forecast_strike(Site::City(city), ace).unwrap();
    assert_eq!(hit.defender_strength, 100 + 3 - 10);
    let mut rng = sim.state().rng().gameplay;
    rng.below(12);
    sim.execute(
        A,
        Command::Combat(CombatOrder::Strike(StrikeSite::City(city), ace)),
    )
    .unwrap();
    assert_eq!(sim.state().rng().gameplay, rng);
    assert!(sim.state().flight(ace).is_none());
    assert_eq!(sim.state().units().get(ship).unwrap().hp, 100);
    let mut replay = checkpoint(&sim);
    for game in [&mut sim, &mut replay] {
        let v = view(game);
        let after = c6_sim::combat::air::forecast(game.world(), v.actor(), bomber, reef).unwrap();
        assert_eq!(after.visible_defense, Default::default());
        assert_eq!(after.from_interceptor, 0);
        assert_eq!(after.combat.defender_strength, 90);
        assert!(after.combat.attacker_strength > f.combat.attacker_strength);
        let mut rolls = game.state().rng().gameplay;
        let damage = combat::compute_damage(110, 90, rolls.below(12) as i32, 100);
        let retaliation = combat::compute_damage(90, 110, rolls.below(12) as i32, 100);
        game.execute(A, strike(bomber, reef, AttackMode::Bombard))
            .unwrap();
        assert_eq!(game.state().rng().gameplay, rolls);
        assert_eq!(
            game.state().units().get(ship).unwrap().hp,
            100 - damage as i16
        );
        assert_eq!(
            game.state().units().get(bomber).unwrap().hp,
            100 - retaliation as i16
        );
    }
    assert!(sim.state() == replay.state());
}

#[test]
fn reef_counts_for_a_ship_and_district_fire_ignores_the_embarked_drone_bonus() {
    for transport in [false, true] {
        let (mut sim, (city, reef, target)) = duel(|w, rome, _| {
            let (city, reef, _) = battery(w, rome);
            let k = if transport {
                kind("artillery")
            } else {
                kind("battleship")
            };
            let target = spawn_at(w, B, k, reef);
            if transport {
                let drone = spawn_at(w, B, kind("drone"), reef);
                w.link_escort(target, drone);
                w.edit_unit(drone, |u| u.embarked = true);
                w.edit_unit(target, |u| {
                    u.embarked = true;
                    u.formation = MilitaryFormation::Corps;
                    u.fuel_penalty = 5;
                    u.hp = 50;
                });
            }
            (city, reef, target)
        });
        let defender = PlayerView::from_simulator(&sim, B).unwrap();
        let home = sim.state().cities().get(city).unwrap().plot;
        let projected = defender
            .own_unit(target)
            .and_then(|u| defender.projected_site_return_at(target, home, u.plot))
            .unwrap();
        let f = view(&sim)
            .forecast_strike(Site::City(city), target)
            .unwrap();
        assert_eq!(f, projected);
        let expected = if transport {
            // The embarked rating includes the corps. Only fuel and wounds apply.
            defender.observed_weapon(target, AttackMode::Melee).unwrap() - 5 - 5
        } else {
            63
        };
        assert_eq!(f.defender_strength, expected);
        let mut rng = sim.state().rng().gameplay;
        let hit = combat::compute_damage(85, expected, rng.below(12) as i32, 100);
        let result = sim
            .trace_decision(
                A,
                Command::Combat(CombatOrder::Strike(StrikeSite::City(city), target)),
            )
            .unwrap();
        assert!(result.iter().any(
            |e| matches!(e,c6_sim::Observation::CombatResolved {outcome:c6_sim::combat::CombatOutcome{defender_damage,..},..} if *defender_damage==hit)
        ));
        assert_eq!(sim.state().rng().gameplay, rng);
        assert!(
            sim.runtime()
                .units_at(reef)
                .all(|id| id != target || hit < 100)
        );
    }
}

#[test]
fn danger_includes_an_attack_below_the_patrol_and_drops_after_return() {
    let (mut sim, (ace, reef)) = duel(|w, rome, _| {
        let (city, reef, _) = battery(w, rome);
        w.edit_city(city, |c| c.outer_hp = 0);
        let ace = plane(w, A, UnitKind::Fighter, Base::Center(city));
        w.patrol(ace, Some(reef));
        spawn_at(w, B, UnitKind::AircraftCarrier, reef);
        (ace, reef)
    });
    let danger = |s: &Simulator| {
        PlayerView::from_simulator(s, B)
            .unwrap()
            .spatial_queries(Default::default())
            .danger()[reef.index()]
    };
    assert_eq!(danger(&sim), 1);
    assert!(view(&sim).can_attack(ace, AttackMode::Ranged, reef));
    let mut branch = checkpoint(&sim);
    branch
        .execute(A, strike(ace, reef, AttackMode::Ranged))
        .unwrap();
    sim.execute(A, Command::Air(Order::Return { unit: ace }))
        .unwrap();
    assert_eq!(danger(&sim), 0);
    assert_eq!(sim.state().flight(ace).unwrap().patrol, None);
}

#[test]
fn pillaged_center_cannot_fire_even_if_outer_defenses_remain() {
    let (sim, (city, target)) = duel(|w, rome, _| {
        let (city, reef, _) = battery(w, rome);
        let id = w
            .state()
            .board()
            .district(w.state().cities().get(city).unwrap().plot)
            .unwrap();
        w.edit_district(id, |d| d.pillaged = true);
        (city, spawn_at(w, B, UnitKind::AircraftCarrier, reef))
    });
    assert!(
        view(&sim)
            .forecast_strike(Site::City(city), target)
            .is_none()
    );
    assert!(
        sim.validate(
            A,
            &Command::Combat(CombatOrder::Strike(StrikeSite::City(city), target))
        )
        .is_err()
    );
}
