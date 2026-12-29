use super::*;
use crate::{SimRuntime, economy, progression, world::spawn_unit};
use c6_core::{BeliefId, CityId, ReligionId};
use c6_rules::{Alliance, Era, GreatPersonClass, Terrain, stock_rules};
use c6_state::{
    Board, DeltaLog, Player, ProductionItem, Religion,
    diplomacy::{Deal, Terms},
};

const A: PlayerId = PlayerId::new(0);
const B: PlayerId = PlayerId::new(1);
const M: PlayerId = PlayerId::new(2);
const HOME: PlotId = PlotId::new(103);
const CAPITAL: PlotId = PlotId::new(112);

fn setup(seed: u64) -> GameState {
    let (r, ids) = stock_rules();
    let mut s = GameState::new(
        seed,
        1,
        500,
        Board::new(20, 12, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for kind in [PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState] {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            kind,
            240,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
    }
    for (id, plot) in [(A, HOME), (B, PlotId::new(43)), (M, CAPITAL)] {
        let settler = spawn_unit(r, &mut w, id, ids.settler, plot, None);
        crate::lifecycle::apply_found_city(r, ids, &mut w, id, settler, plot, String::new());
    }
    s
}

fn assign(w: &mut WorldMut<'_>, actor: PlayerId, objective: Quest) {
    w.set_met(actor, M);
    w.edit_quests(|log| {
        log.assign(Assignment {
            actor,
            minor: M,
            objective,
        })
    });
}

fn home(w: &WorldMut<'_>, actor: PlayerId) -> CityId {
    w.state().players().get(actor).unwrap().capital
}

#[test]
fn first_contact_in_slot_order_only_rewards_the_first_major_and_surveys_under_fog() {
    let (r, ids) = stock_rules();
    let mut s = setup(1);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    // Two majors meet the same minor via a distant unit in one publication.
    spawn_unit(r, &mut w, M, ids.warrior, PlotId::new(63), None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    let after = w.state().rng().gameplay;
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    assert_eq!(after, w.state().rng().gameplay);
    assert_eq!(w.state().effective_envoys(A, M), 1);
    assert_eq!(w.state().effective_envoys(B, M), 0);
    for actor in [A, B] {
        assert!(w.state().quest(actor, M).is_some());
        let p = w.state().players().get(actor).unwrap();
        for plot in w.state().board().geometry().neighborhood(CAPITAL, 1) {
            assert!(p.discovered.contains(plot.index()));
            assert!(!p.visible.contains(plot.index()));
            assert_eq!(p.remembered[plot.index()].owner_slot, M.index() as u8);
        }
        assert!(!p.discovered.contains(114));
    }
    rt.verify_matches_rebuild(w.state()).unwrap();
    rt.verify_navigation(r, w.state()).unwrap();
}

#[test]
fn shared_capital_survey_meets_the_owner_without_stacking_on_existing_tokens() {
    let (r, _) = stock_rules();
    let mut s = setup(1);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_met(A, B);
    w.add_deal(Deal {
        from: A,
        to: B,
        active: true,
        expires: 30,
        terms: Terms {
            alliance: Some(Alliance::Military),
            ..Default::default()
        },
    });
    w.set_alliance_points(A, B, 320);
    w.add_envoys(B, M, 1);
    progression::boosts::met(r, &mut w, M, B);
    assert_eq!(w.state().effective_envoys(B, M), 1);
    assert!(w.state().diplomacy().has_met(A, M));
    assert!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .discovered
            .contains(CAPITAL.index())
    );
    assert!(w.state().quest(A, M).is_some());
    w.player_mut(B).unwrap().set_alive(false);
    progression::boosts::met(r, &mut w, A, M);
    assert_eq!(w.state().effective_envoys(A, M), 0);
}

#[test]
fn quest_draws_and_retention_follow_collection_order_and_survive_reload() {
    let (r, ids) = stock_rules();
    // Five types before the GP pool is initialized. Seed 45 selects a
    // district, and its second draw selects the first of the three.
    let mut s = setup(45);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    progression::boosts::met(r, &mut w, A, M);
    assert_eq!(w.state().rng().gameplay.call_count(), 2);
    let q = w.state().quest(A, M).unwrap();
    assert_eq!(q, Quest::ZoneDistrict(ids.holy_site));
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut log);
    refresh(r, &mut w);
    assert_eq!(w.state().quest(A, M), Some(q));
    assert_eq!(w.state().rng().gameplay.call_count(), 2);
    let city = home(&w, A);
    let rt = SimRuntime::rebuild(w.state());
    economy::construction::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind: ids.holy_site,
            plot: PlotId::new(104),
        },
    );
    assert_eq!(w.state().effective_envoys(A, M), 2);
    assert_eq!(w.state().quest(A, M), None);
    assert_eq!(w.state().quests().previous(A, M), None);
    w.edit_quests(|q| q.cleanup());
    assert_eq!(w.state().quests().previous(A, M), Some(q));
    refresh(r, &mut w);
    assert!(!matches!(
        w.state().quest(A, M),
        Some(Quest::ZoneDistrict(_)) | None
    ));
    w.set_war(A, M, true);
    refresh(r, &mut w);
    assert!(w.state().quest(A, M).is_none());
    w.set_war(A, M, false);
    assert!(w.state().quest(A, M).is_none());
}

