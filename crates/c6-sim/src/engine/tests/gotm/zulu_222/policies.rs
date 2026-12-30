use super::*;
use crate::state::{PolicyPlacement, PolicyPosition};
use crate::{lifecycle, progression::government};
use c6_core::{CivicKind, GovernmentKind, PolicyKind};
use c6_rules::PolicySlotKind::{Diplomatic, Economic, Military, Wildcard};

#[test]
fn enacted_cards_survive_expiry_and_are_counted_once() {
    let r = stock_rules();
    assert!(r.policies.len() <= 192);
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [actor, other] = [0, 1].map(|_| {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            80,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ))
    });
    for (a, n) in [(actor, 14), (other, 65)] {
        lifecycle::apply_found_city(&mut w, a, UnitId::NONE, PlotId::new(n), String::new());
    }
    w.player_mut(actor)
        .unwrap()
        .civics
        .insert(CivicKind::CodeOfLaws.index());
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let set =
        |cards: Vec<_>| Command::Progression(ProgressionOrder::SetPolicies { policies: cards });
    assert!(
        sim.execute(
            actor,
            set(vec![PolicyKind::Discipline, PolicyKind::Discipline])
        )
        .is_err()
    );
    assert_eq!(
        sim.state().players().get(actor).unwrap().policies_enacted(),
        0
    );
    for cards in [
        vec![PolicyKind::GodKing],
        vec![PolicyKind::UrbanPlanning],
        vec![PolicyKind::GodKing, PolicyKind::Discipline],
    ] {
        sim.execute(actor, set(cards)).unwrap();
    }
    let mut s: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    let p = w.player_mut(actor).unwrap();
    assert_eq!(p.policies_enacted(), 3);
    assert!(
        p.has_enacted_policy(PolicyKind::UrbanPlanning) && !p.has_policy(PolicyKind::UrbanPlanning)
    );
    p.civics.insert(
        r.policy(PolicyKind::Discipline)
            .obsolete_civic
            .unwrap()
            .index(),
    );
    assert!(government::expire_policies(&mut w, actor));
    let p = w.player_mut(actor).unwrap();
    assert!(p.has_enacted_policy(PolicyKind::Discipline) && !p.has_policy(PolicyKind::Discipline));
    p.change_government(GovernmentKind::Oligarchy, 2, None);
    // With only Code of Laws and Colonialism supplied, Native Conquest
    // is the sole selectable military card. The fill notification counts
    // both expired military cards too, unlike the selection validator.
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(p.policies_enacted(), 3);
    assert!(p.active_policies.is_empty());
    assert_eq!(
        r.policies
            .iter()
            .filter(|d| d.slot == Military && government::eligible(r, w.state(), p, d))
            .count(),
        1
    );
    assert!(government::needs_cards(r, w.state(), p));
    assert!(government::validate_policies(r, w.state(), actor, &[PolicyKind::Discipline]).is_err());
}

