use super::*;
use crate::state::Board;
use crate::{CombatOrder, MovementOrder};
use crate::{Command, GameEvent, Simulator, world::spawn_unit};
use c6_core::{StockRng, UnitKind};
use c6_rules::{Difficulty, Era, Terrain, UnitClass, WorkKind, stock_rules};

const ACTOR: PlayerId = PlayerId::new(0);
const MINOR: PlayerId = PlayerId::new(1);
const START: PlotId = PlotId::new(104);
const HUT: PlotId = PlotId::new(105);

fn setup(kind: UnitKind, cities: &[u32]) -> (GameState, UnitId) {
    setup_speed(kind, cities, c6_rules::GameSpeed::Standard)
}

fn setup_speed(kind: UnitKind, cities: &[u32], speed: c6_rules::GameSpeed) -> (GameState, UnitId) {
    let (r, ids) = stock_rules();
    let mut s = GameState::new_at_speed(
        19,
        5,
        500,
        Board::new(20, 12, false, Terrain::Grassland),
        r.wonders.len(),
        speed,
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for role in [PlayerKind::Major, PlayerKind::CityState, PlayerKind::Major] {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            role,
            240,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
    }
    for &i in cities {
        let plot = PlotId::new(i);
        let settler = spawn_unit(r, &mut w, ACTOR, ids.settler, plot, None);
        crate::lifecycle::apply_found_city(r, ids, &mut w, ACTOR, settler, plot, String::new());
    }
    let u = spawn_unit(r, &mut w, ACTOR, kind, START, None);
    w.place_village(HUT);
    (s, u)
}

fn weights(s: &GameState, id: UnitId) -> [u32; 7] {
    let (r, _) = stock_rules();
    let table = r.villages.as_ref().unwrap();
    let p = s.players().get(ACTOR).unwrap();
    let visit = Visit {
        rules: r,
        state: s,
        player: p,
        unit: s.units().get(id),
        plot: HUT,
        resource: strategic(r, s, p, table),
    };
    let mut result = [0; 7];
    for (cat, _, choices) in visit.candidates(table) {
        result[cat as usize] = choices.iter().map(|c| c.weight).sum();
    }
    result
}

#[test]
fn speed_adjusts_unit_and_plot_gates_gold_faith_and_strategic_grants() {
    use c6_rules::GameSpeed;
    let (r, i) = stock_rules();
    let table = r.villages.as_ref().unwrap();
    for (speed, (turn, gold, faith)) in GameSpeed::ALL.into_iter().zip([
        (10, 37, 10),
        (13, 50, 13),
        (20, 75, 20),
        (30, 112, 30),
        (60, 225, 60),
    ]) {
        let (mut s, unit) = setup_speed(i.warrior, &[61], speed);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        for (t, valid) in [(turn - 1, false), (turn, true)] {
            w.set_turn(t);
            let s = w.state();
            for mover in [None, s.units().get(unit)] {
                let visit = Visit {
                    rules: r,
                    state: s,
                    player: s.players().get(ACTOR).unwrap(),
                    unit: mover,
                    plot: HUT,
                    resource: None,
                };
                assert_eq!(
                    visit.eligible(&table.choices[Category::Gold as usize][1]),
                    valid
                );
                assert_eq!(
                    visit.eligible(&table.choices[Category::Faith as usize][2]),
                    valid
                );
            }
        }
        for reward in [
            Reward::Gold(75),
            Reward::Faith(20),
            Reward::Favor(20),
            Reward::Strategic(20),
        ] {
            apply(r, &mut w, ACTOR, None, Some(i.iron), reward);
        }
        let p = w.state().players().get(ACTOR).unwrap();
        assert_eq!(
            (
                p.gold,
                p.faith,
                p.diplomatic_favor,
                p.strategic_amount(i.iron)
            ),
            (gold * 100, faith * 100, 20, faith as i32)
        );
    }
}

#[test]
fn category_weight_rounds_once_and_invalid_subtypes_do_not_dilute_draws() {
    let (_, ids) = stock_rules();
    let (s, id) = setup(ids.builder, &[]);
    assert_eq!(weights(&s, id), [55, 0, 0, 0, 55, 0, 0]);
    let (mut s, id) = setup(ids.warrior, &[61]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(ACTOR).unwrap().set_trade_capacity(1);
    for (turn, expected) in [
        (14, [70, 55, 0, 55, 55, 75, 0]),
        (15, [70, 55, 0, 55, 55, 100, 0]),
        (20, [70, 85, 55, 55, 55, 100, 0]),
        (30, [100, 85, 55, 55, 85, 100, 60]),
        (40, [100, 100, 85, 55, 85, 100, 60]),
        (50, [100, 100, 85, 55, 100, 100, 60]),
        (60, [100, 100, 100, 55, 100, 100, 60]),
    ] {
        w.set_turn(turn);
        assert_eq!(weights(w.state(), id), expected, "turn {turn}");
    }
    w.edit_unit(id, |u| u.hp = 76);
    assert_eq!(weights(w.state(), id)[3], 55);
    w.edit_unit(id, |u| {
        u.hp = 75;
        u.xp = u.xp_for_next_level();
    });
    assert_eq!(weights(w.state(), id)[3], 60);
    w.set_met(ACTOR, MINOR);
    assert_eq!(weights(w.state(), id)[6], 100);
    w.player_mut(MINOR).unwrap().set_alive(false);
    assert_eq!(weights(w.state(), id)[6], 60);
    let weights: Vec<_> = (0..12)
        .map(|n| Category::Gold.weight(n, c6_rules::Content::default()))
        .collect();
    assert_eq!(weights, [700, 350, 175, 88, 44, 22, 11, 5, 3, 1, 1, 1]);
}

#[test]
fn movement_claims_once_and_replays_category_history_and_human_recon_xp() {
    let (_, ids) = stock_rules();
    let (mut s, id) = setup(ids.scout, &[61]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut p = w.player_mut(ACTOR).unwrap();
    p.set_human_difficulty(Some(Difficulty::Prince));
    p.village_history_mut().record(Category::Culture);
    let balance = p.gold;
    // At turn one Culture has 400 weight, followed by Gold, Military,
    // Science and Survivors at 800 each. Gold offers only the small grant.
    let mut rng = (0..)
        .map(StockRng::from_seed)
        .find(|rng| (400..800).contains(&rng.clone().below(3600)))
        .unwrap();
    crate::progression::research::initialize(stock_rules().0, &mut w);
    crate::progression::great_people::initialize(stock_rules().0, &mut w);
    *w.gameplay_rng() = rng;
    rng.below(3600);
    rng.below(55);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let report = sim
        .execute(
            ACTOR,
            Command::Movement(MovementOrder::MoveUnit { unit: id, to: HUT }),
        )
        .unwrap();
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| matches!(
                e,
                GameEvent::VillageClaimed {
                    player: ACTOR,
                    plot: HUT
                }
            ))
            .count(),
        1
    );
    let reward = crate::state::reports::VillageReward {
        player: ACTOR,
        plot: HUT,
        trigger: crate::state::reports::VillageTrigger::Unit(id),
        category: Category::Gold,
        reward: Reward::Gold(40),
        nearest_city: None,
    };
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| **e == GameEvent::VillageReward(reward))
            .count(),
        1
    );
    let after = sim.state();
    assert!(!after.board().has_village(HUT));
    assert_eq!(after.rng().gameplay, rng);
    let p = after.players().get(ACTOR).unwrap();
    assert_eq!(p.gold, balance + 4000);
    assert_eq!(p.village_history.count(Category::Gold), 1);
    assert_eq!(p.ages.era_score, 1);
    assert_eq!(after.units().get(id).unwrap().xp, 5);
    let mut snapshot: GameState =
        serde_json::from_slice(&serde_json::to_vec(after).unwrap()).unwrap();
    assert_eq!(&snapshot, after);
    assert!(!enter(
        stock_rules().0,
        &mut snapshot.world_mut(&mut context),
        HUT,
        id
    ));
    assert_eq!(&snapshot, after);
}

