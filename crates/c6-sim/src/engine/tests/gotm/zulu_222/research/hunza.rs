use super::*;
use crate::state::{Clan, income::TICK};
use crate::{progression, world};
use c6_core::{CivicKind, TechKind, UnitKind};
use c6_core::{RouteTier, TribeId};
use c6_rules::{
    CityState, Era,
    barbarians::{TribeKind, TribeName},
};

fn reserve(w: &mut WorldMut<'_>, plot: PlotId, points: i32) -> TribeId {
    let r = stock_rules();
    w.place_camp(plot, 1);
    let id = w
        .start_tribe(
            plot,
            TribeName {
                kind: TribeKind::Melee,
                number: 1,
            },
        )
        .unwrap();
    let unit = |index| {
        r.units
            .iter()
            .find(|u| u.collection_index == index)
            .map(|u| u.kind)
    };
    w.edit_tribe(id, |t| {
        t.clan = Some(Clan {
            conversion_points: points,
            best_units: [
                Some(UnitKind::Infantry),
                unit(58),
                None,
                None,
                unit(54),
                None,
            ],
            ..Clan::default()
        })
    });
    w.set_clan_seats(vec![(CityState::Hunza, Difficulty::Deity)]);
    id
}

#[test]
fn conversion_enters_roster_after_barbarian_activation() {
    let mut s = field();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = add(&mut w, PlayerKind::Major);
    let b = add(&mut w, PlayerKind::Major);
    let barb = add(&mut w, PlayerKind::Barbarian);
    w.set_active_player(barb);
    w.set_turn(182);
    w.set_world_era(Industrial);
    let plot = PlotId::new(34);
    w.update_player_sight(a, |p, _, _| {
        p.discovered.insert(plot.index());
    });
    let tribe = reserve(&mut w, plot, 120);
    let old = world::spawn_unit(&mut w, barb, UnitKind::Warrior, plot, Some(tribe));
    w.edit_unit(old, |u| u.hp = 54);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.continue_activation(barb, &mut vec![]);
    let s = sim.state();
    assert!(!s.board().has_camp(plot));
    assert!(!s.tribes()[tribe.index()].alive);
    assert!(s.clan_seats().is_empty());
    assert!(s.units().get(old).is_none());
    let minor = PlayerId::new(3);
    let p = s.players().get(minor).unwrap();
    assert_eq!(p.era, Industrial);
    assert_eq!(p.city_state, Some(CityState::Hunza));
    assert!(s.diplomacy().has_met(a, minor));
    assert!(!s.diplomacy().has_met(b, minor));
    let new = p.units[0];
    let unit = s.units().get(new).unwrap();
    assert_eq!((unit.hp, unit.plot, unit.tribe), (54, plot, None));
    assert_eq!(s.captured_from(new), None);
    sim.advance_roster(barb, &mut vec![]);
    let p = sim.state().players().get(minor).unwrap();
    assert_eq!(p.era, Era::Ancient);
    assert_eq!(p.science_overflow_precise(), 640 * TICK);
    assert_eq!(p.culture_overflow_precise(), 332 * TICK);
    assert_eq!(sim.state().board().route_tier(plot), RouteTier::Industrial);
}

