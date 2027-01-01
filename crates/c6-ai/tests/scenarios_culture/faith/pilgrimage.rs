//! A controlled opening on the README map. All orders after the starting
//! snapshot, including both Prophet actions and the final conversion, run
//! through the simulator. No injected religion, pressure, charges or victory.
use super::*;
use c6_ai::{HeuristicPolicy, Policy};
use c6_core::{BeliefId, BuildingKind, DistrictKind, UnitKind};
use c6_core::{ReligionId, Rng};
use c6_rules::{GreatPersonClass::Prophet, Leader};
use c6_sim::state::{Phase, VictoryKind};
use c6_sim::{
    MatchConfig,
    progression::great_people::{Currency, Order},
};

fn start() -> (Simulator, CityId, CityId, CityId) {
    let mut s = Simulator::new_stock(MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap()
    .snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // Rome follows scripted orders here, including moving the Prophet on recruitment.
    w.set_computer_difficulty(A, None);
    let mut capital = |actor, location, name: &str| {
        let p = w.state().players().get(actor).unwrap();
        assert_eq!(p.start_plot, Some(PlotId::new(location)));
        let settler = *p
            .units
            .iter()
            .find(|&&id| w.state().units().get(id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        w.set_faith(actor, 300000);
        lifecycle::apply_found_city(&mut w, actor, settler, PlotId::new(location), name.into())
    };
    let rome = capital(A, 741, "Rome");
    let china = capital(B, 494, "Chang'an");
    let settler = spawn(&mut w, A, UnitKind::Settler, 1);
    w.move_unit(settler, PlotId::new(498));
    let frontier =
        lifecycle::apply_found_city(&mut w, A, settler, PlotId::new(498), "Ostia".into());
    w.set_city_population(china, 5);
    for (city, site) in [(rome, 697), (frontier, 497), (china, 539)] {
        economy::complete_item(
            &mut w,
            city,
            ProductionItem::District {
                kind: DistrictKind::HolySite,
                plot: PlotId::new(site),
            },
        );
        w.add_city_building(city, BuildingKind::Shrine);
        w.add_city_building(city, BuildingKind::Temple);
    }
    w.change_person_points(A, Prophet, 6000);
    c6_sim::visibility::refresh_all(&mut w);
    (Simulator::from_snapshot(s), rome, frontier, china)
}

fn reload(sim: &Simulator) -> Simulator {
    let bytes = bincode::serialize(sim.state()).unwrap();
    let restored = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
    assert_eq!(sim.state(), restored.state());
    restored
}
fn issue(sim: &mut Simulator, command: Command) {
    let actor = sim.state().active_player();
    sim.execute(actor, command.clone())
        .unwrap_or_else(|e| panic!("turn {} {actor:?} {command:?} {e:?}", sim.state().turn()));
}
pub(super) fn next(sim: &mut Simulator, player: PlayerId) {
    let mut rng = Rng::from_seed(1);
    let mut policy = HeuristicPolicy::new();
    for _ in 0..=sim.state().players().len() {
        let actor = sim.state().active_player();
        while !sim.obligations(actor).is_empty() {
            let view = PlayerView::from_simulator(sim, actor).unwrap();
            let cmd = policy.choose_command(&view, &mut rng);
            issue(sim, cmd);
        }
        issue(sim, Command::EndTurn);
        if sim.state().active_player() == player {
            return;
        }
    }
    panic!("unreachable player");
}
fn step(sim: &mut Simulator, unit: UnitId, to: u32) {
    issue(
        sim,
        Command::Movement(MovementOrder::MoveUnit {
            unit,
            to: PlotId::new(to),
        }),
    );
}
fn buy(sim: &mut Simulator, city: CityId, unit: UnitKind) -> UnitId {
    let actor = sim.state().active_player();
    issue(
        sim,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city,
            item: c6_sim::state::ProductionItem::Unit(unit),
        }),
    );
    let id = *sim
        .state()
        .players()
        .get(actor)
        .unwrap()
        .units
        .last()
        .unwrap();
    assert_eq!(sim.state().units().get(id).unwrap().kind, unit);
    id
}
fn spread(unit: UnitId) -> Command {
    Command::Religion(ReligionOrder::SpreadReligion { unit })
}
fn establish(
    sim: &mut Simulator,
    actor: PlayerId,
    site: u32,
    pantheon: BeliefId,
    founder_belief: BeliefId,
    follower_belief: BeliefId,
) -> ReligionId {
    issue(
        sim,
        Command::Religion(ReligionOrder::FoundPantheon { belief: pantheon }),
    );
    let p = sim.state().players().get(actor).unwrap();
    let prophet = *p
        .units
        .iter()
        .find(|&&u| sim.state().units().get(u).unwrap().kind == UnitKind::GreatProphet)
        .unwrap();
    let cmd = Command::Religion(ReligionOrder::FoundReligion {
        prophet,
        founder_belief,
        follower_belief,
    });
    assert!(sim.validate(actor, &cmd).is_err());
    step(sim, prophet, site);
    let mut combined = reload(sim);
    issue(&mut combined, cmd);
    let kind = sim.state().available_religions().next().unwrap();
    for action in [
        ReligionOrder::ActivateProphet { prophet },
        ReligionOrder::DefineReligion {
            kind,
            custom_name: None,
        },
        ReligionOrder::AddBelief {
            belief: follower_belief,
        },
        ReligionOrder::AddBelief {
            belief: founder_belief,
        },
    ] {
        issue(sim, Command::Religion(action));
        *sim = reload(sim);
        assert!(
            !sim.obligations(actor)
                .iter()
                .any(|o| matches!(o, Obligation::ChooseReligion | Obligation::ChooseBelief))
        );
    }
    assert_eq!(combined.state(), sim.state());
    assert!(sim.state().units().get(prophet).is_none());
    sim.state().players().get(actor).unwrap().religion.unwrap()
}

#[test]
fn seeded_duel_from_both_prophets_to_the_winning_spread() {
    let r = stock_rules();
    let (mut sim, rome, frontier, china) = start();
    let offer = sim.state().great_people().offer(Prophet).unwrap();
    issue(&mut sim, Command::GreatPerson(Order::Recruit(offer.person)));
    let roman = establish(
        &mut sim,
        A,
        697,
        BeliefId::GodOfCraftsmen,
        BeliefId::Tithe,
        BeliefId::WorkEthic,
    );
    for city in [rome, frontier] {
        assert_eq!(
            sim.state().cities().get(city).unwrap().majority_religion(),
            Some(roman)
        );
    }
    let apostles = [
        buy(&mut sim, rome, UnitKind::Apostle),
        buy(&mut sim, rome, UnitKind::Apostle),
    ];
    let missionary = buy(&mut sim, frontier, UnitKind::Missionary);
    next(&mut sim, B);
    let offer = sim.state().great_people().offer(Prophet).unwrap();
    issue(
        &mut sim,
        Command::GreatPerson(Order::Patronize(offer.person, Currency::Faith)),
    );
    assert!(sim.state().great_people().offer(Prophet).is_none());
    next(&mut sim, A);
    for (apostle, belief) in apostles
        .into_iter()
        .zip([belief("scripture"), belief("mosque")])
    {
        issue(
            &mut sim,
            Command::Religion(ReligionOrder::Evangelize { apostle }),
        );
        sim = reload(&sim);
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .pending_beliefs()
                .any(|b| b == belief)
        );
        issue(
            &mut sim,
            Command::Religion(ReligionOrder::AddBelief { belief }),
        );
        assert!(sim.state().units().get(apostle).is_none());
    }
    // The first opening preceded evangelization, so Ostia sent only
    // the two base points from its Holy Site.
    step(&mut sim, missionary, 496);
    next(&mut sim, B);
    assert_eq!(
        sim.state().cities().get(china).unwrap().pressure_q8(roman),
        2 * 256
    );
    let qin = establish(
        &mut sim,
        B,
        539,
        belief("divine_spark"),
        belief("pilgrimage"),
        BeliefId::ChoralMusic,
    );
    let inquisitor_kind = r
        .units
        .iter()
        .find(|d| d.flags.requires_inquisition)
        .unwrap()
        .kind;
    assert!(
        sim.validate(
            B,
            &Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Faith,
                city: china,
                item: c6_sim::state::ProductionItem::Unit(inquisitor_kind)
            })
        )
        .is_err()
    );
    let apostle = buy(&mut sim, china, UnitKind::Apostle);
    next(&mut sim, A);
    // Founding displaced Roman pressure. Scripture now boosts the next wave.
    assert_eq!(
        sim.state().cities().get(china).unwrap().pressure_q8(roman),
        640
    );
    let attacker = buy(&mut sim, frontier, UnitKind::Apostle);
    step(&mut sim, missionary, 495);
    next(&mut sim, B);
    issue(
        &mut sim,
        Command::Religion(ReligionOrder::LaunchInquisition { apostle }),
    );
    assert!(sim.state().units().get(apostle).is_none());
    let inquisitor = buy(&mut sim, china, inquisitor_kind);
    assert!(sim.validate(B, &spread(inquisitor)).is_err());
    next(&mut sim, A);
    let apostle = attacker;
    let choices = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_legal_promotions(apostle)
        .collect::<Vec<_>>();
    let promotion = choices[0];
    issue(
        &mut sim,
        Command::Unit(UnitOrder::PromoteUnit {
            unit: apostle,
            promotion,
        }),
    );
    for left in (0..3).rev() {
        let c = sim.state().cities().get(china).unwrap();
        let own = c.pressure_q8(roman);
        let rival = c.pressure_q8(qin);
        issue(&mut sim, spread(missionary));
        let c = sim.state().cities().get(china).unwrap();
        assert_eq!(c.pressure_q8(roman), own + 200 * 256);
        assert_eq!(c.pressure_q8(qin), rival * 90 / 100);
        assert_eq!(
            sim.state().units().get(missionary).map(|u| u.charges),
            (left > 0).then_some(left)
        );
        assert!(sim.validate(A, &spread(missionary)).is_err());
        assert!(sim.state().victory().is_none());
        if left == 2 {
            next(&mut sim, B);
            let before = sim.state().cities().get(china).unwrap().pressure_q8(roman);
            issue(
                &mut sim,
                Command::Religion(ReligionOrder::RemoveHeresy { inquisitor }),
            );
            assert_eq!(
                sim.state().cities().get(china).unwrap().pressure_q8(roman),
                before / 4
            );
            assert_eq!(sim.state().units().get(inquisitor).unwrap().charges, 2);
            sim = reload(&sim);
        }
        if left > 0 {
            next(&mut sim, A);
        }
    }
    step(&mut sim, apostle, 496);
    next(&mut sim, A);
    step(&mut sim, apostle, 495);
    // Entering the defending Inquisitor’s zone of control ends the move.
    assert!(sim.state().units().get(apostle).unwrap().movement.is_zero());
    next(&mut sim, A);
    let attacks = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_legal_attacks(apostle)
        .collect::<Vec<_>>();
    let attack = attacks
        .iter()
        .find(|a| a.target_plot == PlotId::new(539))
        .unwrap();
    assert!(attack.forecast.defender_strength >= 125);
    let charges = sim.state().units().get(apostle).unwrap().charges;
    issue(
        &mut sim,
        Command::Combat(CombatOrder::Attack {
            attacker: apostle,
            mode: AttackMode::Theological,
            plot: PlotId::new(539),
        }),
    );
    assert_eq!(sim.state().units().get(apostle).unwrap().charges, charges);
    assert!(!sim.state().is_at_war(A, B));
    next(&mut sim, A);
    for _ in 0..charges {
        let mut restored = reload(&sim);
        let turn = sim.state().turn();
        sim.execute(A, spread(apostle)).unwrap();
        issue(&mut restored, spread(apostle));
        assert_eq!(sim.state(), restored.state());
        if let Some(v) = sim.state().victory() {
            assert_eq!((v.kind, v.turn, v.winner), (VictoryKind::Religion, turn, A));
            assert_eq!(sim.state().phase(), Phase::Finished);
            assert_eq!(
                sim.state().cities().get(china).unwrap().majority_religion(),
                Some(roman)
            );

            assert_eq!(reload(&sim).state().victory(), Some(v));
            return;
        }
        next(&mut sim, A);
    }
    panic!("apostle exhausted without a conversion");
}

