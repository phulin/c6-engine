//! Branches of the default Trajan/Qin Duel. Check all accepted orders
//! against a reconstructed runtime and every transition after a checkpoint.
use super::*;
use c6_core::{CivicKind, UnitKind};
use c6_rules::{
    MilitaryFormation::{Army, Corps},
    training::Training,
};
use c6_sim::{CultureOrder, DiplomacyOrder};

fn name(unit: UnitId, name: &str) -> Command {
    Command::Unit(UnitOrder::NameUnit {
        unit,
        name: name.into(),
    })
}

fn rename(city: CityId, name: &str) -> Command {
    Command::City(CityOrder::NameCity {
        city,
        name: name.into(),
    })
}

fn merge(primary: UnitId, reinforcement: UnitId) -> Command {
    Command::Unit(UnitOrder::MergeUnits {
        primary,
        reinforcement,
    })
}

fn replay(sim: &mut Simulator, cmd: Command) {
    let mut copy = checkpoint(sim);
    assert_eq!(
        sim.execute(A, cmd.clone()).unwrap(),
        copy.execute(A, cmd).unwrap()
    );
    assert!(sim.state() == copy.state());
}

fn reject(sim: &mut Simulator, cmd: Command) {
    let before = sim.snapshot();
    assert!(sim.execute(A, cmd).is_err());
    assert!(sim.state() == &before);
}

fn veteran(w: &mut WorldMut<'_>, unit: UnitId, promotions: [&str; 2]) {
    for key in promotions {
        promote(w, unit, key);
    }
    w.edit_unit(unit, |u| {
        u.level = 2;
        u.xp = 45;
    });
}

fn unlock(w: &mut WorldMut<'_>) {
    let p = w.player_mut(A).unwrap();
    p.civics.insert(CivicKind::Nationalism.index());
    p.civics.insert(CivicKind::Mobilization.index());
}

fn sea(s: &GameState) -> (PlotId, PlotId) {
    let b = s.board();
    let available = |p| {
        b.is_navigable_water(p)
            && b.owner(p).is_none()
            && !s.units().iter().any(|(_, u)| u.plot == p)
    };
    (0..b.plot_count())
        .find_map(|n| {
            let p = PlotId::new(n as u32);
            if !available(p) {
                return None;
            }
            let q = b
                .geometry()
                .neighborhood(p, 1)
                .find(|&q| q != p && available(q))?;
            Some((p, q))
        })
        .unwrap()
}

#[test]
fn deck_slots_block_both_merge_directions_including_empty_and_promoted_carriers() {
    let (mut sim, (a, b, planes)) = duel(|w, _, _| {
        unlock(w);
        let (p, q) = sea(w.state());
        let a = spawn_at(w, A, UnitKind::AircraftCarrier, p);
        let b = spawn_at(w, A, UnitKind::AircraftCarrier, q);
        veteran(w, b, ["flight_deck", "hangar_deck"]);
        let planes = [a, a, b, b, b, b].map(|id| plane(w, A, UnitKind::Fighter, Base::Carrier(id)));
        (a, b, planes)
    });
    replay(&mut sim, name(b, "Augustus"));
    assert_eq!(
        c6_sim::combat::air::carrier_capacity(sim.rules(), sim.state(), view(&sim).actor(), a),
        Some((2, 2))
    );
    assert_eq!(
        c6_sim::combat::air::carrier_capacity(sim.rules(), sim.state(), view(&sim).actor(), b),
        Some((4, 4))
    );
    for (primary, other) in [(a, b), (b, a)] {
        assert!(!view(&sim).can_merge_units(primary, other));
        reject(&mut sim, merge(primary, other));
    }
    for (n, id) in planes.into_iter().enumerate() {
        assert_eq!(
            view(&sim)
                .own_unit(id)
                .and_then(|_| sim.state().flight(id))
                .unwrap()
                .base,
            Base::Carrier(if n < 2 { a } else { b })
        );
        replay(&mut sim, Command::Unit(UnitOrder::Delete { unit: id }));
    }
    assert_eq!(
        c6_sim::combat::air::carrier_capacity(sim.rules(), sim.state(), view(&sim).actor(), a),
        Some((0, 2))
    );
    assert_eq!(
        c6_sim::combat::air::carrier_capacity(sim.rules(), sim.state(), view(&sim).actor(), b),
        Some((0, 4))
    );
    reject(&mut sim, merge(a, b));
    assert_eq!(
        sim.state()
            .units()
            .get(b)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(b)),
        Some("Augustus")
    );
}