#[test]
#[ignore = "requires GOTM 222 pair, ratings and moments"]
fn gotm_222_potala_retains_eleven_cards_and_opens_a_diplomatic_slot() {
    let read = |k| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(k).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let data = read("C6_GOTM_222_RATINGS");
    let r = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let former = PlayerId::new(4);
    let p = w.state().players().get(actor).unwrap();
    let start = &data["opening"]["policies"];
    assert_eq!(
        start["enacted"].as_array().unwrap().len(),
        p.policies_enacted() as usize
    );
    assert_eq!(government::policy_slots(r, w.state(), p), [1, 1, 0, 0]);
    assert!(
        start["slots"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["key"].is_null())
    );
    assert_eq!(start["adopted"], 1);
    assert_eq!(start["used"], serde_json::json!({"chiefdom":0}));
    let saved = &data["policies"];
    let moments = read("C6_GOTM_222_MOMENTS");
    let adopt = |w: &mut crate::WorldMut<'_>, tier: u8, turn: u32| {
        let key = saved["last"][usize::from(tier - 1)].as_str().unwrap();
        let gov = r.governments.iter().find(|g| g.key == key).unwrap();
        let prefix = format!("MOMENT_GOVERNMENT_ENACTED_TIER_{tier}_FIRST");
        let mut records = moments
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["kind"].as_str().unwrap().starts_with(&prefix));
        let first = records.next().unwrap();
        if first["seat"] != 0 {
            w.remember_moment(
                PlayerId::new(num(&first["seat"])),
                crate::state::MomentKey::GovernmentTier(tier),
            );
        }
        let row = std::iter::once(first)
            .chain(records)
            .find(|v| v["seat"] == 0)
            .unwrap();
        assert_eq!(row["turn"], turn);
        assert_eq!(row["extra"][0][1], saved["used"][key]);
        w.set_turn(turn);
        w.set_world_era(
            [
                c6_rules::Era::Classical,
                c6_rules::Era::Medieval,
                c6_rules::Era::Modern,
            ][usize::from(tier - 1)],
        );
        let p = w.player_mut(actor).unwrap();
        let score = p.ages.era_score;
        p.civics.insert(gov.prereq_civic.unwrap().index());
        p.policy_unlocked_this_turn = true;
        government::can_adopt_government(r, w.state(), actor, gov.kind).unwrap();
        government::adopt(w, actor, gov.kind);
        let p = w.state().players().get(actor).unwrap();
        assert_eq!(p.ages.era_score - score, num(&row["score"]));
        assert_eq!(p.last_governments[usize::from(tier - 1)], gov.kind);
        for (key, required) in [("castles", 2), ("computers", 3)] {
            let t = r.techs.iter().find(|t| t.key == key).unwrap().kind;
            assert_eq!(p.tech_boosts.contains(t.index()), tier >= required);
            assert_eq!(data["eurekas"][key]["boosted"], 1);
            if tier == required && data["eurekas"][key]["known"] == 0 {
                assert_eq!(
                    p.tech_progress_precise(t.index()),
                    i64::from(num(&data["eurekas"][key]["progress_q8"]))
                        * crate::state::income::TICK
                );
            }
        }
    };
    adopt(&mut w, 1, 50);
    adopt(&mut w, 2, 121);
    w.set_turn(189);
    // Supply only the hosts and wonders that determine the four extra slots.
    let mut target = None;
    for (n, sites) in [(2180, &[2106][..]), (1346, &[1198, 1419]), (2602, &[2528])] {
        if n == 1346 {
            adopt(&mut w, 3, 208);
            w.set_turn(209);
        }
        let owner = if n == 2602 { former } else { actor };
        let city =
            lifecycle::apply_found_city(&mut w, owner, UnitId::NONE, PlotId::new(n), String::new());
        if owner == former {
            target = Some(city);
        }
        for &site in sites {
            let plot = &pair["end"]["plots"][site as usize];
            assert_eq!(plot["oc"], pair["end"]["plots"][n as usize]["oc"]);
            let key = plot["wonder_type"]
                .as_str()
                .unwrap()
                .trim_start_matches("BUILDING_")
                .to_lowercase();
            let kind = r.wonders.iter().find(|d| d.key == key).unwrap().kind;
            let layout = government::Layout::before(r, w.state(), owner);
            w.complete_wonder(kind, city, PlotId::new(site));
            layout.rebuild(&mut w);
        }
    }
    w.set_turn(211);
    let policy = |v: &Value| {
        let key = match v.as_str().unwrap() {
            "gov_classical_republic" => "republican_legacy",
            k => k,
        };
        r.policies.iter().find(|d| d.key == key).unwrap()
    };
    let p = w.player_mut(actor).unwrap();
    assert_eq!(p.government_changed_on, Some(num(&saved["adopted"])));
    assert_eq!(p.governments_used.count(), 4);
    assert_eq!(p.last_governments[3], GovernmentKind::NONE);
    p.government_legacies
        .insert(GovernmentKind::ClassicalRepublic.index());
    p.government_legacies
        .insert(GovernmentKind::MerchantRepublic.index());
    assert_eq!(
        saved["unlocked"],
        serde_json::json!(["gov_classical_republic", "gov_merchant_republic"])
    );
    let mut slots = [0u8; 4];
    let mut cards = Vec::new();
    for row in saved["slots"].as_array().unwrap() {
        let slot = match num(&row["slot"]) {
            0 => Economic,
            1 => Military,
            2 => Diplomatic,
            4 => Wildcard,
            _ => unreachable!(),
        };
        let index = slots[slot as usize];
        slots[slot as usize] += 1;
        if row["key"].is_null() {
            assert_eq!((slot, index), (Diplomatic, 1));
            continue;
        }
        let def = policy(&row["key"]);
        if let Some(k) = def.prereq_civic {
            p.civics.insert(k.index());
        }
        cards.push(PolicyPlacement {
            policy: def.kind,
            position: PolicyPosition { slot, index },
        });
    }
    // Seed the other 27 distinct cards without inventing enactment dates.
    for key in saved["enacted"].as_array().unwrap() {
        let k = policy(key).kind;
        if !cards.iter().any(|a| a.policy == k) {
            p.enact_policy(k);
        }
    }
    assert_eq!(p.policies_enacted(), 27);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.execute(
        actor,
        Command::Progression(ProgressionOrder::SetPolicySlots {
            placements: cards.clone(),
        }),
    )
    .unwrap();
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.edit_age(actor, |age| {
        age.age = Age::Heroic;
        age.dedications.insert(Dedication::ToArms as usize);
    });
    lifecycle::ownership::transfer(&mut w, target.unwrap(), actor, 50);
    let tank = data["combat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["plot"] == 2602)
        .unwrap();
    assert_eq!((num(&tank["damage"]), num(&tank["rank"])), (22, 2));
    let def = r.units.iter().find(|v| v.key == "tank").unwrap();
    assert_eq!(tank["kind"], def.key);
    let at = PlotId::new(2602);
    let id = crate::world::spawn_unit(&mut w, actor, def.kind, at, None);
    w.edit_unit(id, |u| {
        u.hp -= 22;
        u.formation = c6_rules::MilitaryFormation::Army;
    });
    w.player_mut(actor).unwrap().highest_melee_strength = 85;
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let p = s.players().get(actor).unwrap();
    assert_eq!(p.policies_enacted(), 38);
    assert_eq!(government::policy_slots(r, &s, p), slots);
    assert_eq!(slots, [5, 2, 2, 3]);
    assert_eq!(p.active_policies.len(), 11);
    assert!(government::needs_cards(r, &s, p));
    assert_eq!(government::policy_unlock_cost(r, &s, actor), 0);
    assert!(p.policy_unlocked_this_turn && p.last_policy_change.is_none());
    assert_eq!(saved["grants"], serde_json::json!([4, 1, 0, 2]));
    assert_eq!(
        p.additional_policy_slots(),
        [Wildcard, Military, Economic, Diplomatic]
    );
    assert_eq!(government::placements(r, &s, p), cards);
    assert!(cards.iter().all(|entry| p.has_enacted_policy(entry.policy)));
    let center = s.board().district(at).unwrap();
    let rating = |s: &GameState| {
        combat::district_ratings(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            center,
        )
        .unwrap()
        .0
    };
    assert!(
        cards
            .iter()
            .all(|entry| !p.has_policy_effects(entry.policy))
    );
    let training = |s: &GameState| {
        let mut ctx = crate::modifiers::EvalContext::for_city(actor, target.unwrap());
        ctx.unit.target = Some(def.kind);
        ctx.city.production = Some(ProductionItem::Unit(def.kind));
        crate::modifiers::production_bonus_q8(r, s, c6_rules::Channel::UnitProductionPercent, &ctx)
    };
    let tank_index = usize::from(def.collection_index);
    let saved_bonus =
        num(&data["production"]["science"]["2602"]["queue"]["military_q8"][tank_index]) as i32;
    assert_eq!(training(&s), saved_bonus);
    assert_eq!(saved_bonus, 38);
    let detached = rating(&s);
    // Tank also has the Heavy Chariot clear-terrain start ability.
    let clear = u32::from(def.base_movement) + 1;
    assert_eq!(
        crate::movement::max_movement(r, &s, id),
        MovementPoints::from_whole(clear)
    );
    // Compare explicit re-enactment in a separate control. The policy
    // positions alone do not establish those effects after the transfer.
    let mut w = s.world_mut(&mut context);
    let p = w.player_mut(actor).unwrap();
    p.set_policy_slots(&[]);
    p.set_policy_slots(&cards);
    assert_eq!(training(&s), saved_bonus + 128);
    let defense = rating(&s);
    assert_eq!(defense - detached, 56 * 5);
    assert_eq!(
        crate::movement::max_movement(r, &s, id),
        MovementPoints::from_whole(clear + 1)
    );
    for key in ["national_identity", "logistics"] {
        let index = s
            .players()
            .get(actor)
            .unwrap()
            .active_policies
            .iter()
            .position(|&k| r.policy(k).key == key)
            .unwrap();
        s.world_mut(&mut context)
            .player_mut(actor)
            .unwrap()
            .remove_policy(index);
    }
    assert_eq!(defense - rating(&s), 56 * 5);
    assert_eq!(
        crate::movement::max_movement(r, &s, id),
        MovementPoints::from_whole(clear)
    );
    assert_eq!(s.players().get(actor).unwrap().policies_enacted(), 38);
}

