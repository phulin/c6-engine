use super::*;
use c6_core::UnitKind;
use c6_rules::{MilitaryFormation, training::Training};
use c6_sim::{MovementOrder, UnitOrder};

#[test]
fn permanent_training_is_class_specific_survives_departure_and_uses_the_units_own_hill() {
    for (wonder, kind_id, grant) in [
        ("Matterhorn", UnitKind::Warrior, Some(Training::Alpine)),
        ("Matterhorn", UnitKind::Missionary, None),
        ("Mount Everest", UnitKind::Warrior, None),
        (
            "Mount Everest",
            UnitKind::Missionary,
            Some(Training::Altitude),
        ),
        ("Matterhorn", UnitKind::Builder, None),
    ] {
        let (mut sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 17);
            w.set_natural_wonder(plot(5), kind(wonder));
            w.set_terrain(plot(7), Terrain::Grassland, true);
            let id = spawn(w, A, kind_id, 7);
            {
                w.set_unit_movement(id, MovementPoints::from_whole(3));
                w.set_unit_movement_start(id, w.unit(id).movement);
            };
            id
        });
        let strength = |sim: &Simulator| {
            combat::evaluate_unit_strength(
                sim.world(),
                u,
                true,
                AttackMode::Melee,
                None,
                plot(7),
                plot(8),
            )
        };
        let base = strength(&sim);
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: u,
                to: plot(6),
            }),
        )
        .unwrap();
        let step = movement::evaluate_step(sim.world(), u, plot(6), plot(7), false, false).unwrap();
        assert_eq!(
            step.cost,
            MovementPoints::from_whole(if grant.is_some() { 1 } else { 2 }),
            "{wonder} {kind_id:?}"
        );
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: u,
                to: plot(7),
            }),
        )
        .unwrap();
        let saved = serde_json::to_vec(sim.state()).unwrap();
        let sim = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap());
        let flags = sim.state().unit_grants(u).training;
        for t in [Training::Altitude, Training::Alpine] {
            assert_eq!(flags.has(t), grant == Some(t));
        }
        if kind_id == UnitKind::Warrior {
            assert_eq!(
                strength(&sim),
                base + 3 * i32::from(grant == Some(Training::Alpine))
            );
        }
    }
}

#[test]
fn corps_inherit_unique_abilities_upgrade_keeps_them_and_owner_change_reinitializes() {
    let r = stock_rules();
    let (mut sim, (primary, reinforcement)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        let primary = spawn(w, A, UnitKind::Warrior, 3);
        let reinforcement = spawn(w, A, UnitKind::Warrior, 4);
        {
            w.set_unit_experience_percent(primary, 25);
            w.add_unit_training(primary, Training::Timur);
        };
        {
            w.add_unit_training(reinforcement, Training::Alpine);
            w.add_unit_training(reinforcement, Training::Timur);
            w.add_unit_training(reinforcement, Training::JohnMonash);
        };
        {
            w.grant_civic(
                A,
                r.civics
                    .iter()
                    .find(|c| c.unlocks_formation == Some(MilitaryFormation::Corps))
                    .unwrap()
                    .kind,
            );
            w.grant_tech(A, c6_core::TechKind::IronWorking);
        };
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((c6_core::ResourceKind::Iron.index()) as u16),
                40,
            );
            w.set_gold(A, 100_000);
        };
        (primary, reinforcement)
    });
    sim.execute(
        A,
        Command::Unit(UnitOrder::MergeUnits {
            primary,
            reinforcement,
        }),
    )
    .unwrap();
    let grants = sim.state().unit_grants(primary);
    assert_eq!(grants.training.xp_bonus(), 100);
    assert_eq!(grants.experience_percent, 25);
    assert!(grants.training.has(Training::Alpine));
    assert_eq!(sim.state().unit_grants(reinforcement), Default::default());
    let mut s = sim.snapshot();
    {
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_movement(primary, MovementPoints::ONE);
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_acted(primary, false);
    };
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit: primary }))
        .unwrap();
    assert_eq!(sim.state().unit_grants(primary), Default::default());
    let primary = *sim.state().players().get(A).unwrap().units.last().unwrap();
    assert_eq!(
        sim.state().units().get(primary).unwrap().formation,
        MilitaryFormation::Corps
    );
    let upgraded = sim.state().unit_grants(primary);
    assert_eq!(upgraded.training, grants.training);
    // Original multiplier 1 + 100% permanent + 25% direct gives 2 whole points.
    assert_eq!(upgraded.experience_percent, 2);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_unit(primary, B);
    assert_eq!(state.unit_grants(primary), Default::default());
}
