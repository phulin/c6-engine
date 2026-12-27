use super::*;
use c6_rules::ReligionKind::{self, *};
use c6_state::congress::{Issue::WorldReligion, Resolution, Target, Vote};

fn checkpoint(sim: &Simulator, edit: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    let mut s: GameState = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    edit(&mut s.world_mut(&mut DeltaLog::new()));
    Simulator::from_snapshot(s).with_runtime_verification(true)
}

fn start() -> (Simulator, [(CityId, UnitId); 2]) {
    let (rules, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        w.edit_climate(|c| c.map_size = Some(c6_state::climate::MapSize::Duel));
        [
            (A, 2, ids.belief_god_of_craftsmen),
            (B, 18, ids.belief_fertility_rites),
        ]
        .map(|(actor, x, belief)| {
            let city = found(w, actor, x);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                rules,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind: ids.holy_site,
                    plot: plot(x + 1),
                },
            );
            w.player_mut(actor).unwrap().set_pantheon(Some(belief));
            (city, spawn(w, actor, ids.great_prophet, x + 1))
        })
    })
}

fn order(actor: PlayerId, prophet: UnitId, kind: ReligionKind, name: Option<&str>) -> Command {
    let ids = stock_rules().1;
    let (founder_belief, follower_belief) = if actor == A {
        (ids.belief_tithe, ids.belief_work_ethic)
    } else {
        (belief("scripture"), ids.belief_choral_music)
    };
    Command::Religion(ReligionOrder::FoundReligionAs {
        prophet,
        kind,
        custom_name: name.map(str::to_owned),
        founder_belief,
        follower_belief,
    })
}

#[test]
fn founding_rejects_invalid_names_and_claimed_icons_but_accepts_duplicate_names() {
    let (mut sim, [(_, a), (_, b)]) = start();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.founding_religions(a).eq(ReligionKind::ALL));
    assert_eq!(view.founding_religions(b).count(), 0);
    assert_eq!(
        view.founding_religions(a)
            .filter(|k| k.requires_custom_name())
            .count(),
        12
    );
    let before = sim.snapshot();
    for (kind, name) in [
        (Custom1, None),
        (Custom1, Some("")),
        (Custom1, Some("   ")),
        (Custom2, Some("SET RELIGION NAME")),
        (Custom1, Some("123456789012345678901234567890123")),
        (Buddhism, Some("Renamed")),
    ] {
        assert!(sim.execute(A, order(A, a, kind, name)).is_err());
        assert_eq!(sim.state(), &before);
    }
    let name = "星".repeat(32);
    sim.execute(A, order(A, a, Custom12, Some(&name))).unwrap();
    let mut sim = checkpoint(&sim, |w| w.set_active_player(B));
    let view = PlayerView::from_simulator(&sim, B).unwrap();
    assert!(
        view.founding_religions(b)
            .eq(ReligionKind::ALL.into_iter().take(23))
    );
    let before = sim.snapshot();
    assert!(
        sim.execute(B, order(B, b, Custom12, Some("Other")))
            .is_err()
    );
    assert_eq!(sim.state(), &before);
    sim.execute(B, order(B, b, Custom1, Some(&name))).unwrap();
    let sim = checkpoint(&sim, |_| {});
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let mut identities = view
        .founded_religions()
        .map(|id| view.religion_identity(id).unwrap());
    for kind in [Custom12, Custom1] {
        let identity = identities.next().unwrap();
        assert_eq!(identity.kind(), kind);
        assert_eq!(identity.name(), name);
    }
}

#[test]
fn first_free_named_driver_choice_skips_an_explicit_claim() {
    let (mut sim, [(_, a), (_, b)]) = start();
    sim.execute(A, order(A, a, Buddhism, None)).unwrap();
    let mut sim = checkpoint(&sim, |w| w.set_active_player(B));
    assert!(sim.validate(B, &order(B, b, Buddhism, None)).is_err());
    let ids = stock_rules().1;
    sim.execute(
        B,
        Command::Religion(ReligionOrder::FoundReligion {
            prophet: b,
            founder_belief: belief("scripture"),
            follower_belief: ids.belief_choral_music,
        }),
    )
    .unwrap();
    let second = sim.state().players().get(B).unwrap().religion.unwrap();
    assert_eq!(
        sim.state().religion_identity(second).unwrap().kind(),
        Catholicism
    );
}

#[test]
fn congress_breaks_ties_by_definition_but_city_ties_follow_arrival_across_transfer() {
    let (sim, [(home, a), (other, b)]) = start();
    // The later player goes first and chooses a higher definition index.
    let mut sim = checkpoint(&sim, |w| w.set_active_player(B));
    sim.execute(B, order(B, b, Custom8, Some("Eastern Orthodoxy")))
        .unwrap();
    let mut sim = checkpoint(&sim, |w| w.set_active_player(A));
    sim.execute(A, order(A, a, Orthodoxy, None)).unwrap();
    let [roman, chinese] = [A, B].map(|p| sim.state().players().get(p).unwrap().religion.unwrap());
    let mut sim = checkpoint(&sim, |w| {
        w.set_world_era(c6_rules::Era::Medieval);
        w.edit_congress(|c| {
            c.agenda = vec![WorldReligion];
            c.next_session = 31;
        });
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.congress_targets(WorldReligion),
        [Target::Religion(chinese), Target::Religion(roman)]
    );
    assert_eq!(
        view.religion_identity(roman).unwrap().name(),
        view.religion_identity(chinese).unwrap().name()
    );
    for (actor, id) in [(A, chinese), (B, roman)] {
        sim.execute(
            actor,
            Command::Vote(Vote {
                choice: Resolution {
                    target: Target::Religion(id),
                    support: true,
                },
                votes: 1,
            }),
        )
        .unwrap();
        sim = checkpoint(&sim, |_| {});
    }
    assert_eq!(
        sim.state().congress().resolutions[0].target,
        Target::Religion(roman)
    );
    let sim = checkpoint(&sim, |w| {
        for (city, first, late) in [(home, roman, chinese), (other, chinese, roman)] {
            w.edit_city(city, |c| {
                let pressure = c.pressure_q8(first);
                c.add_pressure_q8(late, pressure);
                assert_eq!(c.followers(late), 1);
                assert_eq!(c.majority_religion(), Some(late));
            });
        }
        w.transfer_city(other, A);
    });
    let s = sim.state();
    assert_eq!(
        s.cities().get(other).unwrap().majority_religion(),
        Some(roman)
    );
    assert_eq!(s.religions().get(chinese).unwrap().holy_city, other);
    assert_eq!(s.religion_identity(chinese).unwrap().kind(), Custom8);
    assert_eq!(
        lifecycle::live_score(sim.rules(), s, A).foreign_conversions,
        0
    );
    assert_eq!(
        lifecycle::live_score(sim.rules(), s, B).foreign_conversions,
        1
    );
    assert_eq!(lifecycle::live_score(sim.rules(), s, B).beliefs, 2);
}