#[test]
fn last_granted_military_slot_stays_open_on_a_full_rebuild() {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        80,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    let city =
        lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, PlotId::new(34), String::new());
    let wonder = r.wonders.iter().find(|d| d.key == "alhambra").unwrap().kind;
    w.complete_wonder(wonder, city, PlotId::new(35));
    let p = w.player_mut(actor).unwrap();
    p.civics.insert(CivicKind::CodeOfLaws.index());
    let survey = r.policies.iter().find(|d| d.key == "survey").unwrap().kind;
    *p.active_policies_mut() = vec![PolicyKind::Discipline, PolicyKind::GodKing, survey];
    let layout = government::Layout::before_resolution(r, w.state(), actor);
    layout.rebuild(&mut w);
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(p.additional_policy_slots(), [Military]);
    assert_eq!(
        p.active_policies,
        [PolicyKind::Discipline, PolicyKind::GodKing]
    );
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with enactments"]
fn gotm_222_recorded_chiefdom() {
    let ratings: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_222_RATINGS").unwrap()).unwrap(),
    )
    .unwrap();
    let records = &ratings["actions"];
    assert_eq!(records["hires"][0]["name"], "EDUCATOR");
    assert_eq!(records["hires"][0]["turn"], 37);
    assert_eq!(
        records["changes"][0],
        serde_json::json!([50, "classical_republic"])
    );
    for (name, expected) in [
        ("TechsAcquired", TECHS.as_slice()),
        ("CivicsAcquired", CIVICS.as_slice()),
    ] {
        let actual: Vec<(u32, u16)> =
            serde_json::from_value(records["discoveries"][name].clone()).unwrap();
        assert_eq!(
            actual
                .into_iter()
                .take_while(|&(t, _)| t <= 99)
                .collect::<Vec<_>>(),
            expected
        );
    }
    assert_eq!(
        records["settlers"],
        serde_json::json!([25, 52, 87, 91, 111, 196])
    );
    assert_eq!(
        records["wonder_starts"],
        serde_json::json!([
            [52, 1578, "etemenanki"],
            [65, 1578, "hanging_gardens"],
            [87, 1510, "temple_artemis"]
        ])
    );
    assert_eq!(records["influence"][0], serde_json::json!([51, 11]));
    assert_eq!(ratings["minor_slots"]["leaders"][5], "CAGUANA");
    assert_eq!(records["hires"][1]["name"], "BUILDER");
    assert_eq!(records["hires"][1]["turn"], 86);
    assert_eq!(records["cards"]["78"], serde_json::json!(["serfdom"]));
    check_opening(Some(&records["cards"]));
}