#[test]
fn excluded_units_and_minor_players_leave_the_hut_and_stream_untouched() {
    let (r, ids) = stock_rules();
    for (kind, owner) in [
        (ids.trader, ACTOR),
        (ids.missionary, ACTOR),
        (ids.warrior, MINOR),
    ] {
        let (mut s, id) = setup(kind, &[]);
        let rng = *s.rng();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        if owner != ACTOR {
            w.transfer_unit(id, owner);
        }
        w.move_unit(id, HUT);
        assert!(!enter(r, &mut w, HUT, id));
        assert_eq!(*s.rng(), rng);
        assert!(s.board().has_village(HUT));
    }
}

#[test]
fn all_twenty_two_rewards_are_reachable_and_applied_by_stock_draws() {
    let (r, ids) = stock_rules();
    let (mut original, id) = setup(ids.warrior, &[61, 107]);
    let mut context = crate::SimRuntime::setup();
    let mut w = original.world_mut(&mut context);
    w.move_unit(id, HUT);
    w.edit_unit(id, |u| u.hp = 75);
    w.set_turn(60);
    w.set_world_era(Era::Classical);
    w.set_met(ACTOR, MINOR);
    let mut p = w.player_mut(ACTOR).unwrap();
    p.insert_tech(ids.animal_husbandry);
    p.insert_tech(ids.bronze_working);
    p.set_trade_capacity(1);
    p.set_current_tech(Some(ids.pottery));
    p.set_science_overflow(43);
    let [capital, near] = p.cities[..] else {
        panic!()
    };
    w.edit_city(capital, |c| c.population = 4);
    let before = original.players().get(ACTOR).unwrap();
    assert_eq!(weights(&original, id), [100; 7]);
    let mut seen = 0;
    for (group, rows) in [
        [15, 30, 55, 0],
        [15, 30, 55, 0],
        [15, 30, 55, 0],
        [35, 20, 25, 20],
        [15, 30, 55, 0],
        [40, 35, 25, 0],
        [15, 40, 45, 0],
    ]
    .iter()
    .enumerate()
    {
        let mut low = 0;
        for (row, &weight) in rows.iter().enumerate().filter(|(_, weight)| **weight > 0) {
            let mut s = original.clone();
            let mut w = s.world_mut(&mut context);
            let mut rng = (0..)
                .map(StockRng::from_seed)
                .find(|rng| {
                    let mut test = *rng;
                    test.below(5600) / 800 == group as u32
                        && (low..low + weight).contains(&test.below(100))
                        // Keep exercising first-in-the-world Classical era score
                        // by targeting Iron Working on the free technology roll.
                        && ((group,row)!=(4,0)||test.below(6)==5)
                })
                .unwrap();
            low += weight;
            *w.gameplay_rng() = rng;
            rng.below(5600);
            rng.below(100);
            assert!(enter(r, &mut w, HUT, id));
            assert!(
                context
                    .reports()
                    .sites
                    .as_slice()
                    .iter()
                    .any(|entry| matches!(entry,
                        crate::state::Report::VillageReward(v)
                        if v.category == Category::TRIBAL[group]
                            && v.reward == r.villages.as_ref().unwrap().choices[group][row].reward
                            && v.nearest_city == matches!((group,row),(3,0)|(5,_)).then_some(near)
                    ))
            );
            assert!(!s.board().has_village(HUT));
            let p = s.players().get(ACTOR).unwrap();
            assert_eq!(p.village_history.count(Category::TRIBAL[group]), 1);
            assert_eq!(
                p.ages.era_score,
                // The free tech draw wins the first Classical technology worldwide.
                if (group, row) == (4, 0) { 2 } else { 0 },
                "{group}/{row}"
            );
            let u = s.units().get(id).unwrap();
            match (group, row) {
                (0, 0) => {
                    let work = s.cities().get(capital).unwrap().works[0];
                    assert_eq!(work.kind, WorkKind::Relic);
                    assert_eq!(work.relic, Some(rng.below(24) as u8));
                    assert_eq!(s.available_relics().count(), 23);
                    assert_eq!(
                        s.relic_history(),
                        &[crate::state::works::Relic {
                            index: work.relic.unwrap(),
                            turn: s.turn(),
                            origin: ACTOR,
                            source: crate::state::works::RelicSource::TribalVillage
                        }]
                    );
                    assert_eq!(weights(&s, id)[0], 85);
                }
                (0, _) => {
                    assert_eq!(p.civic_boosts.count(), 3 - row as u32);
                    assert!(!p.civic_boosts.contains(ids.c_code_of_laws.index()));
                    rng.below(6);
                    if row == 1 {
                        rng.below(5);
                    }
                }
                (1, _) => assert_eq!(p.gold - before.gold, [12000, 7500, 4000][row]),
                (2, _) => assert_eq!(p.faith - before.faith, [10000, 6000, 2000][row]),
                (3, 0) | (5, 1 | 2) => {
                    let gift = s.units().get(*p.units.last().unwrap()).unwrap();
                    assert_eq!(
                        gift.kind,
                        match (group, row) {
                            (3, 0) => ids.scout,
                            (5, 1) => ids.builder,
                            _ => ids.trader,
                        }
                    );
                    assert!(gift.movement.is_zero());
                    assert_eq!(gift.plot, s.cities().get(near).unwrap().plot);
                }
                (3, 1) => assert_eq!((u.xp, u.hp), (15, 75)),
                (3, 2) => assert_eq!((u.xp, u.hp), (0, 100)),
                (3, 3) => assert_eq!(p.strategic_amount(ids.iron), 20),
                (4, 0) => {
                    let legal = [
                        ids.pottery,
                        ids.mining,
                        ids.sailing,
                        ids.astrology,
                        ids.archery,
                        ids.iron_working,
                    ];
                    let tech = legal[rng.below(legal.len() as u32) as usize];
                    assert!(p.has_tech(tech));
                    assert_eq!(p.techs.count(), 3);
                    assert_eq!(p.current_tech, (tech != ids.pottery).then_some(ids.pottery));
                    assert_eq!(p.science_overflow, 43);
                }
                (4, _) => {
                    assert_eq!(p.tech_boosts.count(), 3 - row as u32);
                    assert!(!p.tech_boosts.contains(ids.mining.index()));
                    rng.below(7);
                    if row == 1 {
                        rng.below(6);
                    }
                }
                (5, 0) => {
                    assert_eq!(s.cities().get(near).unwrap().population, 2);
                    assert!(p.civic_boosts.contains(ids.c_early_empire.index()));
                }
                (6, 0) => assert_eq!(p.governor_titles, 1),
                (6, 1) => assert_eq!(p.envoys_available, 1),
                (6, 2) => assert_eq!(p.diplomatic_favor, 20),
                _ => panic!(),
            }
            assert_eq!(s.rng().gameplay, rng, "{group}/{row}");
            seen += 1;
        }
    }
    assert_eq!(seen, 22);
}

