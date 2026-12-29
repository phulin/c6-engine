//! Dated queues, ballots and final modifiers checked against 785829 by mali_226.py.
use super::*;
use crate::{
    diplomacy::congress,
    espionage::{self as spies, Order},
};
use c6_state::{
    congress::{Issue, Resolution, Target, Vote},
    espionage::{Mission::*, Spy, Station},
};

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_pact_and_niani_operation_clocks() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let mali = PlayerId::new(0);
    let babylon = PlayerId::new(1);
    let other = PlayerId::new(4);
    let city = shows::found(&mut w, mali, 3059);
    for (n, kind, name) in [
        (2974, republic::hub(), "DISTRICT_SUGUBA"),
        (3056, i.industrial_zone, "DISTRICT_INDUSTRIAL_ZONE"),
    ] {
        w.transfer_territory(city, PlotId::new(n as u32));
        republic::district(&pair, &mut w, city, n, kind, name);
    }
    w.add_city_building(city, i.workshop);
    w.edit_city(city, |c| {
        c.building_plots.push((i.workshop, PlotId::new(3056)))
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
            w.edit_congress(|c| c.agenda = vec![Issue::EspionagePact]);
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
            congress::resolve(r, &mut w, &mut events);
            assert_eq!(
                w.state()
                    .congress()
                    .outcome(Target::Operation(FabricateScandal)),
                Some(true)
            );
        }
        let order = Order::Operate { spy, mission };
        spies::validate(r, w.state(), actor, order).unwrap();
        spies::apply(r, i, &mut w, actor, order, &mut events);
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
    spies::settle(r, i, &mut w, babylon, &mut events);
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
        spies::apply(r, i, &mut w, actor, Order::Recall { spy }, &mut events);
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
