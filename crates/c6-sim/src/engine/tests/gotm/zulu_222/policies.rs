use super::*;
use crate::{lifecycle, progression::government};
use c6_rules::PolicySlotKind::{Diplomatic, Economic, Military, Wildcard};
use c6_state::{PolicyPlacement, PolicyPosition};

#[test]
fn enacted_cards_survive_expiry_and_are_counted_once() {
    let (r, i) = stock_rules();
    assert!(r.policies.len() <= 192);
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
            i.chiefdom,
        ))
    });
    for (a, n) in [(actor, 14), (other, 65)] {
        lifecycle::apply_found_city(r, i, &mut w, a, UnitId::NONE, PlotId::new(n), String::new());
    }
    w.player_mut(actor).unwrap().insert_civic(i.c_code_of_laws);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let set =
        |cards: Vec<_>| Command::Progression(ProgressionOrder::SetPolicies { policies: cards });
    assert!(
        sim.execute(actor, set(vec![i.discipline, i.discipline]))
            .is_err()
    );
    assert_eq!(
        sim.state().players().get(actor).unwrap().policies_enacted(),
        0
    );
    for cards in [
        vec![i.god_king],
        vec![i.urban_planning],
        vec![i.god_king, i.discipline],
    ] {
        sim.execute(actor, set(cards)).unwrap();
    }
    let mut s: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut log);
    let mut p = w.player_mut(actor).unwrap();
    assert_eq!(p.policies_enacted(), 3);
    assert!(p.has_enacted_policy(i.urban_planning) && !p.has_policy(i.urban_planning));
    p.insert_civic(r.policy(i.discipline).obsolete_civic.unwrap());
    assert!(government::expire_policies(r, &mut w, actor));
    let mut p = w.player_mut(actor).unwrap();
    assert!(p.has_enacted_policy(i.discipline) && !p.has_policy(i.discipline));
    p.change_government(i.oligarchy, 2, None);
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
    assert!(government::validate_policies(r, w.state(), actor, &[i.discipline]).is_err());
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with policy vectors"]
fn gotm_222_potala_retains_eleven_cards_and_opens_a_diplomatic_slot() {
    let read = |k| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(k).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let data = read("C6_GOTM_222_RATINGS");
    let (r, i) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    w.set_turn(211);
    // Supply only the hosts and wonders that determine the four extra slots.
    let mut target = None;
    for (n, sites) in [(2180, &[2106][..]), (1346, &[1198, 1419]), (2602, &[2528])] {
        let owner = if n == 2602 { former } else { actor };
        let city = lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(n),
            String::new(),
        );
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
            w.complete_wonder(kind, city, PlotId::new(site));
        }
    }
    let saved = &data["policies"];
    let policy = |v: &Value| {
        let key = match v.as_str().unwrap() {
            "gov_classical_republic" => "republican_legacy",
            k => k,
        };
        r.policies.iter().find(|d| d.key == key).unwrap()
    };
    let mut p = w.player_mut(actor).unwrap();
    p.set_government(
        r.governments
            .iter()
            .find(|g| g.key == "fascism")
            .unwrap()
            .kind,
    );
    p.insert_government_legacy(i.classical_republic);
    p.insert_government_legacy(i.merchant_republic);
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
            p.insert_civic(k);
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
    let mut w = s.world_mut(&mut log);
    lifecycle::ownership::transfer(r, &mut w, target.unwrap(), actor, 50);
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
    let id = crate::world::spawn_unit(r, &mut w, actor, def.kind, at, None);
    w.edit_unit(id, |u| {
        u.hp -= 22;
        u.formation = c6_rules::MilitaryFormation::Army;
    });
    w.player_mut(actor).unwrap().set_highest_melee_strength(85);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let p = s.players().get(actor).unwrap();
    assert_eq!(p.policies_enacted(), 38);
    assert_eq!(government::policy_slots(r, &s, p), slots);
    assert_eq!(slots, [5, 2, 2, 3]);
    assert_eq!(p.active_policies.len(), 11);
    assert!(government::needs_cards(r, &s, p));
    assert_eq!(government::policy_unlock_cost(r, &s, actor), 0);
    assert!(p.policy_unlocked_this_turn && p.last_policy_change.is_none());
    // Compare classes only. The pre-transfer order is unknown.
    for entry in government::placements(r, &s, p) {
        assert!(
            cards
                .iter()
                .any(|a| a.policy == entry.policy && a.position.slot == entry.position.slot)
        );
        assert!(p.has_enacted_policy(entry.policy));
    }
    let center = s.board().district(at).unwrap();
    let rating = |s: &GameState| {
        combat::district_ratings(r, s, &SimRuntime::rebuild(s), center)
            .unwrap()
            .0
    };
    let defense = rating(&s);
    // Tank also has the Heavy Chariot clear-terrain start ability.
    let clear = u32::from(def.base_movement) + 1;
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
        s.world_mut(&mut log)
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