#[test]
fn melee_advance_and_civilian_capture_each_claim_once() {
    let (r, ids) = stock_rules();
    for victim in [ids.warrior, ids.builder] {
        let (mut s, id) = setup(ids.warrior, &[61]);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_war(ACTOR, MINOR, true);
        let enemy = spawn_unit(r, &mut w, MINOR, victim, HUT, None);
        w.edit_unit(enemy, |u| u.hp = 1);
        crate::visibility::refresh_all(r, &mut w);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        let report = sim
            .execute(
                ACTOR,
                Command::Combat(CombatOrder::Attack {
                    attacker: id,
                    mode: c6_rules::AttackMode::Melee,
                    plot: HUT,
                }),
            )
            .unwrap();
        assert_eq!(
            report
                .events
                .iter()
                .filter(|e| matches!(
                    e,
                    GameEvent::VillageClaimed {
                        player: ACTOR,
                        plot: HUT
                    }
                ))
                .count(),
            1
        );
        assert_eq!(sim.state().units().get(id).unwrap().plot, HUT);
        assert!(!sim.state().board().has_village(HUT));
    }
}

#[test]
fn two_boosts_draw_only_once_when_the_earliest_era_has_one_left() {
    let (r, ids) = stock_rules();
    let (mut s, id) = setup(ids.warrior, &[61]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Classical);
    let mut p = w.player_mut(ACTOR).unwrap();
    p.ages_mut()
        .dedications
        .insert(c6_rules::Dedication::FreeInquiry as usize);
    for d in &r.techs {
        if d.era == Era::Ancient && d.has_boost && d.kind != ids.archery {
            p.tech_boosts_mut().insert(d.kind.index());
        }
    }
    let u = *w.state().units().get(id).unwrap();
    let mut expected = w.state().rng().gameplay;
    expected.draw_index(1);
    apply(r, &mut w, ACTOR, Some(&u), None, Reward::Eurekas(2));
    assert_eq!(s.rng().gameplay, expected);
    let p = s.players().get(ACTOR).unwrap();
    assert!(p.tech_boosts.contains(ids.archery.index()));
    assert_eq!(p.ages.era_score, 1);
    assert_eq!(p.tech_boosts.count(), 8);
}

