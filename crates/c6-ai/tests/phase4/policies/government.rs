use super::*;
use c6_ai::{HeuristicPolicy, Policy};
use c6_core::{GovernmentKind, PolicyKind};
use c6_rules::GameSpeed;
use c6_state::{
    ProductionItem, ProductionOrder,
    intelligence::{Contact, Gossip, Source},
};

fn govern(government: GovernmentKind) -> Command {
    Command::Progression(ProgressionOrder::SetGovernment { government })
}
fn policies(cards: &[PolicyKind]) -> Command {
    Command::Progression(ProgressionOrder::SetPolicies {
        policies: cards.to_vec(),
    })
}

fn ready(w: &mut WorldMut<'_>, id: PlayerId, x: u32) -> CityId {
    let (_, i) = stock_rules();
    let city = found(w, id, x);
    w.edit_city(city, |c| {
        c.queue.push(ProductionOrder {
            item: ProductionItem::Unit(i.warrior),
            cost: 100000,
            progress: 0,
            fraction: 0,
        })
    });
    let mut p = w.player_mut(id).unwrap();
    p.set_current_tech(Some(i.rocketry));
    p.set_current_civic(Some(i.c_foreign_trade));
    city
}

#[test]
fn partial_government_loadout_requires_completion_only_when_feasible() {
    let i = stock_rules().1;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(i.c_code_of_laws);
    });
    assert_eq!(sim.obligations(A), [Obligation::ChoosePolicies]);
    sim.execute(A, policies(&[i.urban_planning])).unwrap();
    assert_eq!(
        sim.validate(A, &Command::EndTurn),
        Err(CommandError::PendingObligation(Obligation::ChoosePolicies))
    );
    let cmd = HeuristicPolicy::new().choose_command(
        &PlayerView::from_simulator(&sim, A).unwrap(),
        &mut c6_core::Rng::from_seed(1),
    );
    sim.execute(A, cmd).unwrap();
    assert_eq!(
        sim.state().players().get(A).unwrap().active_policies.len(),
        2
    );
    assert!(sim.validate(A, &policies(&[])).is_err());
    assert!(sim.validate(A, &Command::EndTurn).is_ok());
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        p.set_government(i.autocracy);
        p.insert_civic(i.c_code_of_laws);
    });
    sim.execute(A, policies(&[i.discipline])).unwrap();
    assert!(sim.validate(A, &Command::EndTurn).is_ok());
}

#[test]
fn paid_unlock_allows_one_government_change_and_reuses_compatible_cards() {
    let i = stock_rules().1;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        ready(w, A, 2);
        ready(w, B, 19);
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(i.c_code_of_laws);
        p.insert_civic(i.c_political_philosophy);
        p.set_gold(100000);
        *p.active_policies_mut() = vec![i.discipline, i.god_king];
    });
    let price = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .policy_unlock_cost();
    assert!(price > 0);
    assert!(sim.validate(A, &govern(i.autocracy)).is_err());
    sim.execute(A, Command::Progression(ProgressionOrder::UnlockPolicies))
        .unwrap();
    assert!(sim.validate(A, &govern(i.chiefdom)).is_err());
    assert!(
        sim.validate(A, &Command::Progression(ProgressionOrder::UnlockPolicies))
            .is_err()
    );
    sim.execute(A, govern(i.autocracy)).unwrap();
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.gold, 100000 - price);
    assert_eq!(p.active_policies, [i.discipline, i.god_king]);
    assert!(sim.validate(A, &govern(i.oligarchy)).is_err());
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .available_governments()
            .is_empty()
    );
}

