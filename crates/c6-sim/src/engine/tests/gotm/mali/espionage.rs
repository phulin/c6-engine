//! Dated queues, ballots and final modifiers checked against 785829 by mali_226.py.
use super::*;
use crate::state::{
    congress::{Issue, Resolution, Target, Vote},
    espionage::{Mission::*, Spy, Station},
};
use crate::{
    diplomacy::congress,
    espionage::{self as spies, Order},
};
use c6_core::BuildingKind;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_pact_and_niani_operation_clocks() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let mali = PlayerId::new(0);
    let babylon = PlayerId::new(1);
    let other = PlayerId::new(4);
    let city = shows::found(&mut w, mali, 3059);
    for (n, kind, name) in [
        (2974, republic::hub(), "DISTRICT_SUGUBA"),
        (
            3056,
            c6_core::DistrictKind::IndustrialZone,
            "DISTRICT_INDUSTRIAL_ZONE",
        ),
    ] {
        w.transfer_territory(city, PlotId::new(n as u32));
        republic::district(&pair, &mut w, city, n, kind, name);
    }
    w.add_city_building(city, BuildingKind::Workshop);
    w.edit_city(city, |c| {
        c.building_plots
            .push((BuildingKind::Workshop, PlotId::new(3056)))
    });
    let rookie = Spy {
        station: Some(Station {
            city,
            owner: mali,
            assignment: None,
        }),
        ..Spy::default()
    };
    let mut guard = Spy { rank: 1, ..rookie };
    guard.promotions.insert(
        r.promotions
            .iter()
            .find(|p| p.key == "spy_seduction")
            .unwrap()
            .kind
            .index(),
    );
    w.edit_spies(babylon, |a| a.extend([Some(guard), Some(rookie)]));
    w.edit_spies(other, |a| a.push(Some(rookie)));
    let mut events = Vec::new();
    for (turn, actor, spy, mission) in [
        (238, babylon, 1, SiphonFunds),
        (239, babylon, 0, SabotageProduction),
        (242, other, 0, SiphonFunds),
    ] {
        w.set_turn(turn);
        if turn == 239 {
            w.congress_mut().agenda = vec![Issue::EspionagePact];
            for (seat, target) in [
                NeutralizeGovernor,
                GreatWorkHeist,
                RecruitPartisans,
                FabricateScandal,
                FabricateScandal,
                SabotageProduction,
                BreachDam,
                StealTechBoost,
            ]
            .into_iter()
            .enumerate()
            {
                let actor = PlayerId::new(seat as u32);
                let vote = Vote {
                    choice: Resolution {
                        target: Target::Operation(target),
                        support: seat != 0,
                    },
                    votes: 1,
                };
                congress::validate(w.state(), actor, vote).unwrap();
                congress::cast(&mut w, actor, vote);
            }
            congress::resolve(&mut w);
            events.extend(w.runtime_mut().take_notices());
            assert_eq!(
                w.state()
                    .congress()
                    .outcome(Target::Operation(FabricateScandal)),
                Some(true)
            );
        }
        let order = Order::Operate { spy, mission };
        spies::validate(r, w.state(), actor, order).unwrap();
        spies::apply(&mut w, actor, order);
        events.extend(w.runtime_mut().take_notices());
    }
    // Import the final policy and peak. Neither the enactment nor the
    // highest intervening city yield is dated by the spy records.
    w.set_turn(243);
    let card = r
        .policies
        .iter()
        .find(|p| p.key == "machiavellianism")
        .unwrap()
        .kind;
    w.player_mut(babylon)
        .unwrap()
        .active_policies_mut()
        .push(card);
    w.edit_spies(babylon, |a| {
        a[1].as_mut()
            .unwrap()
            .station
            .as_mut()
            .unwrap()
            .assignment
            .as_mut()
            .unwrap()
            .siphon = 9656
    });
    spies::settle(&mut w, babylon);
    events.extend(w.runtime_mut().take_notices());
    for (actor, index, plot, deadline, peak) in [
        (babylon, 1, 2974, 246, 9656),
        (babylon, 0, 3056, 247, 0),
        (other, 0, 2974, 250, 0),
    ] {
        let at = w.state().players().get(actor).unwrap().espionage.spies[index]
            .unwrap()
            .station
            .unwrap();
        let job = at.assignment.unwrap();
        assert_eq!(spies::post_plot(r, w.state(), at), Some(PlotId::new(plot)));
        assert_eq!((job.completes, job.siphon), (deadline, peak));
    }
    // Compare new-order previews after a controlled cancellation. No
    // completed mission, route or random outcome is inferred here.
    for (actor, spy, expected) in [(babylon, 1, 6), (other, 0, 8)] {
        spies::apply(&mut w, actor, Order::Recall { spy });
        events.extend(w.runtime_mut().take_notices());
        for mission in [SiphonFunds, ListeningPost, FomentUnrest] {
            assert_eq!(
                spies::mission_briefing(r, w.state(), actor, spy, mission)
                    .unwrap()
                    .turns,
                expected
            );
        }
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_grievances_at_declaration_and_interception() {
    use crate::diplomacy::{apply_declare_war, statements};
    use crate::state::diplomacy::{Deal, GrievanceReason::*, PromiseKind, Terms};
    use c6_rules::modifier::opinion::Opinion;

    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [mali, babylon, france, norway, maya] = [0, 1, 2, 4, 6].map(PlayerId::new);

    // Declaration controls only. Carry the T79 charge forward to supply
    // the sign at T182. The intervening peace and decay are not replayed.
    w.set_turn(79);
    w.record_grievances(maya, babylon, 150, WarDeclared);
    for (turn, from, to) in [
        (104, mali, france),
        (166, mali, babylon),
        (181, babylon, france),
    ] {
        w.set_turn(turn);
        w.set_met(from, to);
        w.add_deal(Deal {
            from,
            to,
            active: true,
            expires: turn + 30,
            terms: Terms {
                friendship: true,
                ..Default::default()
            },
        });
        if turn == 104 {
            w.set_met(norway, mali);
            w.set_met(norway, france);
            w.set_turn(115);
            apply_declare_war(&mut w, norway, france);
        }
    }
    for p in [mali, babylon, france] {
        w.set_met(maya, p);
    }
    w.set_turn(182);
    apply_declare_war(&mut w, maya, babylon);
    assert_eq!(
        w.state()
            .diplomacy()
            .grievance_history()
            .iter()
            .skip(1)
            .map(|e| (e.turn, e.initiator, e.target, e.amount, e.reason.clone()))
            .collect::<Vec<_>>(),
        [
            (115, norway, mali, 37, WarOnFriend(france)),
            (115, norway, france, 150, WarDeclared),
            (182, maya, mali, 9, WarOnFriend(babylon)),
            (182, maya, babylon, 150, WarDeclared),
            (182, maya, france, 9, WarOnFriend(babylon)),
        ]
    );

    // Supply detections directly. The last-answer map only preserves T209.
    // Do not place the earlier promise that generated the first two charges.
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut w = state.world_mut(&mut context);
    w.set_met(mali, norway);
    let mut events = Vec::new();
    let kind = PromiseKind::Espionage;
    for turn in 153..=243 {
        w.set_turn(turn);
        statements::settle(&mut w, mali);
        events.extend(w.runtime_mut().take_notices());
        if turn == 209 {
            w.player_mut(mali).unwrap().change_diplomatic_favor(30);
            assert!(statements::can_request_kind(w.state(), mali, norway, kind));
            statements::request(kind, &mut w, mali, norway);
            events.extend(w.runtime_mut().take_notices());
            statements::answer(kind, &mut w, norway, mali, true);
            events.extend(w.runtime_mut().take_notices());
        }
        if matches!(turn, 153 | 182 | 194 | 221) {
            statements::detected(&mut w, mali, norway);
        }
    }
    let d = w.state().diplomacy();
    let score = d.opinion(mali, norway, Opinion::Espionage);
    assert_eq!((score.value, score.recovery_turns), (-17, 7));
    assert_eq!(
        d.incursion_turns(mali, norway, kind).collect::<Vec<_>>(),
        [194, 221]
    );
    assert_eq!(d.get(mali, norway).history.broken_promise_on, Some(222));
    assert_eq!(
        d.grievance_log(mali, norway)
            .map(|e| (e.turn, e.amount, e.reason.clone()))
            .collect::<Vec<_>>(),
        [(221, 100, PromiseBroken)]
    );
}