#[test]
fn advanced_recon_and_stockpile_gates_follow_the_player_unlocks() {
    let (r, ids) = stock_rules();
    let table = r.villages.as_ref().unwrap();
    let (mut s, id) = setup(ids.warrior, &[61]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let u = *w.state().units().get(id).unwrap();
    let pick = |s: &GameState| strategic(r, s, s.players().get(ACTOR).unwrap(), table);
    assert_eq!(pick(w.state()), None);
    let cap = stockpile::capacity(r, w.state(), w.state().players().get(ACTOR).unwrap());
    let mut p = w.player_mut(ACTOR).unwrap();
    p.insert_tech(ids.machinery);
    p.insert_tech(ids.bronze_working);
    p.insert_tech(ids.animal_husbandry);
    p.strategic_stock_mut()[ids.iron.index()] = cap;
    p.strategic_stock_mut()[ids.horses.index()] = cap - 1;
    assert_eq!(pick(w.state()), Some(ids.horses));
    apply(
        r,
        &mut w,
        ACTOR,
        Some(&u),
        Some(ids.horses),
        Reward::Strategic(20),
    );
    assert_eq!(
        w.state()
            .players()
            .get(ACTOR)
            .unwrap()
            .strategic_amount(ids.horses),
        cap + 19
    );
    assert_eq!(pick(w.state()), None);
    apply(
        r,
        &mut w,
        ACTOR,
        Some(&u),
        None,
        Reward::BestUnit(UnitClass::Recon),
    );
    let awarded = *s.players().get(ACTOR).unwrap().units.last().unwrap();
    assert_eq!(
        s.units().get(awarded).unwrap().kind,
        r.unit(ids.scout).upgrade_to.unwrap()
    );
}

#[test]
fn annexation_omits_unit_rewards_but_allows_envoys_and_unusable_strategics() {
    let (r, ids) = stock_rules();
    let (original, id) = setup(ids.scout, &[61]);
    let table = r.villages.as_ref().unwrap();
    let p = original.players().get(ACTOR).unwrap();
    let visit = Visit {
        rules: r,
        state: &original,
        player: p,
        unit: None,
        plot: HUT,
        resource: None,
    };
    let choices = visit.candidates(table);
    assert_eq!(
        choices.iter().map(|(cat, _, _)| *cat).collect::<Vec<_>>(),
        [
            Category::Culture,
            Category::Gold,
            Category::Military,
            Category::Science,
            Category::Diplomacy
        ]
    );
    for (index, subweight, category) in [(2, 20, Category::Military), (4, 40, Category::Diplomacy)]
    {
        let mut s = original.clone();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.player_mut(ACTOR)
            .unwrap()
            .set_human_difficulty(Some(Difficulty::Prince));
        w.claim_plot_for_city(p.capital, HUT);
        let mut rng = (0..)
            .map(StockRng::from_seed)
            .find(|rng| {
                let mut roll = *rng;
                roll.below(4000) / 800 == index
            })
            .unwrap();
        *w.gameplay_rng() = rng;
        rng.below(4000);
        rng.below(subweight);
        crate::world::activate_annexed_plot(r, &mut w, HUT);
        crate::world::activate_annexed_plot(r, &mut w, HUT);
        assert_eq!(*w.gameplay_rng(), rng);
        assert!(!s.board().has_village(HUT));
        let after = s.players().get(ACTOR).unwrap();
        assert_eq!(after.village_history.count(category), 1);
        assert!(
            context
                .reports()
                .sites
                .as_slice()
                .iter()
                .any(|e| matches!(e,
                    crate::state::Report::VillageReward(v) if v.category == category
                    && v.trigger == crate::state::reports::VillageTrigger::City(p.capital)
                ))
        );
        assert_eq!(after.strategic_stock, p.strategic_stock);
        assert_eq!(
            after.envoys_available,
            p.envoys_available
                + if category == Category::Diplomacy {
                    1
                } else {
                    0
                }
        );
        assert_eq!(s.units().get(id).unwrap().xp, 0);
    }
}

#[test]
fn meteor_uses_best_researched_heavy_cavalry_without_oil_or_village_score() {
    let (r, ids) = stock_rules();
    let (mut s, unit) = setup(ids.scout, &[61]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let tank = r
        .units
        .iter()
        .find(|d| d.promotion_class == UnitClass::HeavyCavalry && d.resource_upkeep > 0)
        .unwrap();
    let mut p = w.player_mut(ACTOR).unwrap();
    let initial_score = p.ages.era_score;
    p.insert_tech(tank.prereq_tech.unwrap());
    p.set_human_difficulty(Some(Difficulty::Prince));
    w.place_meteor(HUT);
    w.move_unit(unit, HUT);
    let mut draw = *w.gameplay_rng();
    draw.below(800);
    draw.below(100);
    assert!(crate::world::activate_site(r, &mut w, HUT, Some(unit)));
    assert!(!crate::world::activate_site(r, &mut w, HUT, Some(unit)));
    assert_eq!(draw, *w.gameplay_rng());
    let player = w.state().players().get(ACTOR).unwrap();
    assert_eq!(player.village_history.count(Category::Meteor), 1);
    // The first Oil unit awards its own two points (player and world first).
    // The meteor site contributes no village moment.
    assert!(
        w.state()
            .history()
            .contains(&(ACTOR, crate::state::MomentKey::StrategicUnit(ids.oil)))
    );
    assert_eq!(player.ages.era_score, initial_score + 2);
    assert_eq!(w.state().units().get(unit).unwrap().xp, 5);
    let (id, _) = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == tank.kind)
        .unwrap();
    assert!(w.state().unit_grants(id).ignore_resource_maintenance);
    w.player_mut(ACTOR).unwrap().strategic_stock_mut()[ids.oil.index()] = 2;
    crate::economy::power::settle(r, &mut w, ACTOR);
    assert_eq!(
        w.state().players().get(ACTOR).unwrap().strategic_stock[ids.oil.index()],
        2
    );
}
#[test]
fn annexation_grants_meteor_cavalry_even_without_a_triggering_unit() {
    let (r, ids) = stock_rules();
    let (mut s, _) = setup(ids.scout, &[61]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = w.state().players().get(ACTOR).unwrap().cities[0];
    w.place_meteor(HUT);
    w.transfer_territory(city, HUT);
    crate::world::activate_annexed_plot(r, &mut w, HUT);
    assert!(!w.state().board().has_goody(HUT));
    assert!(
        w.state()
            .units()
            .iter()
            .any(|(_, u)| u.kind == ids.heavy_chariot && u.owner == ACTOR)
    );
}

#[test]
fn village_rewards_break_distance_ties_by_recycled_city_slot() {
    let (_, ids) = stock_rules();
    let (mut s, id) = setup(ids.warrior, &[102, 108]);
    let home = s.players().get(ACTOR).unwrap().cities[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.move_unit(id, HUT);
    w.transfer_city(home, MINOR);
    w.transfer_city(home, ACTOR);
    let s = w.state();
    assert_ne!(s.players().get(ACTOR).unwrap().cities[0], home);
    assert_eq!(nearest(s, s.units().get(id).unwrap()), home);
}

#[test]
fn village_checks_promotion_immediately_for_human_recon() {
    let (r, ids) = stock_rules();
    let (mut s, id) = setup(ids.scout, &[61]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(ACTOR)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Prince));
    w.edit_unit(id, |u| u.xp = 14);
    w.move_unit(id, HUT);
    assert!(enter(r, &mut w, HUT, id));
    assert!(w.state().promotion_notice(ACTOR).eq([id]));
}

#[test]
fn recon_grant_initializes_before_the_villages_discovery_experience() {
    let (r, ids) = stock_rules();
    let (mut s, id) = setup(ids.scout, &[61]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(ACTOR)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Deity));
    w.set_turn(12);
    w.move_unit(id, HUT);
    *w.gameplay_rng() = StockRng::from_seed(2);
    assert!(enter(r, &mut w, HUT, id));
    let scout = *s.players().get(ACTOR).unwrap().units.last().unwrap();
    assert_ne!(scout, id);
    assert!(s.units().get(scout).unwrap().movement.is_zero());
    assert_eq!(s.units().get(scout).unwrap().kind, ids.scout);
    assert_eq!(s.units().get(id).unwrap().xp, 5);
}
// Standard turn 5, events 7068..7072. Naming the lake uses the first
// draw. The next three choose Culture, Inspiration and the civic.
#[test]
fn lake_discovery_precedes_the_village_reward() {
    let (r, ids) = stock_rules();
    let (mut state, unit) = setup(ids.warrior, &[61]);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(5);
    let lake = PlotId::new(HUT.index() as u32 + 2);
    w.set_terrain(lake, Terrain::Coast, false);
    w.set_feature(lake, c6_rules::Feature::Lake);
    let mut labels = vec![0; 240];
    labels[lake.index()] = 1;
    w.set_territories(labels, vec![c6_rules::TerritoryClass::Lake]);
    crate::progression::research::initialize(r, &mut w);
    crate::progression::great_people::initialize(r, &mut w);
    *w.gameplay_rng() = StockRng::from_seed(938910306);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        ACTOR,
        Command::Movement(MovementOrder::MoveUnit { unit, to: HUT }),
    )
    .unwrap();
    assert_eq!(sim.state().rng().gameplay.call_count(), 4);
    assert!(
        sim.state()
            .players()
            .get(ACTOR)
            .unwrap()
            .civic_boosts
            .contains(ids.c_early_empire.index())
    );
}