pub(super) fn apply_enactments(
    w: &mut crate::WorldMut<'_>,
    actor: PlayerId,
    turn: u32,
    cards: &Value,
) {
    let r = stock_rules();
    let policy = |name| r.policies.iter().find(|p| p.key == name).unwrap().kind;
    if let Some(rows) = cards[turn.to_string()].as_array() {
        if turn == 78 {
            // Supply replacement of Corvée. The ledger gives only the incoming card.
            let p = w.state().players().get(actor).unwrap();
            let position = government::placements(r, w.state(), p)
                .into_iter()
                .find(|a| a.policy == policy("corvee"))
                .unwrap()
                .position;
            let card = PolicyPlacement {
                position,
                policy: policy(rows[0].as_str().unwrap()),
            };
            let plan =
                government::prepare(r, w.state(), p, government::Loadout::Edit(&[], &[card]))
                    .unwrap()
                    .unwrap();
            let before = w.state().clone();
            plan.apply(w, actor);
            let p = w.state().players().get(actor).unwrap();
            assert!(p.has_policy_effects(card.policy));
            assert!(!p.has_policy(policy("corvee")));
            let city = p.cities[0];
            for (mut s, expected) in [(before, 3), (w.state().clone(), 5)] {
                let mut context = crate::SimRuntime::setup();
                let mut trial = s.world_mut(&mut context);
                let id = economy::construction::grant_formation(
                    &mut trial,
                    city,
                    c6_core::UnitKind::Builder,
                    c6_rules::MilitaryFormation::Single,
                )
                .unwrap();
                trial.player_mut(actor).unwrap().set_policy_slots(&[]);
                assert_eq!(
                    trial.state().units().get(id).unwrap().build_charges(r),
                    expected
                );
            }
            return;
        }
        let player = w.player_mut(actor).unwrap();
        let active = player.active_policies_mut();
        if turn < 50 {
            // Chiefdom has just two slots. Both enactments are present.
            assert_eq!(rows.len(), 2);
            active.clear();
        } else {
            // Only the diplomatic card is recorded. Keep the existing
            // economic and wildcard assumptions for the comparison.
            assert_eq!(rows.len(), 1);
            active.retain(|&k| r.policy(k).slot != c6_rules::PolicySlotKind::Diplomatic);
        }
        active.extend(rows.iter().map(|v| policy(v.as_str().unwrap())));
    }
}

