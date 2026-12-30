//! Private signals are distinct from delivered reports and the complete deck.
use super::*;
use crate::state::{
    PolicyPlacement, PolicyPosition,
    intelligence::{Contact, Gossip, Occurrence},
};
use crate::{Command, ProgressionOrder, Simulator, diplomacy::intelligence, progression};
use c6_core::{BeliefId, CivicKind, GovernmentKind, TechKind, UnitKind};

const B: PlayerId = PlayerId::new(1);

pub(super) fn contact(w: &mut WorldMut<'_>, level: u8) {
    w.set_met(A, B);
    let since = w.state().turn();
    w.edit_intelligence(|i| {
        i.record(
            B,
            A,
            Contact {
                since,
                level,
                source: None,
                citizen: None,
            },
        )
    });
}

#[test]
fn private_occurrences_outlive_delivery_and_include_unreported_era_changes() {
    let r = stock_rules();
    let mut state = GameState::new(
        1,
        1,
        500,
        Board::new(8, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for _ in 0..2 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            64,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ));
    }
    progression::grant_technology(&mut w, A, TechKind::Mining);
    assert!(w.state().intelligence().occurrences().is_empty());
    contact(&mut w, 3);
    progression::grant_civic(&mut w, A, CivicKind::PoliticalPhilosophy);
    progression::activate_era(&mut w, A);
    progression::activate_era(&mut w, A);
    progression::grant_technology(&mut w, A, TechKind::Writing);
    let intel = w.state().intelligence();
    assert!(matches!(
        intel.occurrences(),
        [
            Occurrence::Incident(_),
            Occurrence::EraChanged {
                subject: A,
                old: Some(Era::Ancient),
                new: Era::Classical,
                ..
            },
            Occurrence::Incident(_)
        ]
    ));
    assert_eq!(intel.pending.len(), 2);
    let saved = serde_json::to_vec(intel).unwrap();
    w.edit_intelligence(|i| *i = serde_json::from_slice(&saved).unwrap());
    intelligence::gossip::flush(&mut w);
    let intel = w.state().intelligence();
    assert_eq!(intel.occurrences().len(), 3);
    assert!(intel.pending.is_empty());
    assert!(intel.reports(A).is_empty());
    assert_eq!(intel.reports(B).len(), 1);
    assert_eq!(
        intel.reports(B)[0].kind,
        Gossip::Civic(CivicKind::PoliticalPhilosophy)
    );
}