#[test]
fn names_depend_on_earned_levels_and_current_visibility() {
    let r = stock_rules();
    let (mut sim, (rome, qin, unit, band, foreign)) = duel(|w, rome, qin| {
        let plot = w.state().cities().get(rome).unwrap().plot;
        let unit = spawn_at(w, A, UnitKind::Warrior, plot);
        veteran(w, unit, ["battlecry", "tortoise"]);
        w.edit_unit(unit, |u| {
            u.level = 1;
            u.xp = 45;
        });
        let kind = r
            .units
            .iter()
            .find(|d| d.promotion_class == c6_rules::UnitClass::RockBand)
            .unwrap()
            .kind;
        let band = spawn_at(w, A, kind, plot);
        let target = w.state().cities().get(qin).unwrap().plot;
        let foreign = spawn_at(w, B, UnitKind::Warrior, target);
        veteran(w, foreign, ["battlecry", "tortoise"]);
        w.edit_city(qin, |c| c.name = "新城".into());
        (rome, qin, unit, band, foreign)
    });
    assert!(!c6_sim::progression::can_name_unit(
        sim.rules(),
        sim.state(),
        view(&sim).actor(),
        unit
    ));
    reject(&mut sim, name(unit, "Too Early"));
    reject(&mut sim, name(foreign, "Foreign"));
    reject(&mut sim, rename(qin, "Foreign"));
    assert!(view(&sim).own_city(rome).is_some());
    assert!(!view(&sim).own_city(qin).is_some());
    replay(&mut sim, rename(rome, "新城"));
    assert_eq!(
        sim.state()
            .cities()
            .get(rome)
            .filter(|c| c.owner == view(&sim).actor() || view(&sim).is_visible(c.plot))
            .map(|c| c.name.as_str()),
        Some("新城")
    );
    replay(&mut sim, rename(rome, "新城"));
    assert_eq!(
        sim.state()
            .cities()
            .get(rome)
            .filter(|c| c.owner == view(&sim).actor() || view(&sim).is_visible(c.plot))
            .map(|c| c.name.as_str()),
        Some("新城 1")
    );
    let promotion = r
        .promotions
        .iter()
        .find(|p| p.key == "commando")
        .unwrap()
        .kind;
    replay(
        &mut sim,
        Command::Unit(UnitOrder::PromoteUnit { unit, promotion }),
    );
    assert!(c6_sim::progression::can_name_unit(
        sim.rules(),
        sim.state(),
        view(&sim).actor(),
        unit
    ));
    assert!(view(&sim).own_unit(unit).unwrap().movement.is_zero());
    reject(&mut sim, name(unit, ""));
    replay(&mut sim, name(unit, "Legio II"));
    reject(&mut sim, name(unit, "Legio III"));
    assert_eq!(
        sim.state()
            .units()
            .get(unit)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(unit)),
        Some("Legio II")
    );
    assert!(c6_sim::progression::can_name_unit(
        sim.rules(),
        sim.state(),
        view(&sim).actor(),
        band
    ));
    replay(&mut sim, name(band, "The Seven Hills"));
    reject(
        &mut sim,
        Command::Culture(CultureOrder::NameBand {
            unit: band,
            name: "Again".into(),
        }),
    );
    assert_eq!(
        sim.state()
            .units()
            .get(band)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(band)),
        Some("The Seven Hills")
    );
    let enemy = PlayerView::from_simulator(&sim, B).unwrap();
    assert_eq!(
        sim.state()
            .units()
            .get(unit)
            .filter(|u| u.owner == B
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), enemy.player(), u))
            .and_then(|_| sim.state().unit_name(unit)),
        None
    );
    assert_eq!(
        sim.state()
            .units()
            .get(band)
            .filter(|u| u.owner == B
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), enemy.player(), u))
            .and_then(|_| sim.state().unit_name(band)),
        None
    );
    assert_eq!(
        sim.state()
            .cities()
            .get(rome)
            .filter(|c| c.owner == B || enemy.is_visible(c.plot))
            .map(|c| c.name.as_str()),
        None
    );
    assert_eq!(
        sim.state()
            .cities()
            .get(qin)
            .filter(|c| c.owner == B || enemy.is_visible(c.plot))
            .map(|c| c.name.as_str()),
        Some("新城")
    );
}

