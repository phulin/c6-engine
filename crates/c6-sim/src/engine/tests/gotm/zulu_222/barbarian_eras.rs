//! Target era in archaeological records is the defender's personal era.
use super::*;
use crate::{progression::archaeology, world::barbarians};
use c6_rules::Era;
use c6_state::archaeology::Source;

#[test]
#[ignore = "requires the GOTM 222 pair and moments"]
fn gotm_222_barbarian_battle_eras() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let moments = read("C6_GOTM_222_MOMENTS");
    let mut s = opening(&pair, Leader::Shaka);
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let barb = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Barbarian,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    assert_eq!(barb.index(), 6);
    let mut counts = [0; 6];
    let mut zulu = 0;
    let mut rows = moments.as_array().unwrap().iter().peekable();
    for turn in 1..=211 {
        w.set_turn(turn);
        // Supply combat locations and the attackers' reported eras.
        // All six majors play before seat 63.
        while let Some(m) = rows.next_if(|m| m["turn"] == turn) {
            let water = m["kind"] == "MOMENT_SHIP_SUNK";
            if !water && m["kind"] != "MOMENT_BATTLE_FOUGHT" {
                continue;
            }
            let data = |key: u32| {
                num(&m["extra"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|x| x[0] == key)
                    .unwrap()[1])
            };
            if data(2801681860) != 63 {
                continue;
            }
            let actor = PlayerId::new(num(&m["seat"]));
            let plot = PlotId::new(num(&m["x"]) + 74 * num(&m["y"]));
            let era = r
                .techs
                .iter()
                .find(|d| d.era as u32 == data(1306798379))
                .unwrap()
                .era;
            w.player_mut(actor).unwrap().set_era(era);
            archaeology::battle(&mut w, actor, barb, plot, water);
            let record = w.state().archaeology().moments.last().unwrap();
            assert_eq!(record.source == Source::Shipwreck, water);
            let (id, target) = record.opponent.unwrap();
            assert_eq!(id, barb);
            assert_eq!(target as u32, data(1453187739), "T{turn}");
            counts[target as usize] += 1;
            if actor.index() == 0 {
                zulu += 1;
            }
        }
        // At each transition supply three of six majors with a common
        // discovery. Neither its identity nor its actual providers are known.
        let next = match turn {
            71 => Some(Era::Medieval),
            105 => Some(Era::Renaissance),
            130 => Some(Era::Industrial),
            170 => Some(Era::Modern),
            _ => None,
        };
        if let Some(era) = next {
            for seat in 1..=3 {
                let mut p = w.player_mut(PlayerId::new(seat)).unwrap();
                if era == Era::Medieval {
                    p.insert_civic(r.civics.iter().find(|d| d.era == era).unwrap().kind);
                } else {
                    p.insert_tech(r.techs.iter().find(|d| d.era == era).unwrap().kind);
                }
            }
        }
        barbarians::activate_research(r, &mut w, barb);
        if turn == 1 {
            let p = w.state().players().get(barb).unwrap();
            assert!(p.has_tech(i.shipbuilding));
            assert_eq!(p.era, Era::Ancient);
        }
    }
    assert_eq!(counts, [0, 103, 112, 74, 103, 120]);
    assert_eq!(zulu, 85);
}