#[test]
#[ignore = "requires GOTM 222 pair and Hunza ratings"]
fn gotm_222_hunza() {
    let read = |k| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(k).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let h = &ratings["hunza"];
    let g = &h["graphs"];
    let mut s = opening(&pair, Leader::Shaka);
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let barb = add(&mut w, PlayerKind::Barbarian);
    let plot = PlotId::new(num(&h["plot"]));
    assert_eq!(h["founded"], 182);
    assert_eq!(h["road"], serde_json::json!([2, 4]));
    assert_eq!(
        g["TOTALBUILDINGSBUILT"],
        serde_json::json!([[182, 512], [201, 256]])
    );
    // Check both shuffles from the saved seed. Five random major
    // selections (two draws each) are a reconstruction of the RNG offset.
    let slots = &ratings["minor_slots"];
    *w.gameplay_rng() = c6_core::StockRng::from_seed(num(&slots["seed"]) as u64);
    for _ in 0..10 {
        w.gameplay_rng().advance();
    }
    let setup = world::StockSetup {
        barbarian_clans: true,
        difficulty: Difficulty::Deity,
        ..Default::default()
    };
    let active = world::resolve_minors(&mut w, setup, 6, 6, true).unwrap();
    let seats = w.state().clan_seats().to_vec();
    assert_eq!((active.len(), seats.len()), (6, 42));
    let names: Vec<_> = active
        .into_iter()
        .chain(seats.iter().map(|e| e.0))
        .map(|c| match c {
            CityState::Anshan => "BABYLON".into(),
            CityState::Mitla => "PALENQUE".into(),
            CityState::BandarBrunei => "JAKARTA".into(),
            CityState::Venice => "ANTIOCH".into(),
            CityState::Mogadishu => "LISBON".into(),
            _ => c.name().replace([' ', '-'], "_").to_uppercase(),
        })
        .collect();
    assert_eq!(serde_json::json!(names), slots["leaders"]);
    assert_eq!(w.gameplay_rng().call_count(), 106);
    // Six previously activated seats are confirmed by the two configurations.
    w.set_clan_seats(seats[6..].to_vec());
    // Supply a valid open clan at threshold and barbarian technologies.
    // The actual rolls, type and source of technologies remain unknown.
    w.set_turn(182);
    w.set_world_era(Industrial);
    w.place_camp(plot, 1);
    let id = w
        .start_tribe(
            plot,
            TribeName {
                kind: TribeKind::Clan(c6_rules::barbarians::ClanKind::Open),
                number: 1,
            },
        )
        .unwrap();
    w.edit_tribe(id, |t| t.clan.as_mut().unwrap().conversion_points = 120);
    for index in [r.unit(UnitKind::Infantry).collection_index, 58, 54] {
        let tech = r
            .units
            .iter()
            .find(|u| u.collection_index == index)
            .unwrap()
            .prereq_tech
            .unwrap();
        w.player_mut(barb).unwrap().grant_barbarian_tech(tech);
    }
    world::barbarians::activate(&mut s.world_with_rules(r, &mut context), barb, &mut vec![]);

    context.verify_matches_rebuild(&s).unwrap();
    let mut w = s.world_mut(&mut context);
    let city = w.state().city_at_plot(plot).unwrap().0;
    let owner = w.state().cities().get(city).unwrap().owner;
    let p = w.state().players().get(owner).unwrap();
    assert_eq!(p.city_state, Some(CityState::Hunza));
    assert_eq!(w.state().clan_seats(), &seats[7..]);
    assert!(p.government.is_none() && p.units.is_empty());
    assert_eq!(p.techs.count() + p.civics.count(), 0);
    assert_eq!(
        h["strengths"],
        serde_json::json!([
            p.highest_melee_strength,
            p.highest_ranged_strength,
            p.highest_bombard_strength
        ])
    );
    assert_eq!(p.tech_progress[TechKind::Sailing.index()], 1500);
    assert_eq!(p.tech_progress[TechKind::Engineering.index()], 6300);
    // Supply research choices consistent with the score increments.
    for turn in 182..=210 {
        w.set_turn(turn);
        let mut p = w.player_mut(owner).unwrap();
        if turn > 182 && p.current_tech.is_none() {
            let next = [TechKind::Astrology, TechKind::Sailing, TechKind::Pottery]
                .into_iter()
                .find(|&t| !p.has_tech(t))
                .unwrap();
            p.set_current_tech(Some(next));
        }
        if turn > 182 && p.current_civic.is_none() {
            let next = [
                CivicKind::CodeOfLaws,
                CivicKind::Craftsmanship,
                CivicKind::MilitaryTradition,
            ]
            .into_iter()
            .find(|&c| !p.has_civic(c))
            .unwrap();
            p.set_current_civic(Some(next));
        }
        crate::engine::opening_income(
            &mut w,
            owner,
            &mut vec![],
            &mut vec![],
            crate::engine::IncomeScope::Live,
        );
        progression::activate_era(&mut w, owner);
        // Supply the growth and building after income. Their yield steps
        // are observable in the next global turn's summary.
        if turn == 196 {
            w.edit_city(city, |c| c.population = 2);
            economy::reassign_citizens(&mut w, city);
        }
        if turn == 201 {
            economy::create_building(&mut w, city, c6_core::BuildingKind::Monument);
        }
        let rates = economy::treasury::budget(r, w.state(), owner, |_, _| {}).total;
        let score = lifecycle::live_score(r, w.state(), owner).total();
        for (key, value) in [
            ("SCIENCEPERTURN", rates.science),
            ("CULTURE", rates.culture),
            ("SCOREPERTURN", i64::from(score) * 256),
        ] {
            assert_eq!(
                g[key][(turn - 182) as usize],
                serde_json::json!([turn + 1, value]),
                "{key} T{turn}"
            );
        }
    }
    let p = w.state().players().get(owner).unwrap();
    assert_eq!(p.era, Era::Ancient);
    assert_eq!(w.state().board().route_tier(plot), RouteTier::Industrial);
    assert_eq!(
        h["population"],
        w.state().cities().get(city).unwrap().population
    );
    assert_eq!(
        p.tech_progress_precise(TechKind::Pottery.index()),
        i64::from(num(&ratings["techs"][20]["progress_q8"]["0"])) * TICK
    );
    assert_eq!(
        p.civic_progress_precise(CivicKind::MilitaryTradition.index()),
        i64::from(num(&ratings["civics"][20]["progress_q8"]["3"])) * TICK
    );
}