// Windows Standard 46, 16914. Rome drew the fourth of four district
// targets and earned an envoy on completing the Government Plaza at 98245.
#[test]
fn ancient_district_quests_use_the_installed_district_pool() {
    let s = setup(46);
    for vietnam_kublai_khan in [false, true] {
        let (r, ids) = c6_rules::catalog::build_stock_rules_with_content(c6_rules::Content {
            vietnam_kublai_khan,
            ..Default::default()
        });
        let mut choices = selection::candidates(&r, &s, s.players().get(A).unwrap(), M);
        selection::order_targets(&r, &mut choices[4]);
        let mut expected = vec![
            Quest::ZoneDistrict(ids.holy_site),
            Quest::ZoneDistrict(ids.campus),
            Quest::ZoneDistrict(ids.encampment),
            Quest::ZoneDistrict(ids.government_plaza),
        ];
        if vietnam_kublai_khan {
            let preserve = r.districts.iter().find(|d| d.key == "preserve").unwrap();
            expected.push(Quest::ZoneDistrict(preserve.kind));
        }
        assert_eq!(choices[4], expected);
        let renaissance = &r.starts[Era::Renaissance as usize];
        assert_eq!(
            renaissance
                .buildings
                .iter()
                .any(|&k| r.building(k).key == "grove"),
            vietnam_kublai_khan
        );
        for key in ["grove", "sanctuary"] {
            assert_eq!(
                r.buildings.iter().any(|b| b.key == key),
                vietnam_kublai_khan
            );
        }
    }
}

#[test]
fn eligible_targets_use_prerequisite_eras_not_current_unlocks() {
    let (r, ids) = stock_rules();
    let mut s = setup(0);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    progression::great_people::initialize(r, &mut w);
    let pool = |s: &GameState| selection::candidates(r, s, s.players().get(A).unwrap(), M);
    let choices = pool(w.state());
    assert!(!choices[3].contains(&Quest::TrainUnit(ids.warrior)));
    assert!(choices[3].contains(&Quest::TrainUnit(ids.archer)));
    assert!(choices[4].contains(&Quest::ZoneDistrict(ids.campus)));
    assert!(choices[5].contains(&Quest::Eureka(ids.writing)));
    assert!(choices[6].contains(&Quest::Inspiration(ids.c_craftsmanship)));
    assert!(choices[7].contains(&Quest::Recruit(GreatPersonClass::Prophet)));
    assert!(!choices[7].contains(&Quest::Recruit(GreatPersonClass::Musician)));
    w.player_mut(A).unwrap().set_era(Era::Classical);
    let choices = pool(w.state());
    assert!(!choices[3].contains(&Quest::TrainUnit(ids.archer)));
    assert!(choices[4].contains(&Quest::ZoneDistrict(ids.campus)));
    assert!(!choices[5].contains(&Quest::Eureka(ids.writing)));
    assert!(!choices[6].contains(&Quest::Inspiration(ids.c_craftsmanship)));
}

#[test]
fn quest_rewards_on_unit_grant_boosts_and_great_person_join_do_not_spend_tokens() {
    let (r, ids) = stock_rules();
    let mut s = setup(1);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(A).unwrap().set_envoys_available(3);
    assign(&mut w, A, Quest::TrainUnit(ids.archer));
    let city = home(&w, A);
    let rt = SimRuntime::rebuild(w.state());
    economy::construction::complete_item(r, &mut w, &rt, city, ProductionItem::Unit(ids.archer));
    assert_eq!(w.state().effective_envoys(A, M), 1);
    assign(&mut w, A, Quest::Eureka(ids.writing));
    progression::boost_tech(r, &mut w, A, ids.writing);
    assert_eq!(w.state().effective_envoys(A, M), 2);
    assign(&mut w, A, Quest::Inspiration(ids.c_craftsmanship));
    progression::boost_civic(r, &mut w, A, ids.c_craftsmanship);
    assert_eq!(w.state().suzerain(M), Some(A));
    assign(&mut w, A, Quest::Recruit(GreatPersonClass::Prophet));
    assert!(progression::great_people::free_prophet(r, &mut w, A));
    assert_eq!(w.state().effective_envoys(A, M), 4);
    assert_eq!(w.state().players().get(A).unwrap().envoys_available, 3);
}