#[test]
#[ignore = "requires the GOTM 222 pair and moments"]
fn gotm_222_clan_dispersals_after_theft() {
    use c6_rules::barbarians::{ClanKind, TribeKind, TribeName};
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let moments = read("C6_GOTM_222_MOMENTS");
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut count = 0;
    for m in moments.as_array().unwrap().iter().filter(|m| {
        m["seat"] == 0
            && matches!(
                m["kind"].as_str(),
                Some(
                    "MOMENT_BARBARIAN_CAMP_DESTROYED"
                        | "MOMENT_BARBARIAN_CAMP_DESTROYED_NEAR_YOUR_CITY"
                )
            )
    }) {
        let turn = num(&m["turn"]);
        let site = PlotId::new(num(&m["x"]) + num(&pair["start"]["width"]) * num(&m["y"]));
        let mut s = opening(&pair, Leader::Shaka);
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.set_clan_claim_counter(0);
        w.player_mut(actor)
            .unwrap()
            .set_human_difficulty(Some(Difficulty::Deity));
        for c in pair["cities"]
            .as_array()
            .unwrap()
            .iter()
            .take_while(|c| c["founded"].as_u64().is_some_and(|t| t <= u64::from(turn)))
        {
            w.set_turn(num(&c["founded"]));
            crate::lifecycle::apply_found_city(
                r,
                i,
                &mut w,
                actor,
                UnitId::NONE,
                PlotId::new(num(&c["plot"])),
                String::new(),
            );
        }
        w.set_turn(turn);
        // The ledger gives the camp and credit, not its type, thefts or combatant.
        w.place_camp(site, turn);
        let tribe = w
            .start_tribe(
                site,
                TribeName {
                    kind: TribeKind::Clan(ClanKind::Open),
                    number: 1,
                },
            )
            .unwrap();
        // One possible new Eureka per camp tests the Free Inquiry residual.
        // Neither technology is identified in the moment data.
        let tech = [i.archery, i.machinery][count as usize];
        let barb = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Barbarian,
            w.state().board().plot_count(),
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
        w.player_mut(PlayerId::new(1))
            .unwrap()
            .trigger_boost(c6_rules::boosts::Reward::Eureka(tech));
        barbarians::activate_research(r, &mut w, barb);
        assert!(!w.state().players().get(barb).unwrap().has_tech(tech));
        let mut rt = SimRuntime::rebuild(&s);
        barbarians::activate(r, i, &mut s, &mut log, &mut rt, barb, &mut Vec::new());
        let mut w = s.world_mut(&mut log);
        assert_eq!(w.state().tribes()[tribe.index()].theft_order, [tech]);
        w.edit_age(actor, |a| {
            a.age = Age::Normal;
            a.dedications.insert(Dedication::FreeInquiry as usize);
        });
        let unit = crate::world::spawn_unit(r, &mut w, actor, i.warrior, site, None);
        assert!(w.state().board().has_camp(site));
        let before = w.state().players().get(actor).unwrap().ages.era_score;
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        let report = sim
            .execute(actor, Command::Combat(CombatOrder::DisperseClan { unit }))
            .unwrap();
        let cleared = GameEvent::CampCleared {
            player: actor,
            plot: site,
        };
        assert_eq!(report.events.iter().filter(|e| **e == cleared).count(), 1);
        let ages = &sim.state().players().get(actor).unwrap().ages;
        let credit = ages.quest_scores.points(EraQuest::Eureka);
        assert_eq!(credit, 1);
        let graph = |n: usize| pair["graphs"]["ERASCORE"][n - 1][1].as_f64().unwrap() as u32;
        assert_eq!(
            ages.era_score - before,
            graph(turn as usize + 1) - graph(turn as usize)
        );
        assert_eq!(ages.era_score - before - credit, num(&m["score"]));
        assert_eq!(
            pair["turns"][turn as usize - 1]["stats"]["BarbarianCampsCleared"],
            count
        );
        count += 1;
        assert_eq!(
            pair["turns"][turn as usize]["stats"]["BarbarianCampsCleared"],
            count
        );
    }
    assert_eq!(count, 2);
}

#[test]
#[ignore = "requires the GOTM 222 pair and clan ledgers"]
fn gotm_222_clan_bribe() {
    use c6_rules::barbarians::{ClanDeal, ClanKind, TribeKind, TribeName};
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ledger = read("C6_GOTM_222_CLANS");
    assert_eq!(ledger[0].as_array().unwrap().len(), 0);
    let tribes = ledger[1].as_array().unwrap();
    assert_eq!(tribes.len(), 27);
    assert_eq!(
        tribes
            .iter()
            .flat_map(|t| t["bribes"].as_array().unwrap())
            .map(|b| num(&b["count"]))
            .sum::<u32>(),
        12
    );
    let local = num(&pair["seat"]["local_player"]);
    let paid: Vec<_> = tribes
        .iter()
        .flat_map(|t| t["bribes"].as_array().unwrap().iter().map(move |b| (t, b)))
        .filter(|(_, b)| b["seat"] == local)
        .collect();
    assert_eq!(paid.len(), 1);
    let (tribe, bribe) = paid[0];
    assert_eq!(tribe["name"], "BARBARIAN_CLAN_MELEE_HILLS_5");
    assert_eq!(bribe["count"], 1);
    let turn = num(&bribe["last"]);
    assert_eq!(turn, 181);
    let camp = PlotId::new(num(&tribe["x"]) + num(&pair["start"]["width"]) * num(&tribe["y"]));
    let actor = PlayerId::new(local as _);
    let mut state = opening(&pair, Leader::Shaka);
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let sample = &pair["turns"][turn as usize - 1];
    // Recreate the city count at the recorded sites. The four acquired
    // cities need no previous owners for this price calculation.
    for c in pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| num(&c["appeared"]) < turn)
    {
        w.set_turn(num(&c["appeared"]));
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            actor,
            UnitId::NONE,
            PlotId::new(num(&c["plot"])),
            String::new(),
        );
    }
    assert_eq!(
        w.state().players().get(actor).unwrap().cities.len(),
        num(&sample["cities"]) as usize
    );
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Barbarian,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    w.set_turn(turn);
    w.set_clan_claim_counter(0);
    w.place_camp(camp, turn);
    let id = w
        .start_tribe(
            camp,
            TribeName {
                kind: TribeKind::Clan(ClanKind::Hills),
                number: 5,
            },
        )
        .unwrap();
    w.update_player_sight(actor, |p, _, _| {
        p.discovered.insert(camp.index());
        p.visible.insert(camp.index());
    });
    let balance = i64::from(num(&sample["stats"]["Gold"])) * 100;
    *w.player_mut(actor).unwrap().gold_mut() = balance;
    let cmd = Command::Combat(CombatOrder::ClanDeal {
        camp,
        deal: ClanDeal::Bribe,
    });
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(actor, cmd.clone()).unwrap();
    let t = &sim.state().tribes()[id.index()];
    assert_eq!(t.transactions[0].turn, turn);
    assert_eq!(t.protection(actor), 20);
    assert_eq!(
        sim.state().players().get(actor).unwrap().gold,
        balance - 55000
    );
    assert!(sim.validate(actor, &cmd).is_err());
}
