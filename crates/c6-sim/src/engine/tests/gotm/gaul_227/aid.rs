use super::*;
use crate::diplomacy::{self, congress};
use crate::state::congress::{Competition, Emergency, EmergencyKey, EmergencyKind, Entrant, Stage};

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py JSON"]
fn gotm_227_simultaneous_aid_awards() {
    let pair = pair();
    let (r, i) = stock_rules();
    assert_eq!(
        pair["aid"],
        serde_json::json!([[7, 186, [6], []], [0, 186, [6], [7]]])
    );
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let canada = PlayerId::new(6);
    let other = PlayerId::new(7);
    w.player_mut(canada)
        .unwrap()
        .set_leader(Some(Leader::Laurier));
    w.set_turn(216);
    let accounts = &pair["favor_accounts"];
    for (j, row) in pair["aid"].as_array().unwrap().iter().enumerate() {
        // Restore the signed losses. Reproduce positive scores using the
        // completed project counts, without inferring the completion dates.
        let entrants = pair["aid_scores"][j]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                let seat = num(&entry[0]);
                assert!(signed(&pair["discussions"][j][seat as usize]) > 0);
                Entrant {
                    player: PlayerId::new(seat),
                    score: signed(&entry[1]).min(0),
                }
            })
            .collect();
        let start = num(&row[1]);
        let kind = EmergencyKind::DisasterAid;
        w.edit_congress(|c| {
            c.emergencies.push(Emergency {
                key: EmergencyKey {
                    kind,
                    target: PlayerId::new(num(&row[0])),
                },
                stage: Stage::Active,
                objective: None,
                victim: None,
                progress: 0,
                forced_failure: false,
                success: false,
                start,
                end: start + 1 + kind.duration(),
                entrants,
            })
        });
    }
    for (seat, id) in [(6, canada), (7, other)] {
        for _ in 0..num(&accounts[seat]["aid_projects"]) {
            congress::emergency::project(&mut w, id, 200);
        }
        let mut p = w.player_mut(id).unwrap();
        p.set_diplomatic_favor(num(&accounts[seat]["balances"][216]) as i32);
        p.record_favor_at_activation();
    }
    for (j, event) in w.state().congress().emergencies.iter().enumerate() {
        for entry in pair["aid_scores"][j].as_array().unwrap() {
            assert_eq!(
                event.score(PlayerId::new(num(&entry[0]))),
                Some(signed(&entry[1]))
            );
        }
    }
    w.set_turn(217);
    congress::emergency::settle(r, i, &mut w, &mut vec![]);
    for (seat, id, award) in [(6, canada, 400), (7, other, 50)] {
        let balances = &accounts[seat]["balances"];
        let mut p = w.player_mut(id).unwrap();
        assert_eq!(p.lifetime_favor_received, award);
        // Supply the previous interval's other income.
        let income = signed(&balances[216]) - signed(&balances[215]);
        p.change_diplomatic_favor(income);
        p.record_favor_at_activation();
        assert_eq!(p.new_favor, award + income);
        assert_eq!(p.diplomatic_favor, signed(&balances[217]));
    }
}

fn signed(v: &Value) -> i32 {
    v.as_i64().unwrap().try_into().unwrap()
}