#[test]
fn trading_and_converting_the_capital_reward_only_the_qualifying_pair() {
    let (r, ids) = stock_rules();
    let mut s = setup(1);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    assign(&mut w, A, Quest::SendTradeRoute);
    assign(&mut w, B, Quest::SendTradeRoute);
    w.player_mut(A).unwrap().set_trade_capacity(1);
    let trader = spawn_unit(r, &mut w, A, ids.trader, HOME, None);
    let dest = home(&w, M);
    crate::visibility::survey_world(r, &mut w, A);
    let route = economy::trade::prepare_route(r, w.state(), A, trader, dest).unwrap();
    economy::trade::apply_establish_route(r, ids, &mut w, route);
    assert_eq!(w.state().effective_envoys(A, M), 1);
    assert_eq!(w.state().quest(B, M), Some(Quest::SendTradeRoute));
    let religion = w.register_religion(Religion {
        id: ReligionId::NONE,
        founder: A,
        holy_city: home(&w, A),
        founder_belief: BeliefId::NONE,
        follower_belief: BeliefId::NONE,
        worship: None,
        enhancer: None,
    });
    let pool = selection::candidates(r, w.state(), w.state().players().get(A).unwrap(), M);
    assert_eq!(pool[0], [Quest::ConvertCapital(religion)]);
    assert!(pool[1].is_empty());
    assign(&mut w, A, Quest::ConvertCapital(religion));
    progression::religion::benefits::change(r, &mut w, dest, |c| {
        c.add_religion_pressure(religion, 500)
    });
    assert_eq!(w.state().effective_envoys(A, M), 2);
    assert_eq!(w.state().effective_envoys(B, M), 0);
}

#[test]
fn clearing_the_last_camp_completes_the_actors_quest_and_cancels_its_rivals() {
    let (r, ids) = stock_rules();
    let mut s = setup(1);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let target = PlotId::new(107);
    w.place_camp(PlotId::new(106), 1);
    assert!(!any_camp(w.state(), M));
    w.place_camp(target, 1);
    assert!(any_camp(w.state(), M));
    assign(&mut w, A, Quest::ClearCamp);
    assign(&mut w, B, Quest::ClearCamp);
    let unit = spawn_unit(r, &mut w, A, ids.warrior, target, None);
    assert!(crate::world::activate_site(r, &mut w, target, Some(unit)));
    assert_eq!(w.state().effective_envoys(A, M), 1);
    assert_eq!(w.state().effective_envoys(B, M), 0);
    assert!(w.state().quests().active().is_empty());
}

#[test]
fn finishing_unboosted_or_unlocking_an_upgrade_cancels_until_world_era_change() {
    let (r, ids) = stock_rules();
    let mut s = setup(8);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    assign(&mut w, A, Quest::Eureka(ids.writing));
    assign(&mut w, B, Quest::Inspiration(ids.c_craftsmanship));
    progression::grant_technology(r, &mut w, A, ids.writing);
    w.player_mut(B)
        .unwrap()
        .set_current_civic(Some(ids.c_craftsmanship));
    progression::credit_culture(r, &mut w, B, 50000);
    assert!(w.state().quests().active().is_empty());
    assign(&mut w, A, Quest::TrainUnit(ids.archer));
    let upgrade = r.unit(ids.archer).upgrade_to.unwrap();
    progression::grant_technology(r, &mut w, A, r.unit(upgrade).prereq_tech.unwrap());
    assert!(w.state().quests().active().is_empty());
    assert!(!w.state().quests().needs_cleanup());
    assert_eq!(w.state().effective_envoys(A, M), 0);
    progression::ages::advance(&mut w, Era::Classical);
    assert!(w.state().quest(A, M).is_some());
    assert!(w.state().quest(B, M).is_some());
    let rng = w.state().rng().gameplay;
    progression::ages::advance(&mut w, Era::Medieval);
    assert_eq!(w.state().rng().gameplay, rng);
}

