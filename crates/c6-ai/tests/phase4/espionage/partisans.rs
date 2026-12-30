use super::*;
use Mission::RecruitPartisans;
use c6_rules::barbarians::RecruitTag;
use c6_sim::state::espionage::{Escape, Spy, Station};

fn setup(variant: &str, occupied: bool, loyalty: i32, reveal: bool) -> (Simulator, CityId) {
    let rules = stock_rules();
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian],
        |w| {
            found(w, A, 2);
            let city = found(w, B, 16);
            let kind = rules
                .districts
                .iter()
                .find(|d| d.key == variant)
                .unwrap()
                .kind;
            w.set_met(A, B);
            w.edit_player_facts(B, |facts| {
                facts
                    .civics
                    .insert(rules.district(kind).prereq_civic.unwrap().index())
            });
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(15),
                },
            );
            w.edit_city(city, |c| {
                if occupied {
                    c.original_owner = A;
                }
                c.set_loyalty_q8(loyalty);
            });
            let market = rules
                .buildings
                .iter()
                .find(|b| b.key == "food_market")
                .unwrap()
                .kind;
            w.add_city_building(city, market);
            w.edit_city(city, |c| c.building_plots.push((market, plot(15))));
            w.edit_player_facts(B, |facts| {
                facts.techs.insert(
                    rules
                        .unit(c6_core::UnitKind::Spearman)
                        .prereq_tech
                        .unwrap()
                        .index(),
                )
            });
            w.edit_spies(A, |spies| {
                spies.push(Some(Spy {
                    station: Some(Station {
                        owner: B,
                        city,
                        assignment: None,
                    }),
                    ..Default::default()
                }))
            });
            if reveal {
                w.update_player_sight(C, |p, _, _| {
                    for i in 0..192 {
                        p.discovered.insert(i);
                    }
                });
            }
            c6_sim::progression::research::initialize(w);
            c6_sim::progression::great_people::initialize(w);
            *w.gameplay_rng() = roll_seed(206..216);
            city
        },
    )
}

#[test]
fn rebellion_levels_use_fractional_loyalty_and_original_ownership() {
    for (occupied, loyalty, extra) in [
        (false, 12800, 0),
        (true, 12800, 1),
        (false, 12799, 1),
        (true, 12799, 2),
    ] {
        let (mut sim, city) = setup("neighborhood", occupied, loyalty, true);
        sim.execute(A, operate(RecruitPartisans)).unwrap();
        let end = completion(&sim);
        assert_eq!(end, sim.state().turn() + 8);
        let after = advance(sim.snapshot(), end);
        assert_eq!(
            after
                .state()
                .players()
                .get(A)
                .unwrap()
                .espionage
                .missions()
                .last()
                .unwrap()
                .initial,
            Outcome::Success
        );
        let s = after.state();
        let units: Vec<_> = s
            .units()
            .iter()
            .filter(|(_, u)| u.owner == C)
            .map(|(_, u)| u)
            .collect();
        assert_eq!(units.len(), 2 + extra * 2);
        assert_eq!(units[0].plot, plot(14));
        for (i, u) in units.iter().enumerate() {
            assert_eq!(u.movement, MovementPoints::ZERO);
            assert_eq!(u.tribe, None);
            assert!(s.board().geometry().distance(plot(15), u.plot) <= 4);
            assert_ne!(u.plot, plot(15));
            assert_ne!(u.plot, plot(16));
            assert!(units[..i].iter().all(|v| v.plot != u.plot));
            let role = if i < 2 + extra {
                RecruitTag::AntiCavalry
            } else {
                RecruitTag::Ranged
            };
            assert_eq!(sim.rules().unit(u.kind).rebel_role, Some(role));
        }
        let d = s.board().district(plot(15)).unwrap();
        assert!(s.districts().get(d).unwrap().pillaged);
        assert!(
            s.cities()
                .get(city)
                .unwrap()
                .pillaged_buildings
                .iter_ones()
                .next()
                .is_some()
        );
        assert!(
            economy::can_produce(sim.rules(), s, city, ProductionItem::RepairDistrict(d)).is_ok()
        );
    }
}

