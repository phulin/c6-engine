use super::*;
use crate::diplomacy::{self, congress};
use c6_state::congress::{Competition, Emergency, EmergencyKey, EmergencyKind, Entrant, Stage};

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py JSON"]
fn gotm_227_simultaneous_aid_awards() {
    let pair = pair();
    let (r, i) = stock_rules();
    assert_eq!(
        pair["aid"],
        serde_json::json!([[7, 186, [6], []], [0, 186, [6], [7]]])
    );
    assert_eq!(
        pair["aid_favor"],
        serde_json::json!([[296, 303, 710], [21, 22, 73]])
    );
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let canada = PlayerId::new(6);
    let other = PlayerId::new(7);
    w.player_mut(canada)
        .unwrap()
        .set_leader(Some(Leader::Laurier));
    w.set_turn(217);
    // Repeat each prior interval's net income. The reports do not
    // separate income, refunds and trades within a turn.
    for (j, id) in [canada, other].into_iter().enumerate() {
        let samples = &pair["aid_favor"][j];
        w.player_mut(id)
            .unwrap()
            .set_diplomatic_favor((2 * num(&samples[1]) - num(&samples[0])) as i32);
    }
    for row in pair["aid"].as_array().unwrap() {
        // Supply the minimum positive scores consistent with the award tiers.
        let entrants = [2, 3]
            .into_iter()
            .flat_map(|tier| {
                row[tier]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(move |seat| Entrant {
                        player: PlayerId::new(num(seat)),
                        score: 4 - tier as i32,
                    })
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
    congress::emergency::settle(r, i, &mut w, &mut vec![]);
    for (j, id) in [canada, other].into_iter().enumerate() {
        assert_eq!(
            w.state().players().get(id).unwrap().diplomatic_favor,
            num(&pair["aid_favor"][j][2]) as i32
        );
    }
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
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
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