#[test]
fn garrison_inherits_reinforcement_identity_then_a_named_army_keeps_its_own() {
    let (mut sim, (a, b, c, builder, ram)) = duel(|w, rome, _| {
        unlock(w);
        let home = w.state().cities().get(rome).unwrap().plot;
        let board = w.state().board();
        let mut neighbors = board
            .geometry()
            .neighborhood(home, 1)
            .filter(|&p| p != home && board.is_passable_land(p));
        let (p, q) = (neighbors.next().unwrap(), neighbors.next().unwrap());
        drop(neighbors);
        let a = spawn_at(w, A, UnitKind::Warrior, home);
        let b = spawn_at(w, A, UnitKind::Warrior, p);
        let c = spawn_at(w, A, UnitKind::Warrior, q);
        let builder = spawn_at(w, A, UnitKind::Builder, home);
        let ram = spawn_at(w, A, UnitKind::BatteringRam, p);
        w.link_escort(a, builder);
        w.link_escort(b, ram);
        veteran(w, b, ["battlecry", "commando"]);
        veteran(w, c, ["tortoise", "amphibious"]);
        w.edit_unit(b, |u| {
            u.hp = 43;
            u.movement = MovementPoints::ZERO;
        });
        w.edit_unit_grants(a, |g| g.training.insert(Training::Barracks));
        w.edit_unit_grants(b, |g| {
            g.training.insert(Training::Armory);
            g.experience_percent = 50;
        });
        (a, b, c, builder, ram)
    });
    replay(&mut sim, name(b, "Legio I"));
    replay(&mut sim, name(c, "Legio II"));
    assert!(view(&sim).can_merge_units(a, b));
    replay(&mut sim, merge(a, b));
    let survivor = view(&sim).own_unit(a).unwrap();
    assert_eq!(
        (survivor.formation, survivor.hp, survivor.level, survivor.xp),
        (Corps, 72, 2, 45)
    );
    assert_eq!(
        sim.state()
            .units()
            .get(a)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(a)),
        Some("Legio I")
    );
    assert_eq!(
        sim.state()
            .units()
            .get(b)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(b)),
        None
    );
    assert_eq!(
        view(&sim).formation_members(a).unwrap().collect::<Vec<_>>(),
        [a, builder]
    );
    assert!(view(&sim).own_unit(ram).unwrap().escort.is_none());
    assert_eq!(sim.runtime().units_at(survivor.plot).count(), 2);
    let grants = sim.state().unit_grants(a);
    assert!(grants.training.has(Training::Barracks) && grants.training.has(Training::Armory));
    assert_eq!(grants.experience_percent, 0);
    reject(&mut sim, merge(a, c));
    replay(&mut sim, merge(c, a));
    let army = view(&sim).own_unit(c).unwrap();
    assert_eq!(
        (army.formation, army.hp, army.promotions.count()),
        (Army, 86, 4)
    );
    assert_eq!(
        sim.state()
            .units()
            .get(c)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(c)),
        Some("Legio II")
    );
    assert!(view(&sim).own_unit(builder).unwrap().escort.is_none());
    assert_eq!(
        sim.runtime()
            .units_at(view(&sim).own_unit(builder).unwrap().plot)
            .count(),
        1
    );
}