#[test]
fn inbound_trade_does_not_fulfil_or_block_a_send_quest_and_cancellation_restores_eligibility() {
    let (r, ids) = stock_rules();
    let mut s = setup(1);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    assign(&mut w, A, Quest::SendTradeRoute);
    let eligible = |w: &WorldMut<'_>| {
        selection::candidates(r, w.state(), w.state().players().get(A).unwrap(), M)[1]
            .contains(&Quest::SendTradeRoute)
    };
    for (actor, start, recipient) in [(M, CAPITAL, A), (A, HOME, M)] {
        w.player_mut(actor).unwrap().set_trade_capacity(1);
        crate::visibility::survey_world(r, &mut w, actor);
        let trader = spawn_unit(r, &mut w, actor, ids.trader, start, None);
        let route = economy::trade::prepare_route(r, w.state(), actor, trader, home(&w, recipient))
            .unwrap();
        economy::trade::apply_establish_route(r, ids, &mut w, route);
        assert_eq!(eligible(&w), actor == M);
        assert_eq!(
            w.state().effective_envoys(A, M),
            if actor == M { 0 } else { 1 }
        );
    }
    economy::trade::cancel_routes_between(&mut w, A, M);
    assert!(eligible(&w));
    assert_eq!(w.state().effective_envoys(A, M), 1);
    assert_eq!(w.state().quest(A, M), None);
}

#[test]
fn transferring_a_trade_center_rehomes_idle_traders_in_city_order() {
    let (r, ids) = stock_rules();
    let mut s = setup(1);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let old = home(&w, A);
    // Both candidates are five hexes away. The earlier city wins.
    let first = PlotId::new(203);
    for plot in [first, PlotId::new(108)] {
        let settler = spawn_unit(r, &mut w, A, ids.settler, plot, None);
        crate::lifecycle::apply_found_city(r, ids, &mut w, A, settler, plot, String::new());
    }
    let idle = spawn_unit(r, &mut w, A, ids.trader, HOME, None);
    w.edit_unit(idle, |u| u.standing_order = c6_state::StandingOrder::Sleep);
    let other = spawn_unit(r, &mut w, A, ids.trader, PlotId::new(108), None);
    crate::lifecycle::ownership::transfer(r, &mut w, old, B, 100);
    let relocated = w.state().units().get(idle).unwrap();
    assert_eq!(relocated.plot, first);
    assert!(relocated.movement.is_zero());
    assert!(relocated.acted_this_turn);
    assert_eq!(relocated.standing_order, c6_state::StandingOrder::None);
    assert_eq!(w.state().units().get(other).unwrap().plot, PlotId::new(108));
}

#[test]
fn viewing_contact_before_a_wonder_can_complete_astrology_in_the_same_footprint() {
    let (r, ids) = stock_rules();
    for (contact, wonder, paid) in [(0, 1, true), (0, 0, true), (1, 0, false)] {
        // Seed 3 draws the fourth of five families. Astrology is the only
        // remaining Eureka. Seeing the wonder first removes that family.
        let mut s = setup(3);
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        for d in &r.techs {
            if d.era == Era::Ancient && d.has_boost && d.kind != ids.astrology {
                w.player_mut(A)
                    .unwrap()
                    .trigger_boost(c6_rules::boosts::Reward::Eureka(d.kind));
            }
        }
        let origin = PlotId::new(167);
        let ring = w.state().board().geometry().neighbors_raw(origin);
        spawn_unit(r, &mut w, A, ids.scout, origin, None);
        spawn_unit(r, &mut w, M, ids.warrior, ring[contact], None);
        w.set_natural_wonder(ring[wonder], c6_core::NaturalWonderKind::new(0));
        let mut rt = SimRuntime::rebuild(w.state());
        crate::visibility::refresh_player_mask(
            r,
            &mut w,
            &mut rt,
            c6_core::BitMask64::bit(A.index()),
        );
        assert!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .tech_boosts
                .contains(ids.astrology.index())
        );
        // The second envoy also draws the next border plot.
        assert_eq!(w.state().rng().gameplay.call_count(), 2 + u32::from(paid));
        assert_eq!(w.state().effective_envoys(A, M), if paid { 2 } else { 1 });
        assert_eq!(w.state().quest(A, M).is_none(), paid);
        assert_eq!(w.state().quests().needs_cleanup(), paid);
    }
}