#[test]
fn religious_formation_counts_faith_across_owners_and_defends_with_local_site_yields() {
    let r = stock_rules();
    let inq = r
        .units
        .iter()
        .find(|d| d.flags.requires_inquisition)
        .unwrap()
        .kind;
    for district in [DistrictKind::HolySite, DistrictKind::Lavra] {
        let (sim, attacker) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 10);
            let p = spawn(w, A, UnitKind::GreatProphet, 2);
            let first = c6_sim::progression::religion::apply_found_religion(
                w,
                A,
                p,
                home,
                BeliefId::Tithe,
                BeliefId::WorkEthic,
            );
            let p = spawn(w, B, UnitKind::GreatProphet, 10);
            let second = c6_sim::progression::religion::apply_found_religion(
                w,
                B,
                p,
                away,
                belief("pilgrimage"),
                BeliefId::ChoralMusic,
            );
            economy::complete_item(
                w,
                away,
                ProductionItem::District {
                    kind: district,
                    plot: plot(9),
                },
            );
            w.add_city_building(away, BuildingKind::Shrine);
            w.add_city_building(away, BuildingKind::Temple);
            let attacker = spawn(w, A, inq, 8);
            w.set_unit_religion(attacker, Some(first));
            let defender = spawn(w, B, inq, 9);
            w.set_unit_religion(defender, Some(second));
            w.set_unit_hp(defender, 94);
            // This third religious unit belongs to B but flanks for A.
            let flank = spawn(w, B, UnitKind::Missionary, 10);
            w.set_unit_religion(flank, Some(first));
            let support = spawn(w, A, UnitKind::Missionary, 11);
            let n = w.state().board().geometry().neighbors_raw(plot(9))[0];
            w.move_unit(support, n);
            w.set_unit_religion(support, Some(second));
            attacker
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let forecast = view.iter_legal_attacks(attacker).next().unwrap().forecast;
        let site = (economy::district_adjacency_yields(sim.state(), district, plot(9)).faith
            + r.building(BuildingKind::Shrine).yields.faith
            + r.building(BuildingKind::Temple).yields.faith)
            / 100;
        // GetReligiousTerrainBonus retains only the last AllowsHolyCity
        // row (Lavra), even when the ordinary Holy Site produces Faith.
        assert!(site > 0);
        let site = if district == DistrictKind::Lavra {
            site
        } else {
            0
        };
        assert_eq!(forecast.attacker_strength, 75 + 2);
        // Q8 wound penalty rounds to one, even below ten damage.
        assert_eq!(forecast.defender_strength, 75 + 35 + 15 + site + 2 - 1);
    }
}

