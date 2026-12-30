//! Directed branches of the README Duel. Keep the seeded board, seats, RNG,
//! barbarian camps and villages. Place veterans away from the starting units.
use super::*;
use c6_core::UnitKind;
use c6_core::{Direction, PromotionKind};
use c6_rules::{Feature, Leader, MilitaryFormation, training::Training};
use c6_sim::state::intelligence::{Contact, Gossip};
use c6_sim::{combat, visibility};

pub(super) fn kind(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}
fn promotion(key: &str) -> PromotionKind {
    stock_rules()
        .promotions
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind
}
pub(super) fn veteran(w: &mut WorldMut<'_>, id: UnitId, path: &[&str]) {
    w.edit_unit(id, |u| {
        for key in path {
            let p = promotion(key);
            u.xp = u.xp_for_next_level();
            assert!(
                c6_sim::progression::can_promote(stock_rules(), u, p),
                "{key}"
            );
            u.promotions.insert(p.index());
            u.level += 1;
        }
    });
}

fn restore(s: &GameState) -> Simulator {
    let saved = bincode::serialize(s).unwrap();
    let sim = Simulator::from_snapshot(bincode::deserialize(&saved).unwrap());
    assert_eq!(sim.state(), s);
    sim
}
pub(super) fn duel<T>(setup: impl FnOnce(&mut WorldMut<'_>, [PlotId; 3]) -> T) -> (Simulator, T) {
    duel_on(setup, |_, _| true)
}
fn duel_on<T>(
    setup: impl FnOnce(&mut WorldMut<'_>, [PlotId; 3]) -> T,
    accept: impl Fn(&Board, [PlotId; 3]) -> bool,
) -> (Simulator, T) {
    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let b = s.board();
    let g = b.geometry();
    let row = (0..b.plot_count())
        .find_map(|i| {
            let p = PlotId::new(i as u32);
            let m = g.neighbor(p, Direction::East)?;
            let q = g.neighbor(m, Direction::East)?;
            let row = [p, m, q];
            if !accept(b, row) {
                return None;
            }
            row.iter()
                .all(|&x| {
                    b.is_passable_land(x)
                        && b.natural_wonder(x).is_none()
                        && !b.has_goody(x)
                        && b.improvement(x).is_none()
                        && s.units().iter().all(|(_, u)| g.distance(x, u.plot) > 4)
                })
                .then_some(row)
        })
        .unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(A, B);
    w.set_war(A, B, true);
    for p in row {
        w.set_terrain(p, Terrain::Grassland, false);
        w.set_feature(p, Feature::None);
    }
    let out = setup(&mut w, row);
    visibility::refresh_all(&mut w);
    (restore(&s), out)
}

fn fire(unit: UnitId, plot: PlotId) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker: unit,
        mode: AttackMode::Ranged,
        plot,
    })
}
fn check_visible(sim: &Simulator, id: UnitId, expected: bool) {
    let p = sim.state().units().get(id).unwrap().plot;
    let observer = PlayerView::from_simulator(sim, B).unwrap();
    assert!(observer.is_visible(p));
    assert!(!observer.player().detection.contains(p.index()));
    assert_eq!(
        observer.iter_visible_foreign_units().any(|u| u.id == id),
        expected
    );
    assert_eq!(
        observer.visible_target(AttackMode::Ranged, p),
        expected.then_some(combat::CombatTarget::Unit(id))
    );
}