#[test]
#[ignore = "requires volcanoes_227.py"]
fn gotm_227_private_occurrences() {
    let pair = pair();
    let rows = pair["actions"].as_array().unwrap();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let found = |w: &mut WorldMut<'_>, n: usize| {
        let row = &pair["cities"][n];
        let site = num(&row["plot"]);
        w.set_turn(num(&row["founded"]));
        let continent = &pair["growth"][site.to_string()]["continent"];
        let foreign = continent != &pair["growth"]["3427"]["continent"];
        assert_eq!(foreign, n == 4);
        w.set_continent(PlotId::new(site), 1 + u8::from(foreign));
        crate::lifecycle::apply_found_city(w, A, UnitId::NONE, PlotId::new(site), String::new())
    };
    found(&mut w, 0);
    // A supplied contact starts recording without granting secret access.
    w.set_turn(6);
    contact(&mut w, 0);
    let mut trial = s.clone();
    let mut w = trial.world_mut(&mut context);
    for _ in 8..=17 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::CityState,
            w.state().board().plot_count(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ));
    }
    w.set_met(A, PlayerId::new(17));
    w.set_turn(9);
    crate::diplomacy::give_free_envoy(&mut w, A, PlayerId::new(17));
    w.set_turn(13);
    progression::grant_technology(&mut w, A, TechKind::Mining);
    w.set_turn(27);
    progression::religion::apply_found_pantheon(&mut w, A, BeliefId::ReligiousSettlements);
    let got: Vec<_> = w
        .state()
        .intelligence()
        .occurrences()
        .iter()
        .filter_map(|o| match o {
            Occurrence::Incident(item) => Some((item.turn, item.kind, item.other)),
            _ => None,
        })
        .collect();
    assert_eq!(
        got,
        [
            (9, Gossip::Influence, Some(PlayerId::new(num(&rows[0][2])))),
            (13, Gossip::Technology(TechKind::Mining), None),
            (27, Gossip::Settler(UnitKind::Settler), None),
            (27, Gossip::Pantheon(BeliefId::ReligiousSettlements), None)
        ]
    );
    assert_eq!(rows[1][2], "TECH_MINING");
    assert_eq!(rows[11][2], "UNIT_SETTLER");
    assert_eq!(rows[12][2], "BELIEF_RELIGIOUS_SETTLEMENTS");
    assert!(w.state().intelligence().pending.is_empty());
    assert_eq!(w.state().intelligence().reports(B).len(), 1);

    let mut prior = GovernmentKind::Chiefdom;
    let mut era = Era::Ancient;
    let mut totals = [0; 3];
    let mut colonial = vec![];
    for turn in 9..=221 {
        if !rows.iter().any(|row| {
            row[0] == turn
                && matches!(
                    row[1].as_str(),
                    Some("ERA_CHANGED" | "CHANGE_GOVERNMENT" | "POLICY_ENACTED")
                )
        }) {
            continue;
        }
        let mut trial = s.clone();
        let mut w = trial.world_mut(&mut context);
        w.set_turn(turn);
        let mut p = w.player_mut(A).unwrap();
        p.set_government(prior);
        p.set_policy_unlocked_this_turn(true);
        p.set_era(era);
        let mut cards = vec![];
        let mut government = None;
        for row in rows.iter().filter(|row| row[0] == turn) {
            match row[1].as_str().unwrap() {
                "ERA_CHANGED" => {
                    let ix = totals[0];
                    let next = [
                        Era::Classical,
                        Era::Medieval,
                        Era::Renaissance,
                        Era::Industrial,
                        Era::Modern,
                        Era::Atomic,
                        Era::Information,
                        Era::Future,
                    ][ix];
                    assert_eq!(row[2][0], format!("ERA_{era:?}").to_uppercase());
                    assert_eq!(row[2][1], format!("ERA_{next:?}").to_uppercase());
                    if ix == 0 {
                        p.insert_civic(CivicKind::PoliticalPhilosophy);
                    } else {
                        let key = [
                            "",
                            "apprenticeship",
                            "astronomy",
                            "industrialization",
                            "replaceable_parts",
                            "rocketry",
                            "satellites",
                            "smart_materials",
                        ][ix];
                        assert!(rows.iter().any(|v| num(&v[0]) == turn - u32::from(ix == 4)
                            && v[2] == format!("TECH_{}", key.to_uppercase())));
                        p.insert_tech(r.techs.iter().find(|t| t.key == key).unwrap().kind);
                    }
                    era = next;
                    totals[0] += 1;
                }
                "CHANGE_GOVERNMENT" => {
                    let key = row[2]
                        .as_str()
                        .unwrap()
                        .strip_prefix("GOVERNMENT_")
                        .unwrap()
                        .to_lowercase();
                    let def = r.governments.iter().find(|d| d.key == key).unwrap();
                    p.insert_civic(def.prereq_civic.unwrap());
                    government = Some(def.kind);
                }
                "POLICY_ENACTED" => {
                    let key = row[2]
                        .as_str()
                        .unwrap()
                        .strip_prefix("POLICY_")
                        .unwrap()
                        .to_lowercase();
                    let def = r.policies.iter().find(|d| d.key == key).unwrap();
                    p.insert_civic(def.prereq_civic.unwrap());
                    cards.push(def.kind);
                    if key == "colonial_offices" {
                        colonial.push(turn);
                    }
                }
                _ => {}
            }
        }
        if p.era != era {
            let old = p.era;
            progression::activate_era(&mut w, A);
            assert_eq!(
                w.state().intelligence().occurrences(),
                [Occurrence::EraChanged {
                    turn,
                    subject: A,
                    old: Some(old),
                    new: era
                }]
            );
        }
        if cards.is_empty() && government.is_none() {
            continue;
        }
        let mut sim = Simulator::from_snapshot(trial).with_runtime_verification(true);
        if let Some(government) = government {
            sim.execute(
                A,
                Command::Progression(ProgressionOrder::SetGovernment { government }),
            )
            .unwrap();
            prior = government;
            totals[1] += 1;
        }
        sim.execute(
            A,
            Command::Progression(ProgressionOrder::SetPolicies {
                policies: cards.clone(),
            }),
        )
        .unwrap();
        let intel = sim.state().intelligence();
        let signals: Vec<_> = intel
            .occurrences()
            .iter()
            .filter_map(|row| match row {
                // Synthetic Technocracy also powers the supplied city.
                Occurrence::Incident(item)
                    if matches!(item.kind, Gossip::Government(_) | Gossip::Policy(_)) =>
                {
                    Some(item.kind)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            signals,
            government
                .map(Gossip::Government)
                .into_iter()
                .chain(cards.iter().copied().map(Gossip::Policy))
                .collect::<Vec<_>>(),
            "T{turn}"
        );
        assert!(intel.pending.is_empty() && intel.reports(B).is_empty());
        totals[2] += cards.len();
    }
    assert_eq!(totals, [8, 4, 33]);
    assert_eq!(colonial, [112, 114, 120]);
    // Supply continued use and same-slot clears on this branch only.
    let overseas = found(&mut s.world_mut(&mut context), 4);
    let def = r
        .policies
        .iter()
        .find(|d| d.key == "colonial_offices")
        .unwrap();
    let position = PolicyPosition {
        slot: def.slot,
        index: 0,
    };
    for (n, turn) in colonial.into_iter().enumerate() {
        let mut w = s.world_mut(&mut context);
        w.set_turn(turn);
        let mut p = w.player_mut(A).unwrap();
        if n == 0 {
            p.set_government(GovernmentKind::MerchantRepublic);
        }
        p.set_era(Era::Renaissance);
        p.insert_civic(def.prereq_civic.unwrap());
        p.set_policy_unlocked_this_turn(true);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        sim.execute(
            A,
            Command::Progression(ProgressionOrder::EditPolicySlots {
                clear: if n == 0 { vec![] } else { vec![position] },
                add: vec![PolicyPlacement {
                    position,
                    policy: def.kind,
                }],
            }),
        )
        .unwrap();
        s = sim.snapshot();
        assert_eq!(
            economy::other_growth_q8(r, &s, s.cities().get(overseas).unwrap()),
            38 - n as i32
        );
    }
}

#[test]
#[ignore = "requires volcanoes_227.py"]
fn gotm_227_camp_and_resort_same_site() {
    let pair = pair();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let moments = pair["gaul_moments"].as_array().unwrap();
    let at = |kind: &str| moments.iter().find(|m| m["kind"] == kind).unwrap();
    let camp = at("MOMENT_BARBARIAN_CAMP_DESTROYED_NEAR_YOUR_CITY");
    let resort = at("MOMENT_IMPROVEMENT_CONSTRUCTED_SEASIDE_RESORT_FIRST_IN_WORLD");
    assert_eq!(
        pair["camp_clears"],
        serde_json::json!([
            [34, "UNIT_SLINGER"],
            [142, "UNIT_KNIGHT"],
            [216, "UNIT_TANK"]
        ])
    );
    assert_eq!(pair["resort_start"], serde_json::json!([207, 63, 33]));
    for m in [camp, resort] {
        assert_eq!(
            (&m["x"], &m["y"]),
            (&pair["resort_start"][1], &pair["resort_start"][2])
        );
    }
    let plot = PlotId::new(num(&camp["x"]) + 84 * num(&camp["y"]));
    let found = |w: &mut WorldMut<'_>, index: usize| {
        let city = &pair["cities"][index];
        w.set_turn(num(&city["founded"]));
        crate::lifecycle::apply_found_city(
            w,
            A,
            UnitId::NONE,
            PlotId::new(num(&city["plot"])),
            String::new(),
        )
    };
    found(&mut w, 0);
    found(&mut w, 1);
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    w.player_mut(A)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    contact(&mut w, 1);
    let player = |s: &GameState| {
        let p = s.players().get(A).unwrap();
        (p.gold, p.ages.era_score)
    };
    w.set_turn(num(&camp["turn"]));
    assert_eq!(camp["turn"], pair["camp_clears"][0][0]);
    w.place_camp(plot, 34);
    let unit = crate::world::spawn_unit(&mut w, A, UnitKind::Slinger, plot, None);
    let (gold, score) = player(w.state());
    assert!(crate::world::barbarians::enter_camp(&mut w, plot, unit));
    assert_eq!(
        player(w.state()),
        (gold + 3000, score + num(&camp["score"]))
    );
    intelligence::gossip::flush(&mut w);
    assert_eq!(
        w.state().intelligence().reports(B)[0].kind,
        Gossip::CampCleared(UnitKind::Slinger)
    );
    w.remove_unit(unit);
    let city = found(&mut w, 2);
    assert_eq!(
        pair["end"]["plots"][plot.index()]["oc"],
        pair["cities"][2]["id"]
    );
    assert_eq!(
        pair["end"]["plots"][plot.index()]["im"],
        "IMPROVEMENT_BEACH_RESORT"
    );
    w.set_turn(num(&resort["turn"]));
    assert_eq!(resort["turn"], pair["resort_start"][0]);
    w.transfer_territory(city, plot);
    w.set_feature(plot, Feature::None);
    // Replay the construction signal only. Earlier appeal and neighboring sites are unknown.
    w.set_improvement(
        plot,
        r.improvements
            .iter()
            .find(|d| d.seaside_resort)
            .unwrap()
            .kind,
    );
    let (_, score) = player(w.state());
    progression::constructed_improvement(&mut w, plot);
    assert_eq!(player(w.state()).1 - score, num(&resort["score"]));
    let intel = w.state().intelligence();
    let site = intel
        .occurrences()
        .iter()
        .find_map(|o| match o {
            Occurrence::Incident(item) if item.kind == Gossip::Resort => Some(item),
            _ => None,
        })
        .unwrap();
    assert_eq!((site.turn, site.subject, site.plot), (207, A, Some(plot)));
    assert!(!intel.pending.iter().any(|i| i.kind == Gossip::Resort));
}