#[test]
fn anarchy_ends_at_culture_after_three_turns_at_both_extreme_speeds() {
    let i = stock_rules().1;
    for speed in [GameSpeed::Online, GameSpeed::Marathon] {
        let (mut sim, city) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            let home = ready(w, A, 2);
            ready(w, B, 19);
            w.add_city_building(home, i.shrine);
            w.set_met(A, B);
            w.edit_intelligence(|intel| {
                intel.record(
                    B,
                    A,
                    Contact {
                        since: 1,
                        level: 1,
                        source: Some(Source::Mission),
                        citizen: None,
                    },
                )
            });
            let mut p = w.player_mut(A).unwrap();
            p.insert_civic(i.c_code_of_laws);
            p.insert_civic(i.c_political_philosophy);
            p.set_government(i.autocracy);
            p.set_policy_unlocked_this_turn(true);
            *p.active_policies_mut() = vec![i.god_king, i.discipline];
            p.set_gold(50000);
            home
        });
        let start = sim.state().turn();
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .anarchy_turns(i.chiefdom),
            3
        );
        sim.execute(A, govern(i.chiefdom)).unwrap();
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.anarchy.as_ref().unwrap().ends, start + 3);
        assert_eq!(p.government, GovernmentKind::NONE);
        assert!(p.active_policies.is_empty());
        assert_eq!(
            PlayerView::from_simulator(&sim, A).unwrap().policy_slots(),
            [0; 4]
        );
        assert!(sim.validate(A, &govern(i.oligarchy)).is_err());
        assert!(sim.validate(A, &policies(&[i.god_king])).is_err());
        assert!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .gossip_reports()
                .iter()
                .any(|r| r.kind == Gossip::Anarchy(i.chiefdom))
        );
        let bytes = bincode::serialize(sim.state()).unwrap();
        let mut loaded = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
            .with_runtime_verification(true);
        for turn in 1..=3 {
            for id in [A, B] {
                sim.execute(id, Command::EndTurn).unwrap();
                loaded.execute(id, Command::EndTurn).unwrap();
                assert_eq!(sim.state(), loaded.state());
            }
            let p = sim.state().players().get(A).unwrap();
            assert_eq!(p.tech_progress[i.rocketry.index()], 0);
            assert!(p.gold < 50000);
            assert!(sim.state().cities().get(city).unwrap().queue[0].progress > 0);
            if turn < 3 {
                assert!(p.anarchy.is_some());
                assert_eq!(p.faith, 0);
                assert_eq!(p.civic_progress[i.c_foreign_trade.index()], 0);
            } else {
                assert!(p.anarchy.is_none());
                assert_eq!(p.government, i.chiefdom);
                assert!(p.faith > 0);
                assert!(p.civic_progress[i.c_foreign_trade.index()] > 0);
                assert_eq!(p.active_policies, [i.discipline]);
                assert!(p.policy_unlocked_this_turn);
                assert!(sim.obligations(A).contains(&Obligation::ChoosePolicies));
                assert!(sim.validate(A, &govern(i.autocracy)).is_err());
            }
        }
    }
}

#[test]
fn a_new_policy_slot_reopens_the_loadout_and_preserves_existing_cards() {
    let (r, i) = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = ready(w, A, 2);
        ready(w, B, 19);
        let turn = w.state().turn();
        let mut p = w.player_mut(A).unwrap();
        p.insert_civic(i.c_code_of_laws);
        p.set_last_policy_change(Some(turn));
        *p.active_policies_mut() = vec![i.discipline, i.god_king];
        let kind = r
            .wonders
            .iter()
            .find(|d| d.key == "forbidden_city")
            .unwrap()
            .kind;
        let runtime = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &runtime,
            city,
            ProductionItem::Wonder {
                kind,
                plot: plot(3),
            },
        );
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.policy_slots(), [1, 1, 0, 1]);
    assert_eq!(view.player().last_policy_change, None);
    assert_eq!(view.player().active_policies, [i.discipline, i.god_king]);
    assert!(sim.obligations(A).contains(&Obligation::ChoosePolicies));
    assert!(
        sim.validate(A, &policies(&[i.discipline, i.god_king, i.urban_planning]))
            .is_ok()
    );
}
