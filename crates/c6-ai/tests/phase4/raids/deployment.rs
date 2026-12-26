use super::*;
use c6_state::{District, Expedition, ExpeditionProgress};

fn report(city: CityId) -> ScoutReport {
    ScoutReport {
        city,
        plot: plot(3),
        owner: A,
        difficulty: Difficulty::Prince,
    }
}
fn naval(w: &mut WorldMut<'_>) -> (TribeId, CityId) {
    w.set_active_player(C);
    w.player_mut(C)
        .unwrap()
        .insert_tech(stock_rules().1.sailing);
    w.player_mut(C)
        .unwrap()
        .insert_tech(stock_rules().1.shipbuilding);
    let city = found(w, A, 3);
    found(w, B, 22);
    w.place_camp(plot(16), 1);
    for x in 4..16 {
        w.set_terrain(plot(x), Terrain::Coast, false);
    }
    let t = w
        .start_tribe(
            plot(16),
            TribeName {
                kind: TribeKind::Naval,
                number: 1,
            },
        )
        .unwrap();
    (t, city)
}
fn remember(w: &mut WorldMut<'_>, p: PlotId) {
    let m = c6_sim::visibility::snapshot_plot_for_player(stock_rules().0, w.state(), C, p);
    w.remember_plot(C, p, m)
}
#[test]
fn recruited_galley_returns_to_the_raid_after_delivering_a_report() {
    let (mut sim, (t, scout)) = scenario(PLAYERS, |w| {
        let (t, city) = naval(w);
        let scout = spawn(w, C, stock_rules().1.galley, 15);
        w.edit_unit(scout, |u| u.tribe = Some(t));
        w.edit_tribe(t, |t| {
            t.scout = scout;
            t.report = Some(report(city));
            t.expedition = Some(Expedition {
                target: report(city),
                members: vec![scout],
                assault: false,
                progress: ExpeditionProgress::Recruited,
            })
        });
        for x in 3..=16 {
            remember(w, plot(x));
        }
        (t, scout)
    });
    let mut ai = NpcDriver::new();
    let deliver = choose(&sim, &mut ai);
    assert_eq!(
        deliver,
        Command::Raid(RaidOrder::DeliverScoutReport { scout })
    );
    sim.execute(C, deliver).unwrap();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(14)
        })
    );
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(matches!(
        c6_ai::npc::TacticalOrder::for_unit(&v, &[], scout),
        Some(c6_ai::npc::TacticalOrder::RaidCity { .. })
    ));
    sim.execute(C, cmd).unwrap();
    assert_eq!(
        sim.state().tribes()[t.index()]
            .expedition
            .as_ref()
            .unwrap()
            .members,
        [scout]
    );
}

#[test]
fn overlapping_naval_ranged_and_siege_tags_do_not_recruit_the_same_class_twice() {
    let (r, ids) = stock_rules();
    let ship = r.units.iter().find(|d| d.key == "quadrireme").unwrap().kind;
    let (mut sim, (t, members, reserve)) = scenario(PLAYERS, |w| {
        let (t, city) = naval(w);
        let mut members = Vec::new();
        for (i, kind) in [ids.galley, ids.galley, ids.galley, ship, ship, ship]
            .into_iter()
            .enumerate()
        {
            let u = spawn(w, C, kind, 8 + i as u32);
            w.edit_unit(u, |u| u.tribe = Some(t));
            members.push(u);
        }
        let reserve = members.pop().unwrap();
        w.edit_tribe(t, |t| {
            t.boldness = 40;
            t.raided.push(report(city));
        });
        (t, members, reserve)
    });
    let cmd = choose(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Raid(RaidOrder::MusterRaid {
            tribe: t,
            recruits: members.clone()
        })
    );
    let mut all = members;
    all.push(reserve);
    assert!(
        sim.validate(
            C,
            &Command::Raid(RaidOrder::MusterRaid {
                tribe: t,
                recruits: all
            })
        )
        .is_err()
    );
    sim.execute(C, cmd).unwrap();
    let tribe = &sim.state().tribes()[t.index()];
    assert_eq!(tribe.needed, [0, 0, 1, 0]);
    assert!(tribe.expedition.is_none());
}

#[test]
fn rampage_prioritizes_an_unguarded_combat_district_then_a_passive_specialty() {
    let (r, ids) = stock_rules();
    for combat in [true, false] {
        let (mut sim, scout) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 7);
            found(w, B, 21);
            let center = *w
                .state()
                .districts()
                .get(w.state().board().district(plot(7)).unwrap())
                .unwrap();
            w.insert_district(District {
                city,
                plot: plot(8),
                kind: if combat { ids.encampment } else { ids.campus },
                hp: if combat { 100 } else { 0 },
                max_hp: if combat { 100 } else { 0 },
                ..center
            });
            let (t, scout) = camp(w, 14, 9);
            spawn(w, A, ids.warrior, 14);
            assert!(w.remove_camp(r, plot(14)));
            assert_eq!(w.state().tribes()[t.index()].rampage_target, Some(A));
            if !combat {
                w.set_terrain(plot(8), Terrain::Grassland, true);
            }
            scout
        });
        let cmd = choose(&sim, &mut NpcDriver::new());
        let expected = if combat {
            Command::Combat(CombatOrder::Attack {
                attacker: scout,
                mode: AttackMode::Melee,
                plot: plot(8),
            })
        } else {
            Command::Movement(MovementOrder::MoveUnit {
                unit: scout,
                to: plot(8),
            })
        };
        assert_eq!(cmd, expected);
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn distant_scout_prefers_the_lower_plot_index_at_equal_hex_distance() {
    let (sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let (_, scout) = camp(w, 2, 11);
        for i in 0..192 {
            let p = PlotId::new(i);
            if p != plot(4) && p != plot(18) {
                remember(w, p);
            }
        }
        scout
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(10)
        })
    );
    let json = serde_json::to_value(ai.state()).unwrap();
    assert_eq!(
        json["seats"][C.index()]["routes"][0]["goal"],
        serde_json::to_value(plot(5)).unwrap()
    );
}

#[test]
fn naval_steps_follow_the_live_controller_after_restore_without_saved_tribe_orders() {
    let (mut sim, (from, to, scout, city)) = scenario(PLAYERS, |w| {
        let (to, city) = naval(w);
        w.set_terrain(plot(4), Terrain::Grassland, false);
        w.place_camp(plot(4), 1);
        let from = w
            .start_tribe(
                plot(4),
                TribeName {
                    kind: TribeKind::Naval,
                    number: 2,
                },
            )
            .unwrap();
        let scout = spawn(w, C, stock_rules().1.galley, 12);
        w.edit_unit(scout, |u| u.tribe = Some(from));
        w.edit_tribe(from, |t| {
            t.scout = scout;
            t.report = Some(report(city))
        });
        for x in 2..=16 {
            remember(w, plot(x));
        }
        (from, to, scout, city)
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(11)
        })
    );
    sim.execute(C, cmd).unwrap();
    assert!(ai.state().seats[C.index()].operations.is_empty());
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.edit_tribe(from, |t| {
        t.scout = UnitId::NONE;
        t.report = None
    });
    w.edit_tribe(to, |t| {
        t.scout = scout;
        t.report = Some(report(city))
    });
    w.edit_unit(scout, |u| u.tribe = Some(to));
    let mut sim = resume(s);
    let cmd = choose(&sim, &mut restored);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(12)
        })
    );
    sim.execute(C, cmd).unwrap();
}
