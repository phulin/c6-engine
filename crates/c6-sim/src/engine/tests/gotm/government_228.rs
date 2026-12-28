use super::*;
use crate::{
    diplomacy, economy,
    modifiers::{self, EvalContext},
    progression::government,
};
use c6_rules::{Channel, PolicySlotKind, TargetKind};

#[test]
fn founding_fathers_counts_empty_slots_and_keeps_wildcards_on_potala_loss() {
    let (r, ids) = stock_rules();
    let (mut state, actor, city) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let plot = PlotId::new(41);
    let potala = r
        .wonders
        .iter()
        .find(|v| v.key == "potala_palace")
        .unwrap()
        .kind;
    let slots = |s: &GameState| government::policy_slots(r, s, s.players().get(actor).unwrap());
    let favor = |s: &GameState| s.players().get(actor).unwrap().diplomatic_favor;
    w.player_mut(actor)
        .unwrap()
        .set_government(ids.digital_democracy);
    assert_eq!(slots(w.state()), [1, 1, 0, 8]);
    let start = favor(w.state());
    diplomacy::award_favor(r, &mut w);
    assert_eq!(favor(w.state()) - start, 12);
    w.complete_wonder(potala, city, plot);
    assert_eq!(slots(w.state()), [1, 1, 0, 9]);
    diplomacy::award_favor(r, &mut w);
    assert_eq!(favor(w.state()) - start, 25);
    // The second military card is in a wildcard. Losing a diplomatic
    // slot should not clear the entire wildcard class.
    let mut p = w.player_mut(actor).unwrap();
    p.insert_civic(ids.c_craftsmanship);
    p.active_policies_mut().extend([ids.discipline, ids.agoge]);
    let layout = government::Layout::before(r, w.state(), actor);
    w.set_wonder_pillaged(plot, true);
    layout.rebuild(r, &mut w);
    assert_eq!(slots(w.state()), [1, 1, 0, 8]);
    assert!(
        w.state()
            .players()
            .get(actor)
            .unwrap()
            .active_policies
            .contains(&ids.agoge)
    );
    w.player_mut(actor)
        .unwrap()
        .set_leader(Some(Leader::Trajan));
    assert_eq!(slots(w.state()), [1, 1, 3, 5]);
    diplomacy::award_favor(r, &mut w);
    assert_eq!(favor(w.state()) - start, 29);
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_policy_positions_and_city_culture() {
    let (d, mut state) = restored();
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let cards = d["policies"].as_array().unwrap();
    let mut p = w.player_mut(actor).unwrap();
    p.set_government(ids.digital_democracy);
    p.active_policies_mut().clear();
    for card in cards {
        let key = match card["key"].as_str().unwrap() {
            "gov_democracy" => "democratic_legacy",
            key => key,
        };
        let def = r.policies.iter().find(|v| v.key == key).unwrap();
        p.active_policies_mut().push(def.kind);
    }
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    let placed = government::placements(r, s, p);
    assert_eq!(placed.len(), 11);
    for (row, card) in placed.iter().zip(cards) {
        assert_eq!(
            row.position.slot,
            match num(&card["slot"]) {
                0 => PolicySlotKind::Economic,
                1 => PolicySlotKind::Military,
                4 => PolicySlotKind::Wildcard,
                _ => unreachable!(),
            }
        );
    }
    let mut government_culture = 0;
    let mut observed = [0; 3];
    for (c, e) in d["cities"].as_array().unwrap().iter().zip(
        d["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["owner"] == 0),
    ) {
        assert_eq!(c["plot"], e["plot"]);
        for (total, t) in observed.iter_mut().zip(["201", "202", "203"]) {
            *total += num(&e["Culture"][t]);
        }
        let center = PlotId::new(num(&c["plot"]));
        let s = w.state();
        let (id, _) = s.city_at_plot(center).unwrap();
        let plots: Vec<_> = s.board().geometry().city_plots(center).collect();
        assert_eq!(plots.len(), 37);
        let mut workers = vec![];
        for (&plot, n) in plots.iter().zip(c["jobs"].as_array().unwrap()).skip(1) {
            if num(n) > 0 {
                assert_eq!(s.board().city_owner(plot), Some(id));
                workers.extend(std::iter::repeat_n(plot, num(n) as usize));
            }
        }
        assert_eq!(workers.len(), num(&c["pop"]) as usize);
        w.edit_city(id, |city| city.worked_plots = workers);
        let flat = |s: &GameState| {
            modifiers::sum_yields(
                r,
                s,
                TargetKind::City,
                Channel::YieldFlat,
                &EvalContext::for_city(actor, id),
            )
            .culture
        };
        let with = flat(w.state());
        w.player_mut(actor).unwrap().set_government(ids.chiefdom);
        let delta = with - flat(w.state());
        w.player_mut(actor)
            .unwrap()
            .set_government(ids.digital_democracy);
        let specialties = c["districts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|district| {
                district["complete"] == true
                    && !matches!(
                        district["type"].as_str(),
                        Some("DISTRICT_AQUEDUCT" | "DISTRICT_NEIGHBORHOOD")
                    )
            })
            .count();
        assert_eq!(delta, specialties as i32 * 200);
        government_culture += delta;
        if c["plot"] == 4090 {
            // Supply full loyalty and Ecstatic happiness for both samples.
            for b in [
                ids.monument,
                r.buildings.iter().find(|b| b.key == "grove").unwrap().kind,
            ] {
                economy::create_building(r, &mut w, id, b);
            }
            w.edit_city(id, |city| city.luxury_amenities = 10);
            let output = |s: &GameState| economy::city_yields(r, s, id).culture / 100;
            assert_eq!(output(w.state()), num(&e["Culture"]["203"]) as i32);
            assert_eq!(
                works::owner_output(r, w.state(), w.state().cities().get(id).unwrap())
                    .0
                    .culture,
                400
            );
            w.edit_works(id, |v| v.clear());
            w.player_mut(actor).unwrap().set_government(ids.chiefdom);
            assert_eq!(output(w.state()), num(&e["Culture"]["202"]) as i32);
            w.player_mut(actor)
                .unwrap()
                .set_government(ids.digital_democracy);
        }
    }
    assert_eq!(observed, [1078, 1100, 1267]);
    assert_eq!(government_culture, 10000);
    // Only the identity of the suzerain matters for the two policy rates.
    for suzerain in d["suzerains"].as_array().unwrap() {
        let minor = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::CityState,
            d["end"]["plots"].as_array().unwrap().len(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
        if let Some(id) = suzerain.as_u64() {
            w.add_envoys(PlayerId::new(id as _), minor, 3);
        }
    }
    let rates = modifiers::sum_yields(
        r,
        w.state(),
        TargetKind::Player,
        Channel::LocalYieldPercent,
        &EvalContext::for_player(actor),
    );
    assert_eq!((rates.culture, rates.science), (20, 20));
}