#[test]
fn ranged_fire_exposes_only_the_shooter_until_its_own_activation() {
    for sea in [false, true] {
        let (mut sim, (id, target)) = duel(|w, [from, middle, to]| {
            if sea {
                for p in [from, middle, to] {
                    w.set_terrain(p, Terrain::Coast, false);
                }
            }
            let id = spawn_at(w, A, kind(if sea { "privateer" } else { "spec_ops" }), from);
            if sea {
                veteran(
                    w,
                    id,
                    &["boarding", "homing_torpedoes", "silent_running", "wolfpack"],
                );
                w.edit_unit(id, |u| u.attacks_remaining = 2);
            } else {
                veteran(w, id, &["alpine", "guerrilla", "ambush", "camouflage"]);
            }
            spawn_at(
                w,
                B,
                kind(if sea {
                    "battleship"
                } else {
                    "mechanized_infantry"
                }),
                to,
            );
            (id, to)
        });
        sim.execute(
            A,
            Command::Unit(UnitOrder::NameUnit {
                unit: id,
                name: "Vigil".into(),
            }),
        )
        .unwrap();
        check_visible(&sim, id, false);
        assert_eq!(
            sim.state()
                .units()
                .get(id)
                .filter(|u| u.owner == B
                    || c6_sim::visibility::sees_unit(
                        sim.rules(),
                        sim.state(),
                        PlayerView::from_simulator(&sim, B).unwrap().player(),
                        u
                    ))
                .and_then(|_| sim.state().unit_name(id)),
            None
        );
        let command = fire(id, target);
        let mut replay = restore(sim.state());
        assert_eq!(
            sim.execute(A, command.clone()).unwrap(),
            replay.execute(A, command.clone()).unwrap()
        );
        assert_eq!(sim.state(), replay.state());
        check_visible(&sim, id, true);
        assert_eq!(
            sim.state()
                .units()
                .get(id)
                .filter(|u| u.owner == B
                    || c6_sim::visibility::sees_unit(
                        sim.rules(),
                        sim.state(),
                        PlayerView::from_simulator(&sim, B).unwrap().player(),
                        u
                    ))
                .and_then(|_| sim.state().unit_name(id)),
            Some("Vigil")
        );
        assert!(!sim.state().units().get(id).unwrap().movement.is_zero());
        if sea {
            assert_eq!(sim.state().units().get(id).unwrap().attacks_remaining, 1);
            sim.execute(A, command).unwrap();
            check_visible(&sim, id, true);
        }
        let mut replay = restore(sim.state());
        for _ in 0..sim.state().players().slot_count() {
            let owner = sim.state().active_player();
            assert_eq!(
                sim.execute(owner, Command::EndTurn).unwrap(),
                replay.execute(owner, Command::EndTurn).unwrap()
            );
            assert_eq!(sim.state(), replay.state());
            let active = sim.state().active_player();
            check_visible(&sim, id, active != A);
            if active == A {
                break;
            }
        }
        assert_eq!(sim.state().active_player(), A);
        let restored = restore(sim.state());
        check_visible(&restored, id, false);
        assert_eq!(
            restored.state().units().get(id).unwrap().attacks_remaining,
            if sea { 2 } else { 1 }
        );
    }
}

#[test]
fn guerrilla_can_earn_camouflage_after_firing_but_cannot_hide_that_shot() {
    let (mut sim, (id, to)) = duel(|w, [from, _, to]| {
        let id = spawn_at(w, A, kind("spec_ops"), from);
        veteran(w, id, &["ranger", "guerrilla", "ambush"]);
        w.edit_unit(id, |u| {
            u.xp = u.xp_for_next_level() - 1;
            u.hp = 35;
        });
        spawn_at(w, B, kind("mechanized_infantry"), to);
        (id, to)
    });
    let cmd = Command::Unit(UnitOrder::PromoteUnit {
        unit: id,
        promotion: promotion("camouflage"),
    });
    assert!(sim.validate(A, &cmd).is_err());
    sim.execute(A, fire(id, to)).unwrap();
    assert_eq!(sim.state().units().get(id).unwrap().xp, 150);
    let mut sim = restore(sim.state());
    sim.execute(A, cmd).unwrap();
    let u = sim.state().units().get(id).unwrap();
    assert_eq!((u.level, u.hp, u.xp_for_next_level()), (4, 85, 225));
    assert!(u.movement.is_zero());
    check_visible(&sim, id, true);
}