#[test]
fn named_fleet_reinforcement_passes_its_name_to_an_armada() {
    let (mut sim, (a, b)) = duel(|w, _, _| {
        unlock(w);
        let (p, q) = sea(w.state());
        let a = spawn_at(w, A, UnitKind::Caravel, p);
        let b = spawn_at(w, A, UnitKind::Caravel, q);
        veteran(w, b, ["helmsman", "rutter"]);
        w.edit_unit(b, |u| u.formation = Corps);
        (a, b)
    });
    replay(&mut sim, name(b, "Classis"));
    replay(&mut sim, merge(a, b));
    assert_eq!(
        sim.state()
            .units()
            .get(a)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(a)),
        Some("Classis")
    );
    assert_eq!(view(&sim).own_unit(a).unwrap().formation, Army);
    assert_eq!(view(&sim).own_unit(a).unwrap().promotions.count(), 2);
}

#[test]
fn veteran_upgrade_keeps_name_and_rank_but_releases_escort() {
    let (mut sim, (unit, builder)) = duel(|w, rome, _| {
        let plot = w.state().cities().get(rome).unwrap().plot;
        let unit = spawn_at(w, A, UnitKind::Archer, plot);
        let builder = spawn_at(w, A, UnitKind::Builder, plot);
        w.link_escort(unit, builder);
        veteran(w, unit, ["volley", "arrow_storm"]);
        w.edit_unit(unit, |u| {
            u.formation = Corps;
            u.hp = 60;
        });
        w.edit_unit_grants(unit, |g| g.training.insert(Training::Barracks));
        (unit, builder)
    });
    replay(&mut sim, name(unit, "Sagittarii"));
    let old = *view(&sim).own_unit(unit).unwrap();
    replay(&mut sim, Command::Unit(UnitOrder::UpgradeUnit { unit }));
    assert!(
        sim.state()
            .units()
            .get(unit)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(unit))
            .is_none()
    );
    let (id, u) = view(&sim)
        .owned_units()
        .find(|(id, _)| *id != builder)
        .unwrap();
    assert_eq!(
        sim.state()
            .units()
            .get(id)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(id)),
        Some("Sagittarii")
    );
    assert_eq!(
        (u.hp, u.formation, u.level, u.xp, u.promotions),
        (60, Corps, 2, 45, old.promotions)
    );
    assert!(sim.state().unit_grants(id).training.has(Training::Barracks));
    assert!(view(&sim).own_unit(builder).unwrap().escort.is_none());
    reject(&mut sim, name(id, "Again"));
}

#[test]
fn levy_and_recall_recreate_experience_without_custom_names_or_training() {
    let (mut sim, old) = duel(|w, _, _| {
        w.set_met(A, C);
        w.add_envoys(A, C, 3);
        let p = w.state().players().get(C).unwrap();
        let plot = w.state().cities().get(p.capital).unwrap().plot;
        for id in p.units.clone() {
            w.remove_unit(id);
        }
        let old = spawn_at(w, C, UnitKind::Warrior, plot);
        veteran(w, old, ["battlecry", "commando"]);
        w.name_veteran(old, "Home Guard".into());
        w.edit_unit_grants(old, |g| g.training.insert(Training::Barracks));
        old
    });
    let saved = sim.state().units().get(old).unwrap().promotions;
    replay(
        &mut sim,
        Command::Diplomacy(DiplomacyOrder::Levy { city_state: C }),
    );
    let levy = &sim.state().diplomacy().levies()[0];
    let (id, expiry) = (levy.units[0], levy.expires);
    assert_eq!(
        sim.state()
            .units()
            .get(id)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(id)),
        None
    );
    assert_eq!(sim.state().unit_grants(id), Default::default());
    replay(&mut sim, name(id, "Auxilia"));
    let mut s = checkpoint(&sim).snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(expiry);
    c6_sim::diplomacy::settle_influence(&mut w, C);
    let returned = s.players().get(C).unwrap().units[0];
    let u = s.units().get(returned).unwrap();
    assert_eq!((u.level, u.xp, u.promotions), (2, 45, saved));
    assert_eq!(s.unit_name(returned), None);
    assert_eq!(s.unit_name(id), None);
    assert_eq!(s.unit_grants(returned), Default::default());
    assert!(s.diplomacy().levies().is_empty());
    let sim = Simulator::from_snapshot(s);
    assert!(checkpoint(&sim).state() == sim.state());
}
