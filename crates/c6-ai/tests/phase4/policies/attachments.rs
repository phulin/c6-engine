use super::*;
use c6_core::UnitKind;
use c6_sim::combat::{CombatTarget, evaluate_unit_strength};
use c6_sim::state::ProductionItem;

#[test]
fn public_transport_pays_once_at_reservation_and_measures_appeal_after_removal() {
    let r = stock_rules();
    let neighborhood = r
        .districts
        .iter()
        .find(|d| d.key == "neighborhood")
        .unwrap()
        .kind;
    let policy = r
        .policies
        .iter()
        .find(|p| p.key == "public_transport")
        .unwrap();
    for (active, farm, damaged, appeal, reward) in [
        (true, true, false, 2, 20000),
        (true, true, true, 2, 20000),
        (true, false, false, 2, 0),
        (false, true, false, 2, 0),
        (true, true, false, -1, 0),
        (true, true, false, 0, 0),
    ] {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            w.player_facts_mut(A)
                .unwrap()
                .civics
                .insert(policy.prereq_civic.unwrap().index());
            if farm {
                w.set_improvement(plot(3), c6_core::ImprovementKind::Farm);
                if damaged {
                    w.set_improvement_pillaged(plot(3), true);
                }
            }
            if appeal > 0 {
                w.set_terrain(plot(4), Terrain::Mountain, false);
                w.set_feature(PlotId::new(2 * 24 + 3), c6_rules::Feature::Woods);
            } else if appeal < 0 {
                w.set_feature(plot(4), c6_rules::Feature::Marsh);
            }
            city
        });
        if active {
            sim.execute(
                A,
                Command::Progression(ProgressionOrder::SetPolicies {
                    policies: vec![policy.kind],
                }),
            )
            .unwrap();
        }
        let before = sim.state().players().get(A).unwrap().gold;
        let saved = serde_json::to_vec(sim.state()).unwrap();
        let mut replay = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap());
        let site = ProductionItem::District {
            kind: neighborhood,
            plot: plot(3),
        };
        for item in [site, ProductionItem::Unit(UnitKind::Warrior), site] {
            let command = || {
                Command::City(CityOrder::Produce {
                    append: false,
                    city,
                    item,
                })
            };
            sim.execute(A, command()).unwrap();
            replay.execute(A, command()).unwrap();
            assert_eq!(sim.state(), replay.state());
            assert_eq!(sim.state().players().get(A).unwrap().gold, before + reward);
            assert_eq!(
                c6_sim::progression::parks::appeal(r, sim.state(), plot(3)),
                appeal
            );
        }
        let mut s = sim.snapshot();
        let id = s.board().district(plot(3)).unwrap();
        assert_eq!(
            economy::district_output(r, &s, id).unwrap(),
            c6_core::Yields::ZERO
        );
        let mut context = c6_sim::SimRuntime::setup();
        s.world_mut(&mut context)
            .edit_district(id, |d| d.completed = true);
        let y = economy::district_output(r, &s, id).unwrap();
        slot(&mut s.world_mut(&mut context), &[]);
        let base = economy::district_output(r, &s, id).unwrap();
        let charming = i32::from(active && appeal >= 2);
        assert_eq!(
            y,
            base + c6_core::Yields::whole(3 * charming, charming, i32::from(active), 0, 0, 0)
        );
    }
}

#[test]
fn martial_law_and_propaganda_stack_with_the_fascist_overall_modifier() {
    let r = stock_rules();
    let gov = r.governments.iter().find(|g| g.key == "fascism").unwrap();
    for (cards, pct) in [
        (&[][..], 120),
        (&["martial_law"][..], 95),
        (&["martial_law", "propaganda"][..], 70),
    ] {
        let (mut sim, attacker) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.player_mut(A).unwrap().set_government(gov.kind);
            slot(w, cards);
            w.set_war(A, B, true);
            w.set_world_era(c6_rules::Era::Medieval);
            spawn(w, B, UnitKind::Warrior, 6);
            spawn(w, A, UnitKind::Warrior, 5)
        });
        attack(&mut sim, attacker, 6);
        assert_eq!(sim.state().diplomacy().get(A, B).weariness, 56 * pct / 100);
    }
}

#[test]
fn combat_abilities_respect_tags_opponent_prerequisites_and_suzerain_territory() {
    let r = stock_rules();
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 18);
            found(w, C, 9);
            let unit = |key: &str| r.units.iter().find(|u| u.key == key).unwrap().kind;
            let warrior = spawn(w, A, UnitKind::Warrior, 6);
            let robot = spawn(w, A, unit("giant_death_robot"), 5);
            let monk = spawn(w, A, unit("warrior_monk"), 4);
            let enemy = spawn(w, B, unit("giant_death_robot"), 8);
            let early = spawn(w, B, UnitKind::Warrior, 7);
            let strength = |w: &WorldMut<'_>, id, other| {
                let pos = |id| w.state().units().get(id).unwrap().plot;
                evaluate_unit_strength(
                    c6_sim::World::from_parts(r, w.state(), &SimRuntime::rebuild(w.state())),
                    id,
                    true,
                    AttackMode::Melee,
                    Some(CombatTarget::Unit(other)),
                    pos(id),
                    pos(other),
                )
            };
            for patron in [false, true] {
                if patron {
                    w.add_envoys(A, C, 3);
                }
                for (actor, eligible) in [(warrior, true), (monk, false), (robot, false)] {
                    for (target, late) in [(early, false), (enemy, true)] {
                        slot(w, &[]);
                        let baseline = strength(w, actor, target);
                        for (key, expected) in [
                            ("twilight_valor", 5),
                            ("cyber_warfare", if late { 10 } else { 0 }),
                            (
                                "future_counter_domination",
                                if late && patron { 7 } else { 0 },
                            ),
                            ("finest_hour", 0),
                        ] {
                            slot(w, &[key]);
                            assert_eq!(
                                strength(w, actor, target) - baseline,
                                if eligible { expected } else { 0 },
                                "{key} {actor:?} {target:?} {patron}"
                            );
                        }
                    }
                }
            }
        },
    );
}