#[test]
fn priority_target_and_melee_do_not_forfeit_concealment() {
    for priority in [true, false] {
        let (mut sim, (id, cmd)) = duel(|w, [from, middle, to]| {
            let id = spawn_at(
                w,
                A,
                if priority {
                    kind("spec_ops")
                } else {
                    UnitKind::Scout
                },
                from,
            );
            veteran(w, id, &["ranger", "guerrilla", "ambush", "camouflage"]);
            let order = if priority {
                spawn_at(w, B, kind("mechanized_infantry"), to);
                spawn_at(w, B, kind("medic"), to);
                CombatOrder::PriorityTarget {
                    attacker: id,
                    plot: to,
                }
            } else {
                spawn_at(w, B, UnitKind::Warrior, middle);
                CombatOrder::Attack {
                    attacker: id,
                    mode: AttackMode::Melee,
                    plot: middle,
                }
            };
            (id, Command::Combat(order))
        });
        sim.execute(A, cmd).unwrap();
        assert!(!sim.state().unit_grants(id).concealment_forfeited);
        if priority {
            check_visible(&sim, id, false);
        }
    }
}

fn intelligence(w: &mut WorldMut<'_>) {
    w.intelligence_mut().record(
        B,
        A,
        Contact {
            since: 0,
            level: 3,
            source: None,
            citizen: None,
        },
    );
}