#[test]
fn trade_quest_rewards_precede_the_new_routes_currency_eureka() {
    use c6_state::Delta;
    let (r, ids) = stock_rules();
    let mut s = setup(1);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    assign(&mut w, A, Quest::SendTradeRoute);
    w.player_mut(A).unwrap().set_trade_capacity(1);
    let trader = spawn_unit(r, &mut w, A, ids.trader, HOME, None);
    crate::visibility::survey_world(r, &mut w, A);
    let route = economy::trade::prepare_route(r, w.state(), A, trader, home(&w, M)).unwrap();
    let mut log = DeltaLog::new();
    economy::trade::apply_establish_route(r, ids, &mut s.world_mut(&mut log), route);
    let index = |check: &dyn Fn(&Delta) -> bool| log.entries().iter().position(check).unwrap();
    let envoy = index(&|d| matches!(d, Delta::DiplomacyChanged {a,b} if (*a,*b) == (A,M)));
    let boost = index(
        &|d| matches!(d, Delta::ResearchBoosted {player,reward:c6_rules::boosts::Reward::Eureka(t),..} if *player == A && *t == ids.currency),
    );
    assert!(envoy < boost);
    assert_eq!(s.effective_envoys(A, M), 1);
}
mod projection;

#[test]
fn renaissance_train_unit_draw_places_hwacha_before_pike_and_shot() {
    let (r, _) = stock_rules();
    let mut s = setup(0);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    crate::traits::initialize(
        r,
        &mut w,
        A,
        r.leader(Some(c6_rules::Leader::Seondeok)).unwrap(),
    );
    w.player_mut(A).unwrap().set_era(Era::Renaissance);
    let mut options = selection::candidates(r, w.state(), w.state().players().get(A).unwrap(), M);
    let units = &mut options[3];
    selection::order_targets(r, units);
    let keys: Vec<_> = units
        .iter()
        .map(|q| {
            let Quest::TrainUnit(k) = q else { panic!() };
            r.unit(*k).key.as_str()
        })
        .collect();
    assert!(
        keys.ends_with(&["korean_hwacha", "pike_and_shot"]),
        "{keys:?}"
    );
}

#[test]
fn capital_survey_keeps_resources_hidden_until_map_exchange_sight_or_research() {
    let (r, ids) = stock_rules();
    let mut state = setup(1);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let [wheat, iron] = [111, 113].map(PlotId::new);
    w.set_resource(wheat, ids.wheat);
    w.set_resource(iron, ids.iron);
    w.set_met(A, M);
    w.set_met(B, M);
    crate::visibility::reveal_capital(r, &mut w, A, CAPITAL);
    let resource = |s: &GameState, actor, plot: PlotId| {
        let p = s.players().get(actor).unwrap();
        assert!(p.discovered.contains(plot.index()));
        p.remembered[plot.index()].resource
    };
    assert!(resource(w.state(), A, wheat).is_none());
    assert!(resource(w.state(), A, iron).is_none());
    // A copied map refreshes a new tile, irrespective of the donor's
    // own resource report. Research refreshes just the unlocked type.
    crate::visibility::grant_map(r, &mut w, A, B);
    assert_eq!(resource(w.state(), B, wheat), ids.wheat);
    assert!(resource(w.state(), B, iron).is_none());
    progression::grant_technology(r, &mut w, A, ids.bronze_working);
    assert_eq!(resource(w.state(), A, iron), ids.iron);
    assert!(resource(w.state(), A, wheat).is_none());
    spawn_unit(r, &mut w, A, ids.warrior, PlotId::new(110), None);
    let mut rt = SimRuntime::rebuild(w.state());
    crate::visibility::refresh_all(r, &mut w, &mut rt);
    assert_eq!(resource(w.state(), A, wheat), ids.wheat);
    rt.verify_matches_rebuild(w.state()).unwrap();
    rt.verify_navigation(r, w.state()).unwrap();
}

#[test]
fn fog_grant_hides_working_and_pillaged_roads_until_direct_sight() {
    use c6_core::RouteTier;
    let (r, ids) = stock_rules();
    let mut state = setup(1);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let damaged = PlotId::new(111);
    w.set_route(damaged, RouteTier::Railroad);
    w.set_route_pillaged(damaged, true);
    w.set_met(A, M);
    w.set_met(B, M);
    crate::visibility::reveal_capital(r, &mut w, A, CAPITAL);
    crate::visibility::grant_map(r, &mut w, A, B);
    for actor in [A, B] {
        let p = w.state().players().get(actor).unwrap();
        for plot in [CAPITAL, damaged] {
            assert!(p.discovered.contains(plot.index()));
            assert_eq!(p.remembered[plot.index()].route_tier(), RouteTier::None);
        }
    }
    spawn_unit(r, &mut w, A, ids.warrior, PlotId::new(110), None);
    crate::visibility::grant_map(r, &mut w, A, B);
    let memory = &w.state().players().get(B).unwrap().remembered;
    assert_eq!(memory[CAPITAL.index()].route, RouteTier::Ancient);
    assert_eq!(memory[damaged.index()].route, RouteTier::None);
    assert_eq!(memory[damaged.index()].pillaged_route, RouteTier::Railroad);
}