#[test]
fn faces_of_peace_uses_emergency_owner_and_live_tourism() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(9, 9, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let id = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        81,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    w.player_mut(id).unwrap().set_leader(Some(Leader::Laurier));
    let city = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        id,
        UnitId::NONE,
        PlotId::new(40),
        String::new(),
    );
    economy::complete_item(
        r,
        &mut w,
        city,
        ProductionItem::District {
            kind: i.campus,
            plot: PlotId::new(41),
        },
    );
    w.set_turn(60);
    w.edit_congress(|c| {
        c.competitions.push(Competition {
            kind: c6_rules::CompetitionKind::WorldGames,
            stage: Stage::Active,
            start: 30,
            end: 60,
            entrants: vec![Entrant {
                player: id,
                score: 1,
            }],
        })
    });
    let balance = |s: &GameState| s.players().get(id).unwrap().diplomatic_favor;
    let initial = balance(w.state());
    congress::competitions::settle(r, &mut w, &mut vec![]);
    assert_eq!(balance(w.state()) - initial, 100);
    // Vary the live Campus output around the conversion boundary.
    for (amount, delta) in [(99, 0), (100, 1), (201, 2)] {
        w.player_mut(id)
            .unwrap()
            .competition_rewards_mut()
            .campus_tourism = amount;
        assert_eq!(
            culture::player_tourism_per_turn(r, w.state(), id),
            i32::from(amount)
        );
        let before = balance(w.state());
        diplomacy::award_favor(r, &mut w);
        assert_eq!(balance(w.state()) - before, delta);
    }
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py JSON"]
fn gotm_227_congress_receipts_and_activation_totals() {
    use c6_rules::{CompetitionKind::WorldsFair, UnitClass::*};
    use crate::state::congress::{Issue, Resolution, Target, Vote};
    let pair = pair();
    let accounts = pair["favor_accounts"].as_array().unwrap();
    let (r, _) = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(210);
    w.edit_congress(|c| {
        c.agenda = vec![
            Issue::MilitaryAdvisory,
            Issue::TradeTreaty,
            Issue::DiplomaticVictory,
            Issue::Competition(WorldsFair),
        ];
        c.competitions.push(Competition {
            kind: WorldsFair,
            stage: Stage::Proposed,
            start: 210,
            end: 0,
            entrants: (0..8)
                .map(|i| Entrant {
                    player: PlayerId::new(i),
                    score: 0,
                })
                .collect(),
        });
    });
    let target = |i: usize, k: u32| match i {
        0 => Target::Units(
            [
                Recon,
                Melee,
                Ranged,
                Siege,
                AntiCavalry,
                LightCavalry,
                HeavyCavalry,
            ][k as usize],
        ),
        1 => Target::Trade(PlayerId::new(k)),
        _ => Target::Player(PlayerId::new(k)),
    };
    let resolutions = pair["resolutions"].as_array().unwrap();
    for (j, account) in accounts.iter().enumerate() {
        let id = PlayerId::new(j as u32);
        let mut p = w.player_mut(id).unwrap();
        // Only activation samples are known before the session.
        for turn in 1..=210 {
            p.set_diplomatic_favor(signed(&account["balances"][turn]));
            p.record_favor_at_activation();
        }
        assert_eq!(p.diplomatic_favor, signed(&account["entering"]));
        for (i, row) in resolutions.iter().enumerate() {
            let b = &row["ballots"][j];
            let choice = Resolution {
                target: target(i, num(&b[0])),
                support: b[1] == 1,
            };
            if let Target::Trade(other) = choice.target
                && other != id
            {
                w.set_met(id, other);
            }
            let vote = Vote {
                choice,
                votes: num(&b[2]) as u16,
            };
            congress::validate_with_rules(r, w.state(), id, vote).unwrap();
            congress::cast(&mut w, id, vote);
        }
        let vote = Vote {
            choice: Resolution {
                target: Target::Competition(WorldsFair),
                support: true,
            },
            votes: num(&pair["discussions"][2][j]) as u16,
        };
        congress::validate_with_rules(r, w.state(), id, vote).unwrap();
        congress::cast(&mut w, id, vote);
    }
    congress::resolve(r, &mut w, &mut vec![]);
    for (i, row) in resolutions.iter().enumerate() {
        assert_eq!(
            w.state().congress().outcome(target(i, num(&row["target"]))),
            Some(row["option"] == 1)
        );
    }
    for (j, account) in accounts.iter().enumerate() {
        let mut p = w.player_mut(PlayerId::new(j as u32)).unwrap();
        assert_eq!(
            p.lifetime_favor_received,
            [0, 50, 15, 30, 0, 155, 180, 5][j]
        );
        assert_eq!(p.diplomatic_favor, [56, 89, 43, 35, 1, 227, 263, 19][j]);
        // The remaining change before the next report is unitemized.
        assert_eq!(
            signed(&account["balances"][211]) - p.diplomatic_favor,
            [22, 2, 3, 4, 4, 7, 5, 2][j]
        );
        for turn in 211..=num(&account["turn"]) as usize {
            p.set_diplomatic_favor(signed(&account["balances"][turn]));
            p.record_favor_at_activation();
        }
        assert_eq!(p.lifetime_favor_gained, signed(&account["gains"]));
    }
    let saved = serde_json::to_vec(w.state()).unwrap();
    let restored: GameState = serde_json::from_slice(&saved).unwrap();
    let canada = restored.players().get(PlayerId::new(6)).unwrap();
    assert_eq!(
        (canada.lifetime_favor_received, canada.lifetime_favor_gained),
        (180, 1765)
    );
}