#[test]
fn formation_grants_signal_only_new_promotions_after_restoring_the_higher_level() {
    for sea in [false, true] {
        let (mut sim, (a, b, k, path)) = duel(|w, [from, middle, _]| {
            let k = if sea {
                UnitKind::Galley
            } else {
                UnitKind::Warrior
            };
            if sea {
                for p in [from, middle] {
                    w.set_terrain(p, Terrain::Coast, false);
                }
            }
            let a = spawn_at(w, A, k, from);
            let b = spawn_at(w, A, k, middle);
            let path = if sea {
                ["helmsman", "rutter", "convoy"]
            } else {
                ["battlecry", "commando", "urban_warfare"]
            };
            veteran(w, a, &path[..1]);
            veteran(w, b, &path);
            w.edit_unit(a, |u| u.hp = 41);
            w.edit_unit(b, |u| {
                u.hp = 60;
                u.xp = 150;
            });
            w.player_mut(A)
                .unwrap()
                .civics
                .insert(c6_core::CivicKind::Nationalism.index());
            intelligence(w);
            (a, b, k, path)
        });
        let merge = Command::Unit(UnitOrder::MergeUnits {
            primary: a,
            reinforcement: b,
        });
        sim.execute(A, merge).unwrap();
        let u = sim.state().units().get(a).unwrap();
        assert_eq!(
            (u.hp, u.level, u.xp, u.formation),
            (51, 3, 150, MilitaryFormation::Corps)
        );
        assert!(u.can_promote() && u.movement.is_zero());
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .iter_legal_promotions(a)
                .collect::<Vec<_>>()
                .is_empty()
        );
        let pending = sim
            .state()
            .intelligence()
            .pending
            .iter()
            .filter_map(|i| match i.kind {
                Gossip::LandPromotion(unit, p) if !sea && unit == k => Some(p),
                Gossip::NavalPromotion(unit, p) if sea && unit == k => Some(p),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(pending, [promotion(path[1]), promotion(path[2])]);
        assert_eq!(
            visibility::sight_range(sim.rules(), sim.state(), u),
            u32::from(sim.rules().unit(k).sight) + u32::from(sea)
        );
    }
}

#[test]
fn ranger_training_uses_both_tags_but_only_compatible_abilities_follow_spec_ops() {
    use Training::*;
    let r = stock_rules();
    let ranger = kind("ranger");
    let spec = kind("spec_ops");
    for t in [Barracks, Armory, MilitaryAcademy] {
        assert!(t.accepts(r.unit(ranger)));
        for other in [UnitKind::Scout, kind("skirmisher"), spec] {
            assert!(!t.accepts(r.unit(other)));
        }
    }
    let (mut sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        let id = spawn(w, A, ranger, 3);
        veteran(w, id, &["ranger", "sentry", "spyglass"]);
        w.edit_unit(id, |u| {
            u.xp = 150;
            u.hp = 61;
        });
        w.edit_unit_grants(id, |g| {
            for t in [Barracks, Armory, MilitaryAcademy, Timur, Alpine] {
                g.training.train(t, r.unit(ranger));
            }
        });
        intelligence(w);
        let p = w.player_mut(A).unwrap();
        p.techs.insert(r.unit(spec).prereq_tech.unwrap().index());
        p.set_gold(200_000);
        id
    });
    assert_eq!(sim.state().unit_grants(id).training.xp_bonus(), 100);
    let upgrade = Command::Unit(UnitOrder::UpgradeUnit { unit: id });
    let mut replay = restore(sim.state());
    assert_eq!(
        sim.execute(A, upgrade.clone()).unwrap(),
        replay.execute(A, upgrade).unwrap()
    );
    assert_eq!(sim.state(), replay.state());
    let (new, u) = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == spec)
        .unwrap();
    assert_eq!((u.level, u.xp, u.hp), (3, 150, 61));
    assert!(u.can_promote() && u.movement.is_zero());
    let grants = sim.state().unit_grants(new);
    assert_eq!(
        (grants.training.xp_bonus(), grants.experience_percent),
        (25, 2)
    );
    assert!(grants.training.has(Alpine));
    let pending = sim
        .state()
        .intelligence()
        .pending
        .iter()
        .filter_map(|i| match i.kind {
            Gossip::LandPromotion(k, p) if k == spec => Some(p),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(pending, ["ranger", "sentry", "spyglass"].map(promotion));
    assert!(pending.iter().all(|&p| u.has_promotion(p)));
}

// One legal path through each stock military tree. Verify promotion cost
// and the resulting abilities independently of the offer lookup.
#[test]
fn active_duel_lines_unlock_their_last_tier_and_keep_prior_effects() {
    use c6_rules::{Channel, Domain, RuleFlag, UnitClass::*};
    use c6_sim::modifiers::{has_ability, unit_bonus};
    for (key, path) in [
        (
            "roman_legion",
            ["battlecry", "commando", "urban_warfare", "elite_guard"],
        ),
        (
            "chinese_crouching_tiger",
            ["volley", "arrow_storm", "suppression", "expert_marksman"],
        ),
        ("spec_ops", ["ranger", "sentry", "spyglass", "camouflage"]),
        (
            "horseman",
            ["caparison", "depredation", "pursuit", "escort_mobility"],
        ),
        (
            "knight",
            ["charge", "marauding", "armor_piercing", "breakthrough"],
        ),
        (
            "spearman",
            ["echelon", "square", "choke_points", "hold_the_line"],
        ),
        (
            "catapult",
            ["grape_shot", "shrapnel", "expert_crew", "forward_observers"],
        ),
        (
            "galley",
            ["helmsman", "rutter", "auxiliary_ships", "creeping_attack"],
        ),
        (
            "quadrireme",
            [
                "bombardment",
                "rolling_barrage",
                "supply_fleet",
                "coincidence_rangefinding",
            ],
        ),
        (
            "privateer",
            ["boarding", "homing_torpedoes", "silent_running", "wolfpack"],
        ),
        (
            "aircraft_carrier",
            [
                "flight_deck",
                "hangar_deck",
                "folding_wings",
                "super_carrier",
            ],
        ),
    ] {
        let r = stock_rules();
        let d = r.unit(kind(key));
        let actor = if d.kind == kind("chinese_crouching_tiger") {
            B
        } else {
            A
        };
        let (mut sim, id) = duel(|w, [p, _, _]| {
            if d.domain == Domain::Sea {
                w.set_terrain(p, Terrain::Coast, false);
            }
            w.set_active_player(actor);
            let id = spawn_at(w, actor, d.kind, p);
            veteran(w, id, &path[..3]);
            w.edit_unit(id, |u| {
                u.xp = 150;
                u.hp = 31;
                u.movement = MovementPoints::ONE;
            });
            id
        });
        let select = promotion(path[3]);
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        assert!(
            v.iter_legal_promotions(id)
                .collect::<Vec<_>>()
                .contains(&select),
            "{key}"
        );
        assert!(
            !v.iter_legal_promotions(id)
                .collect::<Vec<_>>()
                .contains(&promotion(path[2]))
        );
        let gold = v.player().gold;
        let cmd = Command::Unit(UnitOrder::PromoteUnit {
            unit: id,
            promotion: select,
        });
        sim.execute(actor, cmd.clone()).unwrap();
        assert!(sim.validate(actor, &cmd).is_err());
        let s = sim.state();
        assert_eq!(gold, s.players().get(actor).unwrap().gold);
        let u = s.units().get(id).unwrap();
        assert!(path.iter().all(|p| u.has_promotion(promotion(p))));
        assert_eq!(
            (u.level, u.hp, u.xp, u.xp_for_next_level()),
            (4, 81, 150, 225)
        );
        assert!(u.movement.is_zero());
        let flag = |f| has_ability(r, s, u, f);
        let bonus = |c| unit_bonus(r, s, u, c);
        assert_eq!(
            combat::attacks_per_turn(r, s, u),
            1 + u8::from(matches!(
                d.promotion_class,
                Melee | Ranged | HeavyCavalry | NavalRaider
            ))
        );
        assert_eq!(
            flag(RuleFlag::MoveAfterAttack),
            matches!(d.promotion_class, Melee | HeavyCavalry | NavalRaider)
        );
        match d.promotion_class {
            Melee => assert!(flag(RuleFlag::ScaleCliffs) && bonus(Channel::MovementAllowance) == 1),
            Ranged => assert!(flag(RuleFlag::ExertZoneOfControl)),
            Recon => assert!(
                flag(RuleFlag::Concealed)
                    && flag(RuleFlag::SeeThroughFeatures)
                    && flag(RuleFlag::IgnoreWoods)
                    && bonus(Channel::SightRange) == 1
            ),
            LightCavalry => assert!(
                flag(RuleFlag::EscortMobility)
                    && flag(RuleFlag::AdvancedPillaging)
                    && bonus(Channel::MovementAllowance) == 1
            ),
            AntiCavalry => assert_eq!(
                (
                    bonus(Channel::SupportPercent),
                    bonus(Channel::AdjacentAntiCavalry)
                ),
                (100, 10)
            ),
            Siege => assert!(
                combat::can_attack_after_moving(r, s, u) && bonus(Channel::AttackRange) == 1
            ),
            NavalMelee => assert_eq!(
                (
                    bonus(Channel::SightRange),
                    bonus(Channel::MovementAllowance)
                ),
                (1, 1)
            ),
            NavalRanged => assert_eq!(bonus(Channel::AttackRange), 1),
            NavalCarrier => assert_eq!(bonus(Channel::AirSlots), 3),
            NavalRaider => assert_eq!(bonus(Channel::NavalKillGoldPercent), 100),
            HeavyCavalry => assert_eq!(combat::attacks_per_turn(r, s, u), 2),
            _ => unreachable!(),
        }
    }
}
#[path = "duel_promotions/ability_tags.rs"]
mod ability_tags;
#[path = "duel_promotions/contact.rs"]
mod contact;
#[path = "duel_promotions/destination.rs"]
mod destination;
#[path = "duel_promotions/support.rs"]
mod support;
#[path = "duel_promotions/veteran_abilities.rs"]
mod veteran_abilities;