#[test]
fn theological_pressure_uses_the_winners_final_plot_after_checking_military_escorts() {
    for escorted in [true, false] {
        let (mut sim, (attacker, edge, faith)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let edge = found(w, B, 14);
            let away = found(w, B, 20);
            let p = spawn(w, A, UnitKind::GreatProphet, 2);
            let faith = c6_sim::progression::religion::apply_found_religion(
                w,
                A,
                p,
                home,
                BeliefId::Tithe,
                BeliefId::WorkEthic,
            );
            let p = spawn(w, B, UnitKind::GreatProphet, 20);
            let other = c6_sim::progression::religion::apply_found_religion(
                w,
                B,
                p,
                away,
                belief("pilgrimage"),
                BeliefId::ChoralMusic,
            );
            let attacker = spawn(w, A, UnitKind::Apostle, 7);
            let defender = spawn(w, B, UnitKind::Missionary, 8);
            w.set_unit_religion(attacker, Some(faith));
            w.set_unit_religion(defender, Some(other));
            w.set_unit_hp(defender, 1);
            if escorted {
                spawn(w, B, UnitKind::Warrior, 8);
            }
            (attacker, edge, faith)
        });
        issue(
            &mut sim,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode: AttackMode::Theological,
                plot: plot(8),
            }),
        );
        let u = sim.state().units().get(attacker).unwrap();
        assert_eq!(u.plot, plot(if escorted { 7 } else { 8 }));
        assert!(u.movement.is_zero());
        assert_eq!(
            sim.state().cities().get(edge).unwrap().pressure_q8(faith),
            if escorted { 0 } else { 250 * 256 }
        );
    }
}

