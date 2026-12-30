use super::*;
use c6_core::{GovernmentKind, PolicyKind};
use c6_rules::{CompetitionKind, Mission, PolicySlotKind};
use c6_sim::state::{PolicyPlacement, PolicyPosition, ProductionItem, congress::UnitCost};

fn choice(target: Target, support: bool, votes: u16) -> Command {
    Command::Vote(Vote {
        choice: Resolution { target, support },
        votes,
    })
}

#[test]
fn stock_draws_remove_in_order_screen_only_first_and_advance_singletons() {
    use Issue::*;
    let base = duel();
    for (era, regular, injection, draws) in [
        (Era::Medieval, [Patronage, TradeTreaty], None, 3),
        (
            Era::Modern,
            [HeritageOrganization, GlobalEnergyTreaty],
            Some(CompetitionKind::WorldsFair),
            5,
        ),
        (
            Era::Atomic,
            [ArmsControl, MigrationTreaty],
            Some(CompetitionKind::WorldGames),
            5,
        ),
        (Era::Future, [WorldIdeology, Luxury], None, 5),
    ] {
        let mut s = base.clone();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_turn(121);
        w.set_world_era(era);
        *w.gameplay_rng() = c6_core::StockRng::from_seed(1);
        // Seed 1 takes Mercenary Companies first from the nine medieval
        // or eight future issues. A repeat on the second draw still stands.
        w.edit_congress(|congress| {
            congress.resolutions = vec![
                Resolution {
                    target: Target::Cost(UnitCost::Gold),
                    support: true,
                },
                Resolution {
                    target: Target::PowerPlant(stock_rules().congress_plants().next().unwrap()),
                    support: true,
                },
            ]
        });
        congress::advance(&mut w);
        congress::advance(&mut w);

        let c = s.congress();
        assert_eq!(s.rng().gameplay.call_count(), draws);
        assert_eq!(c.agenda[..2], regular, "{era:?}");
        assert_eq!(c.next_session, 151);
        if era >= Era::Modern {
            assert_eq!(c.agenda[2], DiplomaticVictory);
            assert!(matches!(c.agenda[3], Competition(_)));
        } else {
            assert_eq!(c.agenda.len(), 2);
        }
        if let Some(kind) = injection {
            assert_eq!(c.agenda[3], Competition(kind));
        }
        let mut sim = restore(&s);
        for actor in [A, B] {
            for &issue in &c.agenda {
                let view = PlayerView::from_simulator(&sim, actor).unwrap();
                assert!(view.congress_resolutions().is_empty());
                let cmd = Command::Vote(crate::votes(&view, issue).next().unwrap());
                sim.validate(actor, &cmd).unwrap();
                sim.execute(actor, cmd).unwrap();
            }
        }
        assert_eq!(points(&sim, A), if era >= Era::Modern { 5 } else { 2 });
        assert!(sim.state().congress().agenda.is_empty());
    }
}