fn begin_archive(w: &mut WorldMut<'_>) {
    use crate::state::intelligence::Contact;
    let [a, b] = [0, 1].map(PlayerId::new);
    w.set_met(a, b);
    w.edit_intelligence(|intel| {
        intel.record(
            a,
            b,
            Contact {
                since: 1,
                level: 0,
                source: None,
                citizen: None,
            },
        )
    });
}

fn era_signals(s: &GameState, player: PlayerId) -> Vec<Value> {
    use crate::state::intelligence::Occurrence;
    s.intelligence()
        .occurrences()
        .iter()
        .filter_map(|item| match *item {
            Occurrence::EraChanged {
                turn,
                subject,
                old,
                new,
            } if subject == player => Some(serde_json::json!([
                turn,
                subject.index(),
                old.map(|e| e as u8),
                new as u8
            ])),
            _ => None,
        })
        .collect()
}

#[test]
fn ancient_conversion_has_one_initial_era_after_reload() {
    let r = stock_rules();
    let mut s = field();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    add(&mut w, PlayerKind::Major);
    add(&mut w, PlayerKind::Major);
    let barb = add(&mut w, PlayerKind::Barbarian);
    begin_archive(&mut w);
    w.set_turn(80);
    let site = PlotId::new(34);
    reserve(&mut w, site, 120);
    world::barbarians::activate(&mut s.world_with_rules(r, &mut context), barb, &mut vec![]);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let owner = s.city_at_plot(site).unwrap().1.owner;
    progression::activate_era(&mut s.world_with_rules(r, &mut context), owner);
    assert_eq!(
        era_signals(&s, owner),
        [serde_json::json!([80, 3, null, 0])]
    );
    assert!(s.intelligence().reports(PlayerId::new(0)).is_empty());
}

#[test]
#[ignore = "requires GOTM 222 pair, dated ratings and clans"]
fn gotm_222_seven_initial_eras_and_shaka() {
    use CityState::*;
    let read = |k| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(k).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let clans = read("C6_GOTM_222_CLANS");
    let actions = &ratings["actions"];
    let ledger = actions["eras"].as_array().unwrap();
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    // Independent conversions on recorded camp sites. No assumptions
    // about the interval before a lost minor regained its original city.
    for (n, identity) in [Venice, Vilnius, Muscat, Cardiff, Yerevan, HongKong, Hunza]
        .into_iter()
        .enumerate()
    {
        let seat = 12 + n;
        let site = num(&actions["centers"][seat.to_string()]);
        assert_eq!(
            clans[1]
                .as_array()
                .unwrap()
                .iter()
                .filter(|t| num(&t["x"]) + 74 * num(&t["y"]) == site)
                .count(),
            1
        );
        let turn = num(&ratings["declarations"]["TOTALCITIESBUILT"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x[1] == seat)
            .unwrap()[0]);
        let expected: Vec<_> = ledger
            .iter()
            .filter(|x| x[1] == seat && x[0] == turn)
            .cloned()
            .collect();
        assert_eq!(expected.len(), 2);
        let start = [
            Era::Classical,
            Era::Medieval,
            Era::Medieval,
            Era::Medieval,
            Era::Medieval,
            Era::Renaissance,
            Era::Industrial,
        ][n];
        let mut s = opening(&pair, Leader::Shaka);
        let mut w = s.world_mut(&mut context);
        begin_archive(&mut w);
        let barb = add(&mut w, PlayerKind::Barbarian);
        while w.state().players().slot_count() < seat {
            add(&mut w, PlayerKind::CityState);
        }
        w.set_turn(turn);
        w.set_world_era(start);
        reserve(&mut w, PlotId::new(site), 120);
        w.set_clan_seats(vec![(identity, Difficulty::Deity)]);
        world::barbarians::activate(&mut s.world_with_rules(r, &mut context), barb, &mut vec![]);
        let owner = s.city_at_plot(PlotId::new(site)).unwrap().1.owner;
        assert_eq!(s.players().get(owner).unwrap().era, start);
        assert_eq!(era_signals(&s, owner), expected[..1]);
        progression::activate_era(&mut s.world_with_rules(r, &mut context), owner);
        assert_eq!(era_signals(&s, owner), expected);
    }
    let mut s = opening(&pair, Leader::Shaka);
    let mut w = s.world_mut(&mut context);
    begin_archive(&mut w);
    let actor = PlayerId::new(0);
    // The T177 Steel occurrence follows an influence signal. An
    // after-activation completion is consistent with the T178 change.
    for turn in 1..=211 {
        w.set_turn(turn);
        if turn == 177 {
            progression::activate_era(&mut w, actor);
        }
        let discoveries = |name: &str| {
            actions["discoveries"][name]
                .as_array()
                .unwrap()
                .iter()
                .filter(move |x| x[0] == turn)
                .map(|x| num(&x[1]) as u16)
        };
        for n in discoveries("TechsAcquired") {
            w.player_mut(actor).unwrap().insert_tech(
                r.techs
                    .iter()
                    .find(|d| d.collection_index == n)
                    .unwrap()
                    .kind,
            );
        }
        for n in discoveries("CivicsAcquired") {
            w.player_mut(actor).unwrap().insert_civic(
                r.civics
                    .iter()
                    .find(|d| d.collection_index == n)
                    .unwrap()
                    .kind,
            );
        }
        if turn != 177 {
            progression::activate_era(&mut w, actor);
        }
    }
    assert_eq!(
        era_signals(&s, actor),
        ledger
            .iter()
            .filter(|x| x[1] == 0)
            .cloned()
            .collect::<Vec<_>>()
    );
}