#[test]
fn visible_spread_forecasts_match_wounded_promotions_missionary_and_purge() {
    let r = stock_rules();
    let inq = r
        .units
        .iter()
        .find(|d| d.flags.requires_inquisition)
        .unwrap()
        .kind;
    for (kind, promotion, pressure, keep) in [
        (UnitKind::Missionary, None, 173, 90),
        (UnitKind::Apostle, Some("translator"), 579, 75),
        (UnitKind::Apostle, Some("proselytizer"), 193, 25),
        (inq, None, 123, 25),
    ] {
        let purge = kind == inq;
        let (mut sim, (unit, city, faith, rival)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let city = found(w, if purge { A } else { B }, 9);
            let other = found(w, B, 18);
            let p = spawn(w, A, UnitKind::GreatProphet, 2);
            let faith = c6_sim::progression::religion::apply_found_religion(
                w,
                A,
                p,
                home,
                BeliefId::Tithe,
                BeliefId::WorkEthic,
            );
            let p = spawn(w, B, UnitKind::GreatProphet, 18);
            let rival = c6_sim::progression::religion::apply_found_religion(
                w,
                B,
                p,
                other,
                belief("pilgrimage"),
                BeliefId::ChoralMusic,
            );
            w.set_city_population(city, 5);
            w.add_city_religion_pressure(city, rival, 400);
            let unit = spawn(w, A, kind, 8);
            w.set_unit_religion(unit, Some(faith));
            w.set_unit_hp(unit, 73);
            w.set_unit_charges(unit, 1);
            if let Some(key) = promotion {
                w.grant_unit_promotion(
                    unit,
                    r.promotions
                        .iter()
                        .find(|p| p.key == key)
                        .unwrap()
                        .kind
                        .index(),
                );
            };
            (unit, city, faith, rival)
        });
        let snapshot = sim.snapshot();
        assert!(c6_sim::progression::religion::forecast_spread(sim.state(), B, unit).is_none());
        let forecast =
            c6_sim::progression::religion::forecast_spread(sim.state(), A, unit).unwrap();
        assert_eq!(sim.state(), &snapshot);
        assert_eq!(
            (forecast.city, forecast.religion, forecast.remove_heresy),
            (city, faith, purge)
        );
        issue(
            &mut sim,
            if purge {
                Command::Religion(ReligionOrder::RemoveHeresy { inquisitor: unit })
            } else {
                spread(unit)
            },
        );
        assert!(sim.state().units().get(unit).is_none());
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.pressure_q8(faith), pressure * 256);
        assert_eq!(c.pressure_q8(rival), 400 * keep * 256 / 100);
        assert_eq!(c.pressure_q8(ReligionId::NONE), 250 * 256);
        assert_eq!(c.followers(faith), forecast.followers);
        assert_eq!(c.majority_religion(), forecast.majority);
    }
}

