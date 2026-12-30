use super::*;
use c6_core::ReligionId;
use c6_core::{BeliefId, UnitKind};
use c6_sim::ReligionOrder;
use c6_sim::progression::religion;

#[test]
fn founder_enhancer_and_worship_can_be_chosen_in_any_order() {
    let choices = [BeliefId::Tithe, belief("scripture"), belief("mosque")];
    let same_classes = [
        belief("pilgrimage"),
        belief("holy_order"),
        belief("cathedral"),
    ];
    for first in 0..3 {
        for second in (0..3).filter(|&i| i != first) {
            let (mut sim, (prophet, apostles)) = scenario(&[PlayerKind::Major; 2], |w| {
                let home = found(w, A, 2);
                found(w, B, 18);
                economy::complete_item(
                    w,
                    home,
                    ProductionItem::District {
                        kind: c6_core::DistrictKind::HolySite,
                        plot: plot(3),
                    },
                );
                w.edit_player_facts(A, |facts| facts.pantheon = Some(BeliefId::GodOfCraftsmen));
                (
                    spawn(w, A, UnitKind::GreatProphet, 3),
                    [
                        spawn(w, A, UnitKind::Apostle, 2),
                        spawn(w, A, UnitKind::Apostle, 1),
                    ],
                )
            });
            let choose = |other| {
                Command::Religion(ReligionOrder::FoundReligion {
                    prophet,
                    founder_belief: other,
                    follower_belief: BeliefId::WorkEthic,
                })
            };
            for bad in [
                BeliefId::GodOfCraftsmen,
                BeliefId::WorkEthic,
                BeliefId::NONE,
            ] {
                assert!(sim.validate(A, &choose(bad)).is_err());
            }
            sim.execute(A, choose(choices[first])).unwrap();
            let id = sim.state().players().get(A).unwrap().religion.unwrap();
            assert_eq!(
                sim.state()
                    .religions()
                    .get(id)
                    .unwrap()
                    .founder_belief
                    .is_some(),
                first == 0
            );
            let third = 3 - first - second;
            for (apostle, index) in apostles.into_iter().zip([second, third]) {
                let mut state = sim.snapshot();
                let mut context = c6_sim::SimRuntime::setup();
                state
                    .world_mut(&mut context)
                    .edit_unit(apostle, |u| u.religion = Some(id));
                sim = Simulator::from_snapshot(state);
                assert!(
                    !sim.rules()
                        .beliefs
                        .iter()
                        .map(|b| b.id)
                        .filter(|&id| {
                            c6_sim::progression::religion::can_evangelize(
                                sim.rules(),
                                sim.state(),
                                A,
                                apostle,
                                id,
                            )
                            .is_ok()
                        })
                        .any(|b| b == same_classes[first])
                );
                assert!(
                    sim.rules()
                        .beliefs
                        .iter()
                        .map(|b| b.id)
                        .filter(|&id| {
                            c6_sim::progression::religion::can_evangelize(
                                sim.rules(),
                                sim.state(),
                                A,
                                apostle,
                                id,
                            )
                            .is_ok()
                        })
                        .any(|b| b == choices[index])
                );
                sim.execute(
                    A,
                    Command::Religion(ReligionOrder::EvangelizeBelief {
                        apostle,
                        belief: choices[index],
                    }),
                )
                .unwrap();
                assert!(sim.state().units().get(apostle).is_none());
                assert_eq!(
                    sim.state().players().get(A).unwrap().ages.era_score,
                    if index == third { 7 } else { 3 }
                );
            }
            let rel = sim.state().religions().get(id).unwrap();
            assert_eq!(rel.founder_belief, choices[0]);
            assert_eq!(rel.enhancer, Some(choices[1]));
            assert_eq!(rel.worship, Some(choices[2]));
        }
    }
}

#[test]
fn evangelization_targets_the_players_faith_but_spreading_requires_the_units_faith() {
    let r = stock_rules();
    let (mut sim, (own, other, apostle)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let rival = found(w, B, 17);
        let p = spawn(w, A, UnitKind::GreatProphet, 2);
        let own =
            religion::apply_found_religion(w, A, p, city, BeliefId::Tithe, BeliefId::WorkEthic);
        let p = spawn(w, B, UnitKind::GreatProphet, 17);
        let other = religion::apply_found_religion(
            w,
            B,
            p,
            rival,
            belief("pilgrimage"),
            BeliefId::ChoralMusic,
        );
        let apostle = spawn(w, A, UnitKind::Apostle, 2);
        let valid = |w: &WorldMut<'_>| {
            religion::can_evangelize(r, w.state(), A, apostle, belief("scripture"))
        };
        assert!(religion::can_spread_religion(r, w.state(), A, apostle).is_err());
        w.edit_unit(apostle, |u| u.religion = Some(other));
        assert_eq!(
            religion::can_spread_religion(r, w.state(), A, apostle),
            Ok((city, other))
        );
        w.move_unit(apostle, plot(10));
        assert!(valid(w).is_err());
        w.move_unit(apostle, plot(3));
        w.edit_unit(apostle, |u| u.charges -= 1);
        assert!(valid(w).is_err());
        w.edit_unit(apostle, |u| u.charges += 1);
        assert_eq!(valid(w), Ok(own));
        (own, other, apostle)
    });
    let scripture = belief("scripture");
    sim.execute(
        A,
        Command::Religion(ReligionOrder::EvangelizeBelief {
            apostle,
            belief: scripture,
        }),
    )
    .unwrap();
    let enhancer = |id: ReligionId| sim.state().religions().get(id).unwrap().enhancer;
    assert_eq!(enhancer(own), Some(scripture));
    assert_eq!(enhancer(other), None);
}