// Collection indices from the two sets of research vectors. Keep the
// opening independently runnable with just the pair. The dated test
// below cross-checks every entry against the occurrence stream.
const TECHS: [(u32, u16); 17] = [
    (10, 2),
    (17, 0),
    (31, 1),
    (37, 5),
    (38, 7),
    (44, 4),
    (48, 6),
    (50, 8),
    (57, 13),
    (63, 12),
    (66, 9),
    (76, 10),
    (79, 20),
    (88, 17),
    (90, 16),
    (91, 23),
    (96, 22),
];
const CIVICS: [(u32, u16); 14] = [
    (13, 0),
    (19, 2),
    (37, 5),
    (38, 1),
    (46, 4),
    (50, 8),
    (51, 6),
    (52, 3),
    (57, 7),
    (65, 11),
    (78, 15),
    (83, 9),
    (86, 12),
    (97, 10),
];

pub(super) fn discoveries(w: &mut crate::WorldMut<'_>, actor: PlayerId, turn: u32) {
    let r = stock_rules();
    if let Some(&(_, n)) = TECHS.iter().find(|&&(t, _)| t == turn) {
        let k = r
            .techs
            .iter()
            .find(|d| d.collection_index == n)
            .unwrap()
            .kind;
        crate::progression::grant_technology(w, actor, k);
    }
    if let Some(&(_, n)) = CIVICS.iter().find(|&&(t, _)| t == turn) {
        let k = r
            .civics
            .iter()
            .find(|d| d.collection_index == n)
            .unwrap()
            .kind;
        crate::progression::grant_civic(w, actor, k);
    }
}

