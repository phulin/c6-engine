use super::*;
use c6_rules::UnitClass;
use c6_sim::state::congress::{Resolution, Target};

fn replay(sim: &mut Simulator, cmd: Command) {
    let mut copy = restore(sim.state());
    assert_eq!(
        sim.execute(A, cmd.clone()).unwrap(),
        copy.execute(A, cmd).unwrap()
    );
    assert_eq!(sim.state(), copy.state());
}

#[test]
fn causeway_monk_keeps_the_spear_in_a_corps_without_melee_advisory() {
    let causeway = c6_rules::natural::SITES
        .iter()
        .position(|(_, s)| s.adjacent_training == Some(Training::SpearOfFionn))
        .unwrap();
    let (mut sim, (primary, reinforcement, defender, mid)) = duel_on(
        |w, [from, mid, to]| {
            w.player_mut(A)
                .unwrap()
                .civics
                .insert(c6_core::CivicKind::Nationalism.index());
            let primary = spawn_at(w, A, kind("warrior_monk"), mid);
            let defender = spawn_at(w, B, kind("warrior"), from);
            let start = w
                .state()
                .board()
                .geometry()
                .neighbor(to, Direction::SouthEast)
                .unwrap();
            let site = w
                .state()
                .board()
                .geometry()
                .neighbor(to, Direction::NorthEast)
                .unwrap();
            w.set_natural_wonder(site, c6_core::NaturalWonderKind::new(causeway as u16));
            w.set_feature(start, Feature::None);
            w.set_terrain(start, Terrain::Grassland, false);
            let reinforcement = spawn_at(w, A, kind("warrior_monk"), start);
            w.congress_mut().resolutions.push(Resolution {
                support: true,
                target: Target::Units(UnitClass::Melee),
            });
            (primary, reinforcement, defender, to)
        },
        |b, [from, mid, to]| {
            !b.crosses_river(from, mid)
                && b.geometry().neighbor(to, Direction::NorthEast).is_some()
                && b.geometry()
                    .neighbor(to, Direction::SouthEast)
                    .is_some_and(|p| {
                        b.is_passable_land(p)
                            && b.natural_wonder(p).is_none()
                            && !b.has_goody(p)
                            && b.improvement(p).is_none()
                    })
        },
    );
    replay(
        &mut sim,
        Command::Movement(MovementOrder::MoveUnit {
            unit: reinforcement,
            to: mid,
        }),
    );
    assert!(
        sim.state()
            .unit_grants(reinforcement)
            .training
            .has(Training::SpearOfFionn)
    );
    assert!(
        !sim.state()
            .unit_grants(primary)
            .training
            .has(Training::SpearOfFionn)
    );
    replay(
        &mut sim,
        Command::Unit(UnitOrder::MergeUnits {
            primary,
            reinforcement,
        }),
    );
    assert!(
        sim.state()
            .unit_grants(primary)
            .training
            .has(Training::SpearOfFionn)
    );
    let reply = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .own_unit(primary)
        .and_then(|u| {
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .forecast_return_at(primary, defender, u.plot)
        })
        .unwrap();
    assert_eq!(reply.defender_strength, 40 + 10 + 5);
}

#[test]
fn robot_auto_veterancy_and_researched_upgrades_signal_once_without_combat_xp() {
    let r = stock_rules();
    let (mut sim, (unit, target)) = duel(|w, [from, _, to]| {
        let unit = spawn_at(w, A, kind("giant_death_robot"), from);
        spawn_at(w, B, kind("giant_death_robot"), to);
        intelligence(w);
        let tech = r
            .techs
            .iter()
            .find(|t| t.key == "cybernetics")
            .unwrap()
            .kind;
        w.player_mut(A).unwrap().set_current_tech(Some(tech));
        assert_eq!(
            c6_sim::progression::credit_science(w, A, 1_000_000),
            Some(tech)
        );
        (unit, to)
    });
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!((u.level, u.xp), (2, 0));
    let earned = promotion("gdr_bonus_movement");
    assert!(u.has_promotion(earned));
    assert_eq!(
        sim.state()
            .intelligence()
            .pending
            .iter()
            .filter(|i| i.kind == Gossip::LandPromotion(u.kind, earned))
            .count(),
        1
    );
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(c6_sim::progression::can_name_unit(
        sim.rules(),
        sim.state(),
        A,
        unit
    ));
    assert!(v.iter_legal_promotions(unit).next().is_none());
    replay(
        &mut sim,
        Command::Unit(UnitOrder::NameUnit {
            unit,
            name: "Vesta".into(),
        }),
    );
    replay(&mut sim, fire(unit, target));
    assert_eq!(sim.state().unit_name(unit), Some("Vesta"));
    assert_eq!(sim.state().units().get(unit).unwrap().xp, 0);
}

#[test]
fn training_abilities_filter_the_chassis_independently_of_combat_and_promotion_class() {
    use Training::*;
    let r = stock_rules();
    for (key, eligible) in [
        ("barbarian_horse_archer", [false, false, false, true, true]),
        ("ranger", [true, false, true, true, true]),
        ("spec_ops", [false, false, true, true, true]),
        ("heavy_chariot", [false, true, true, true, true]),
        ("warrior_monk", [false, false, false, false, true]),
        ("giant_death_robot", [false, false, false, false, false]),
    ] {
        let def = r.unit(kind(key));
        let accepted = [Barracks, Stable, Timur, Alpine, SpearOfFionn].map(|t| t.accepts(def));
        assert_eq!(accepted, eligible, "{key}");
        let mut flags = c6_rules::training::TrainingFlags::default();
        for grant in [Timur, JohnMonash, VijayaWimalaratne] {
            flags.train(grant, def);
        }
        assert_eq!(flags.xp_bonus(), if eligible[2] { 200 } else { 0 });
    }
}

#[test]
fn auto_veterancy_sets_level_once_without_a_promotion() {
    let (sim, ()) = duel(|w, _| intelligence(w));
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let id = spawn(
        &mut s.world_mut(&mut context),
        A,
        kind("giant_death_robot"),
        4,
    );
    let robot = s.units().get(id).unwrap();
    assert_eq!(
        (robot.level, robot.xp, robot.promotions.iter_ones().count()),
        (2, 0, 0)
    );
    assert_eq!(s.intelligence().pending, sim.state().intelligence().pending);
}