#[test]
fn founding_and_inquisition_choices_refresh_on_movement_and_consumption() {
    let (mut sim, rome, _, _) = start();
    let person = sim.state().great_people().offer(Prophet).unwrap().person;
    issue(&mut sim, Command::GreatPerson(Order::Recruit(person)));
    let prophet = sim
        .state()
        .players()
        .get(A)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&id| sim.state().units().get(id).unwrap().kind == UnitKind::GreatProphet)
        .unwrap();
    let choices = |s: &Simulator| {
        if c6_sim::progression::religion::founding_site(s.state(), A, prophet).is_err() {
            return Vec::new();
        }
        s.rules()
            .beliefs
            .iter()
            .filter(|b| {
                b.kind != c6_rules::BeliefKind::Pantheon
                    && !c6_sim::progression::religion::belief_claimed(s.state(), b.id)
            })
            .map(|b| b.id)
            .collect()
    };
    issue(
        &mut sim,
        Command::Religion(ReligionOrder::FoundPantheon {
            belief: BeliefId::GodOfCraftsmen,
        }),
    );
    assert!(choices(&sim).is_empty());
    step(&mut sim, prophet, 697);
    let available = choices(&sim);
    assert_eq!(available.len(), 36);
    assert!(available.contains(&belief("mosque")));
    assert!(available.contains(&belief("scripture")));
    issue(
        &mut sim,
        Command::Religion(ReligionOrder::FoundReligion {
            prophet,
            founder_belief: belief("mosque"),
            follower_belief: BeliefId::WorkEthic,
        }),
    );
    assert!(choices(&sim).is_empty());
    let first = buy(&mut sim, rome, UnitKind::Apostle);
    let second = buy(&mut sim, rome, UnitKind::Apostle);
    let can_launch =
        |s: &Simulator, u| c6_sim::progression::religion::can_launch_inquisition(s.state(), A, u);
    assert!(!can_launch(&sim, first) && !can_launch(&sim, second));
    next(&mut sim, A);
    assert!(can_launch(&sim, first) && can_launch(&sim, second));
    issue(
        &mut sim,
        Command::Religion(ReligionOrder::LaunchInquisition { apostle: first }),
    );
    assert!(!can_launch(&sim, first) && !can_launch(&sim, second));
}

mod campaigns;
mod religious_orders;

mod transitions;