pub(super) fn caguana(w: &mut crate::WorldMut<'_>, actor: PlayerId, league: bool, opposition: u16) {
    let r = stock_rules();
    use c6_rules::CityState::*;
    let [_, _, _, _, _, minor] = [
        Samarkand,
        MohenjoDaro,
        Kabul,
        Jerusalem,
        Chinguetti,
        Caguana,
    ]
    .map(|key| {
        let id = w.add_player(Player::new(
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
        w.player_mut(id).unwrap().city_state = Some(key);
        id
    });
    assert_eq!(minor, PlayerId::new(11));
    w.set_met(actor, minor);
    if opposition > 0 {
        let rival = PlayerId::new(3);
        w.set_met(rival, minor);
        w.add_envoys(rival, minor, opposition);
    }
    assert_eq!(w.state().players().get(actor).unwrap().envoys_available, 1);
    crate::diplomacy::can_send_envoy(w.state(), actor, minor).unwrap();
    crate::diplomacy::apply_send_envoy(w, actor, minor);
    assert_eq!(w.state().players().get(actor).unwrap().envoys_available, 0);
    assert_eq!(
        w.state().effective_envoys(actor, minor),
        if league { 2 } else { 1 }
    );
}

#[test]
fn caguana_first_envoy_reports_only_the_two_token_tie() {
    use crate::state::intelligence::{Contact, Gossip, Occurrence};
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [actor, observer, ..] = [(); 6].map(|_| {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            80,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            GovernmentKind::Chiefdom,
        ))
    });
    w.set_turn(51);
    w.set_met(actor, observer);
    w.intelligence_mut().record(
        observer,
        actor,
        Contact {
            since: 1,
            level: 0,
            source: None,
            citizen: None,
        },
    );
    discoveries(&mut w, actor, 51);
    let league = r
        .policies
        .iter()
        .find(|p| p.key == "diplomatic_league")
        .unwrap()
        .kind;
    w.player_mut(actor)
        .unwrap()
        .active_policies_mut()
        .push(league);
    // XP2 records a change reaching the maximum, even without a suzerain.
    // The real maximum at T51 is unknown.
    for (rival, count) in [(0, 2), (1, 2), (2, 1), (3, 0)] {
        let mut case = s.clone();
        caguana(&mut case.world_mut(&mut context), actor, true, rival);
        let intel = case.intelligence();
        let reports = intel
            .occurrences()
            .iter()
            .filter(|item| {
                matches!(item, Occurrence::Incident(i)
                if i.turn == 51 && i.subject == actor
                    && i.other == Some(PlayerId::new(11))
                    && i.kind == Gossip::Influence)
            })
            .count();
        assert_eq!(reports, count);
        assert!(intel.pending.is_empty());
    }
}

#[test]
fn occupied_slots_replace_in_order_and_release_the_previous_card() {
    use crate::state::reports::GovernmentEvent::*;
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        80,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, PlotId::new(14), String::new());
    let p = w.player_mut(actor).unwrap();
    p.change_government(GovernmentKind::ClassicalRepublic, 1, None);
    let serfdom = r.policies.iter().find(|d| d.key == "serfdom").unwrap().kind;
    let card = |index, policy| PolicyPlacement {
        position: PolicyPosition {
            slot: Economic,
            index,
        },
        policy,
    };
    for k in [serfdom, PolicyKind::UrbanPlanning, PolicyKind::Colonization] {
        p.civics.insert(r.policy(k).prereq_civic.unwrap().index());
    }
    p.set_policy_slots(&[
        card(0, PolicyKind::UrbanPlanning),
        card(1, PolicyKind::Colonization),
    ]);
    let edit = |add| Command::Progression(ProgressionOrder::EditPolicySlots { clear: vec![], add });
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let mut add = vec![
        card(0, serfdom),
        card(1, PolicyKind::UrbanPlanning),
        card(0, PolicyKind::Colonization),
    ];
    let before = sim.snapshot();
    assert!(
        sim.execute(actor, edit(add.iter().rev().copied().collect()))
            .is_err()
    );
    assert_eq!(sim.state(), &before);
    add.push(card(1, serfdom));
    let report = sim.execute(actor, edit(add)).unwrap();
    let events: Vec<_> = report
        .events
        .into_iter()
        .filter_map(|e| match e {
            crate::GameEvent::Government { event, .. } => Some(event),
            _ => None,
        })
        .collect();
    assert_eq!(
        events,
        [
            PolicyCleared(PolicyKind::UrbanPlanning),
            PolicyEnacted(serfdom),
            PolicyCleared(PolicyKind::Colonization),
            PolicyEnacted(PolicyKind::UrbanPlanning),
            PolicyCleared(serfdom),
            PolicyEnacted(PolicyKind::Colonization),
            PolicyCleared(PolicyKind::UrbanPlanning),
            PolicyEnacted(serfdom),
            PoliciesChanged
        ]
    );
    let p = sim.state().players().get(actor).unwrap();
    assert_eq!(p.active_policies, [PolicyKind::Colonization, serfdom]);
    assert_eq!(p.policies_enacted(), 3);
    assert_eq!(
        economy::trained_builder_bonus(
            r,
            sim.state(),
            &crate::modifiers::EvalContext::for_city(actor, p.cities[0])
        ),
        2
    );
}