#[test]
fn failed_placements_consume_ids_and_exposed_success_pillages_mbanza_before_escape() {
    let (sim, _) = setup("mbanza", false, 12800, false);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.edit_spies(A, |spies| {
        let p = &mut spies[0].as_mut().unwrap().promotions;
        p.insert(promotion("spy_guerilla_leader"));
        p.insert(promotion("spy_linguist"));
    });
    *w.gameplay_rng() = roll_seed(135..160); // 12 succeeds exposed with Guerilla Leader.
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, operate(RecruitPartisans)).unwrap();
    let end = completion(&sim);
    assert_eq!(end, sim.state().turn() + 6);
    let after = advance(sim.snapshot(), end);
    let s = after.state();
    assert_eq!(
        s.players().get(A).unwrap().espionage.spies[0]
            .unwrap()
            .escape,
        Some(Escape::Applied)
    );
    assert_eq!(s.units().slot_count(), sim.state().units().slot_count() + 2);
    assert!(s.players().get(C).unwrap().units.is_empty());
    assert!(
        s.districts()
            .get(s.board().district(plot(15)).unwrap())
            .unwrap()
            .pillaged
    );
}

#[test]
fn interrupted_recruitment_rolls_immediately_at_the_center_after_reset() {
    let (mut sim, city) = setup("neighborhood", false, 12800, true);
    sim.execute(A, operate(RecruitPartisans)).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let kind = w
        .state()
        .districts()
        .get(w.state().board().district(plot(15)).unwrap())
        .unwrap()
        .kind;
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind,
            plot: plot(17),
        },
    );
    let other = state.board().district(plot(17)).unwrap();
    for fallout in [true, false] {
        let mut snapshot = state.clone();
        let mut w = snapshot.world_mut(&mut context);
        if fallout {
            w.set_fallout(plot(17), 20)
        } else {
            w.edit_district(other, |d| d.pillaged = true);
        }
        // The base TurnStartCheck aborts but falls through to the XP1
        // resolver. The early roll uses the center, even for pillage.
        let after = advance(snapshot, sim.state().turn() + 1);
        assert_ne!(after.state().rng(), sim.state().rng());
        assert_eq!(
            after
                .state()
                .players()
                .get(A)
                .unwrap()
                .espionage
                .missions()
                .last()
                .unwrap()
                .initial,
            Outcome::Success
        );
        let s = after.state();
        let intel = &s.players().get(A).unwrap().espionage;
        assert!(matches!(
            intel.intel()[0].kind,
            c6_sim::state::espionage::SpyFact::Aborted {
                mission: RecruitPartisans,
                ..
            }
        ));
        assert_eq!(intel.missions()[0].plot, plot(16));
        assert_eq!(s.players().get(C).unwrap().units.len(), 2);
        for (x, pillaged) in [(15, false), (16, true), (17, !fallout)] {
            assert_eq!(
                s.districts()
                    .get(s.board().district(plot(x)).unwrap())
                    .unwrap()
                    .pillaged,
                pillaged
            );
        }
    }
}

#[test]
fn escape_after_interrupted_recruitment_has_no_active_operation_to_update() {
    let (mut sim, _) = setup("neighborhood", false, 12800, true);
    sim.execute(A, operate(RecruitPartisans)).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_fallout(plot(15), 20);
    *w.gameplay_rng() = roll_seed(181..196);
    let mut after = advance(state, sim.state().turn() + 1);
    let a = after.state().players().get(A).unwrap().espionage.spies[0].unwrap();
    assert_eq!(
        a.escape,
        Some(Escape::InterruptedPartisans { success: true })
    );
    assert!(a.station.unwrap().assignment.is_none());
    after
        .execute(
            A,
            Command::Espionage(Order::Escape {
                spy: 0,
                route: c6_core::DistrictKind::CityCenter,
            }),
        )
        .unwrap();
    let intel = &after.state().players().get(A).unwrap().espionage;
    assert_eq!(intel.missions()[0].initial, Outcome::SuccessMustEscape);
    assert_eq!(intel.missions()[0].escape, None);
}