// Standard seed 44, 142577. The warrior enters first, but the settler
// issues the order and sees one tile farther. Naming the sea first
// would change the reward from a recon unit to gold.
#[test]
fn village_reward_precedes_discovery_by_a_later_escort_member() {
    let (r, ids) = stock_rules();
    let (mut state, warrior) = setup(ids.warrior, &[61]);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(51);
    let settler = spawn_unit(r, &mut w, ACTOR, ids.settler, START, None);
    w.link_escort(warrior, settler);
    w.edit_unit(warrior, |u| u.hp = 72);
    w.player_mut(ACTOR)
        .unwrap()
        .village_history_mut()
        .record(Category::Culture);
    let sea = PlotId::new(HUT.index() as u32 + 3);
    w.set_terrain(sea, Terrain::Coast, false);
    let mut labels = vec![0; 240];
    labels[sea.index()] = 1;
    w.set_territories(labels, vec![c6_rules::TerritoryClass::Sea]);
    crate::progression::research::initialize(r, &mut w);
    crate::progression::great_people::initialize(r, &mut w);
    *w.gameplay_rng() = StockRng::from_seed(1094575141);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        ACTOR,
        Command::Movement(MovementOrder::MoveUnit {
            unit: settler,
            to: HUT,
        }),
    )
    .unwrap();
    let state = sim.state();
    assert!(
        state
            .units()
            .iter()
            .any(|(_, u)| u.owner == ACTOR && u.kind == ids.scout)
    );
    assert!(state.board().territory(sea).unwrap().name.is_some());
    assert_eq!(state.rng().gameplay.call_count(), 3);
}