#[test]
#[ignore = "requires the GOTM 222 pair and tribes"]
fn gotm_222_clan_conversion_balances() {
    use c6_rules::barbarians::ClanKind;
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ledger = read("C6_GOTM_222_CLANS");
    let rows = ledger[1].as_array().unwrap();
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    add(&mut w, PlayerKind::Barbarian);
    w.set_turn(211);
    w.set_clan_claim_counter(0);
    // Only availability matters for refreshing validity.
    w.set_clan_seats(vec![(CityState::Hunza, Difficulty::Deity)]);
    let mut sites = vec![];
    for row in rows {
        let plot = PlotId::new(num(&row["y"]) * num(&pair["end"]["width"]) + num(&row["x"]));
        if pair["end"]["plots"][plot.index()]["saved_owner"].is_number() {
            assert_eq!(row["conversion"], -1);
            continue;
        }
        let (label, number) = row["name"].as_str().unwrap().rsplit_once('_').unwrap();
        let kind = match label {
            "BARBARIAN_CLAN_MELEE_HILLS" => ClanKind::Hills,
            "BARBARIAN_CLAN_MELEE_FOREST" => ClanKind::Forest,
            "BARBARIAN_CLAN_MELEE_OPEN" => ClanKind::Open,
            "BARBARIAN_CLAN_CAVALRY_OPEN" => ClanKind::PlainsRiders,
            _ => unreachable!(),
        };
        w.place_camp(plot, 211);
        let id = w
            .start_tribe(
                plot,
                TribeName {
                    kind: TribeKind::Clan(kind),
                    number: number.parse().unwrap(),
                },
            )
            .unwrap();
        if row["alive"] == 0 {
            assert!(w.remove_camp(plot));
        }
        let points = row["conversion"].as_i64().unwrap() as i32;
        // Supply the two accumulated balances. All other records start
        // enabled at zero to test invalidation by the saved city sites.
        w.edit_tribe(id, |t| {
            t.clan.as_mut().unwrap().conversion_points = points.max(0)
        });
        sites.push((id, plot, points));
    }
    assert_eq!(sites.len(), 6);
    assert_eq!(
        sites
            .iter()
            .filter(|(_, _, n)| *n >= 0)
            .map(|(_, p, n)| (p.index(), *n))
            .collect::<Vec<_>>(),
        [(546, 5), (1143, 7)]
    );
    // Only city spacing matters. Use one host for the saved nearby centers.
    for c in pair["city_entities"].as_array().unwrap() {
        let center = PlotId::new(num(&c["plot"]));
        if w.state().city_at_plot(center).is_none()
            && sites
                .iter()
                .any(|(_, p, _)| w.state().board().geometry().distance(center, *p) <= 3)
        {
            lifecycle::create_city(&mut w, PlayerId::new(0), None, center, String::new());
        }
    }
    for &(id, _, points) in &sites {
        assert_eq!(
            w.state().tribes()[id.index()]
                .clan
                .unwrap()
                .conversion_points,
            points
        );
        // Loading must clear stale progress even on retired records.
        if points < 0 {
            w.edit_tribe(id, |t| t.clan.as_mut().unwrap().conversion_points = 1);
        }
    }
    let sim = Simulator::from_snapshot(s);
    for (id, _, points) in sites {
        assert_eq!(
            sim.state().tribes()[id.index()]
                .clan
                .unwrap()
                .conversion_points,
            points
        );
    }
}