#[test]
fn repeated_ideology_rebuilds_twice_and_refunds_use_cards_remaining_after_enactment() {
    let r = stock_rules();
    let counter = r
        .policies
        .iter()
        .find(|d| d.key == "future_counter_diplomatic")
        .unwrap();
    for (rebuild, support) in [(false, true), (true, true), (true, false)] {
        let mut s = duel();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_turn(391);
        w.set_world_era(Era::Future);
        w.set_met(A, B);
        let gov = Target::Government(GovernmentKind::Autocracy);
        {
            w.edit_congress(|c| {
                if !rebuild {
                    c.agenda = vec![Issue::DiplomaticVictory];
                } else {
                    c.resolutions.push(Resolution {
                        target: gov,
                        support: true,
                    });
                    c.agenda = vec![Issue::WorldIdeology, Issue::DiplomaticVictory];
                }
            })
        }
        w.edit_player(A, |p| {
            p.diplomatic_favor = 100;
            p.set_government(GovernmentKind::Autocracy);
        });
        w.edit_player_facts(A, |p| {
            p.civics.insert(counter.prereq_civic.unwrap().index());
            p.civics.insert(c6_core::CivicKind::CodeOfLaws.index());
        });
        let slot = |index, policy| PolicyPlacement {
            position: PolicyPosition {
                slot: PolicySlotKind::Wildcard,
                index,
            },
            policy,
        };
        let mut cards = vec![slot(0, counter.kind)];
        if rebuild {
            cards.push(slot(1, PolicyKind::Discipline));
        }
        w.edit_player(A, |p| {
            p.set_policy_slots(&cards);
        });
        let mut sim = restore(&s);
        if rebuild {
            sim.execute(A, ballot(gov, support)).unwrap();
        }
        sim.execute(A, choice(Target::Player(B), false, 3)).unwrap();
        if rebuild {
            sim.execute(B, ballot(gov, support)).unwrap();
        }
        assert_eq!(
            sim.state().players().get(A).unwrap().active_policies,
            cards.iter().map(|a| a.policy).collect::<Vec<_>>()
        );
        let mut replay = restore(sim.state());
        let cmd = ballot(Target::Player(B), false);
        assert_eq!(sim.execute(B, cmd.clone()), replay.execute(B, cmd));
        assert_eq!(sim.state(), replay.state());
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.active_policies.contains(&counter.kind), support);
        assert!(!p.active_policies.contains(&PolicyKind::Discipline));
        // Congress removes the previous resolution before applying this
        // agenda. BuildSlots can restore the card without enacting it.
        assert_eq!(p.has_policy_effects(counter.kind), !rebuild);
        assert_eq!(p.diplomatic_favor, if rebuild { 70 } else { 85 });
        assert_eq!(
            (points(&sim, A), points(&sim, B)),
            if rebuild { (2, 0) } else { (1, -1) }
        );
    }
}

#[test]
fn arms_and_diplomatic_grants_are_instant_but_mercenary_prices_expire_and_exclude_minors() {
    let mut s = duel();
    let r = stock_rules();
    let item = ProductionItem::Unit(c6_core::UnitKind::Warrior);
    let price = |s: &GameState, id| economy::production_cost_hundredths(r, s, id, item);
    let base = [A, B, C].map(|id| price(&s, id));
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(351);
    w.set_world_era(Era::Atomic);
    w.set_met(A, B);
    w.edit_arsenal(A, |a| a.weapons = [2, 1]);
    w.edit_congress(|congress| {
        congress.agenda = vec![
            Issue::MercenaryCompanies,
            Issue::ArmsControl,
            Issue::DiplomaticVictory,
        ]
    });
    let mut sim = restore(&s);
    for id in [A, B] {
        for target in [
            Target::Cost(UnitCost::Production),
            Target::Arms(A),
            Target::Player(A),
        ] {
            sim.execute(id, ballot(target, true)).unwrap();
        }
    }
    assert_eq!(points(&sim, A), 5);
    assert_eq!(
        sim.state().players().get(B).unwrap().arsenal.weapons,
        [2, 1]
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.edit_arsenal(B, |a| a.weapons = [1, 0]);
    w.edit_congress(|congress| congress.agenda = vec![Issue::EspionagePact]);
    let mut sim = restore(&s);
    let cmd = ballot(Target::Operation(Mission::SiphonFunds), false);
    assert!(
        sim.validate(A, &ballot(Target::Operation(Mission::GainSources), false))
            .is_err()
    );
    sim.execute(A, cmd.clone()).unwrap();
    assert_eq!(
        [A, B, C].map(|id| price(sim.state(), id)),
        [2 * base[0], 2 * base[1], base[2]]
    );
    let mut sim = restore(sim.state());
    sim.execute(B, cmd).unwrap();
    assert_eq!([A, B, C].map(|id| price(sim.state(), id)), base);
    assert_eq!(points(&sim, A), 6);
    assert_eq!(
        sim.state().players().get(B).unwrap().arsenal.weapons,
        [1, 0]
    );
}
