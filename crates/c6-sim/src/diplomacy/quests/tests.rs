use super::*;
use crate::state::{
    Board, ProductionItem, Religion,
    diplomacy::{Deal, Terms},
};
use crate::{economy, progression, world::spawn_unit};
use c6_core::{BeliefId, CityId, ReligionId};
use c6_core::{CivicKind, DistrictKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{Alliance, Era, GreatPersonClass, Terrain, stock_rules};

const A: PlayerId = PlayerId::new(0);
const B: PlayerId = PlayerId::new(1);
const M: PlayerId = PlayerId::new(2);
const HOME: PlotId = PlotId::new(103);
const CAPITAL: PlotId = PlotId::new(112);

fn setup(seed: u64) -> GameState {
    setup_with_content(seed, c6_rules::Content::INSTALLED)
}

fn setup_with_content(seed: u64, content: c6_rules::Content) -> GameState {
    let mut s = GameState::new(
        Board::new(20, 12, false, Terrain::Grassland),
        crate::GameSettings {
            seed,
            content,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for kind in [PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState] {
        w.add_player(String::new(), kind, c6_core::GovernmentKind::Chiefdom);
    }
    for (id, plot) in [(A, HOME), (B, PlotId::new(43)), (M, CAPITAL)] {
        let settler = spawn_unit(&mut w, id, UnitKind::Settler, plot, None);
        crate::lifecycle::apply_found_city(&mut w, id, settler, plot, String::new());
    }
    s
}

fn assign(w: &mut WorldMut<'_>, actor: PlayerId, objective: Quest) {
    w.set_met(actor, M);
    w.assign_quest(Assignment {
        actor,
        minor: M,
        objective,
    });
}

fn home(w: &WorldMut<'_>, actor: PlayerId) -> CityId {
    w.state().players().get(actor).unwrap().capital
}

#[test]
fn first_contact_in_slot_order_only_rewards_the_first_major_and_surveys_under_fog() {
    let mut s = setup(1);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // Two majors meet the same minor via a distant unit in one operation.
    spawn_unit(&mut w, M, UnitKind::Warrior, PlotId::new(63), None);
    crate::visibility::refresh_all(&mut w);
    let after = w.state().rng().gameplay;
    crate::visibility::refresh_all(&mut w);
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
}

#[test]
fn shared_capital_survey_meets_the_owner_without_stacking_on_existing_tokens() {
    let mut s = setup(1);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
    progression::boosts::met(&mut w, M, B);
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
    w.set_alive(B, false);
    progression::boosts::met(&mut w, A, M);
    assert_eq!(w.state().effective_envoys(A, M), 0);
}

#[test]
fn quest_draws_and_retention_follow_collection_order_and_survive_reload() {
    // Five types before the GP pool is initialized. Seed 45 selects a
    // district, and its second draw selects the first of the three.
    let mut s = setup(45);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    progression::boosts::met(&mut w, A, M);
    assert_eq!(w.state().rng().gameplay.call_count(), 2);
    let q = w.state().quest(A, M).unwrap();
    assert_eq!(q, Quest::ZoneDistrict(DistrictKind::HolySite));
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    refresh(&mut w);
    assert_eq!(w.state().quest(A, M), Some(q));
    assert_eq!(w.state().rng().gameplay.call_count(), 2);
    let city = home(&w, A);
    economy::construction::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::HolySite,
            plot: PlotId::new(104),
        },
    );
    assert_eq!(w.state().effective_envoys(A, M), 2);
    assert_eq!(w.state().quest(A, M), None);
    assert_eq!(w.state().quests().previous(A, M), None);
    w.cleanup_quests();
    assert_eq!(w.state().quests().previous(A, M), Some(q));
    refresh(&mut w);
    assert!(!matches!(
        w.state().quest(A, M),
        Some(Quest::ZoneDistrict(_)) | None
    ));
    w.set_war(A, M, true);
    refresh(&mut w);
    assert!(w.state().quest(A, M).is_none());
    w.set_war(A, M, false);
    assert!(w.state().quest(A, M).is_none());
}

// Windows Standard 46, 16914. Rome drew the fourth of four district
// targets and earned an envoy on completing the Government Plaza at 98245.
#[test]
fn mvemba_cannot_receive_a_holy_site_quest() {
    let mut s = setup(46);
    let mut runtime = crate::SimRuntime::setup();
    s.world_mut(&mut runtime)
        .set_leader(A, Some(c6_rules::Leader::Mvemba));
    let options = selection::candidates(&s, s.players().get(A).unwrap(), M);
    assert!(!options[4].contains(&Quest::ZoneDistrict(DistrictKind::HolySite)));
    assert!(options[4].contains(&Quest::ZoneDistrict(DistrictKind::Campus)));
}

#[test]
fn ancient_district_quests_use_the_installed_district_pool() {
    for vietnam_kublai_khan in [false, true] {
        let s = setup_with_content(
            46,
            c6_rules::Content {
                vietnam_kublai_khan,
                ..c6_rules::Content::NO_EXTRA_PACKS
            },
        );
        let r = s.rules();
        let mut choices = selection::candidates(&s, s.players().get(A).unwrap(), M);
        selection::order_targets(r, &mut choices[4]);
        let mut expected = vec![
            Quest::ZoneDistrict(DistrictKind::HolySite),
            Quest::ZoneDistrict(DistrictKind::Campus),
            Quest::ZoneDistrict(DistrictKind::Encampment),
            Quest::ZoneDistrict(DistrictKind::Government),
        ];
        if vietnam_kublai_khan {
            let preserve = r
                .available_districts()
                .find(|d| d.key == "preserve")
                .unwrap();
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
                r.available_buildings().any(|b| b.key == key),
                vietnam_kublai_khan
            );
        }
    }
}

#[test]
fn eligible_targets_use_prerequisite_eras_not_current_unlocks() {
    let mut s = setup(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    progression::great_people::initialize(&mut w);
    let pool = |s: &GameState| selection::candidates(s, s.players().get(A).unwrap(), M);
    let choices = pool(w.state());
    assert!(!choices[3].contains(&Quest::TrainUnit(UnitKind::Warrior)));
    assert!(choices[3].contains(&Quest::TrainUnit(UnitKind::Archer)));
    assert!(choices[4].contains(&Quest::ZoneDistrict(DistrictKind::Campus)));
    assert!(choices[5].contains(&Quest::Eureka(TechKind::Writing)));
    assert!(choices[6].contains(&Quest::Inspiration(CivicKind::Craftsmanship)));
    assert!(choices[7].contains(&Quest::Recruit(GreatPersonClass::Prophet)));
    assert!(!choices[7].contains(&Quest::Recruit(GreatPersonClass::Musician)));
    w.set_era(A, Era::Classical);
    let choices = pool(w.state());
    assert!(!choices[3].contains(&Quest::TrainUnit(UnitKind::Archer)));
    assert!(choices[4].contains(&Quest::ZoneDistrict(DistrictKind::Campus)));
    assert!(!choices[5].contains(&Quest::Eureka(TechKind::Writing)));
    assert!(!choices[6].contains(&Quest::Inspiration(CivicKind::Craftsmanship)));
}

#[test]
fn quest_rewards_on_unit_grant_boosts_and_great_person_join_do_not_spend_tokens() {
    let mut s = setup(1);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_envoys_available(A, 3);
    assign(&mut w, A, Quest::TrainUnit(UnitKind::Archer));
    let city = home(&w, A);
    economy::construction::complete_item(&mut w, city, ProductionItem::Unit(UnitKind::Archer));
    assert_eq!(w.state().effective_envoys(A, M), 1);
    assign(&mut w, A, Quest::Eureka(TechKind::Writing));
    progression::boost_tech(&mut w, A, TechKind::Writing);
    assert_eq!(w.state().effective_envoys(A, M), 2);
    assign(&mut w, A, Quest::Inspiration(CivicKind::Craftsmanship));
    progression::boost_civic(&mut w, A, CivicKind::Craftsmanship);
    assert_eq!(w.state().suzerain(M), Some(A));
    assign(&mut w, A, Quest::Recruit(GreatPersonClass::Prophet));
    assert!(progression::great_people::free_prophet(&mut w, A));
    assert_eq!(w.state().effective_envoys(A, M), 4);
    assert_eq!(w.state().players().get(A).unwrap().envoys_available, 3);
}

#[test]
fn trading_and_converting_the_capital_reward_only_the_qualifying_pair() {
    let mut s = setup(1);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assign(&mut w, A, Quest::SendTradeRoute);
    assign(&mut w, B, Quest::SendTradeRoute);
    w.set_trade_capacity(A, 1);
    let trader = spawn_unit(&mut w, A, UnitKind::Trader, HOME, None);
    let dest = home(&w, M);
    crate::visibility::survey_world(&mut w, A);
    let route = economy::trade::prepare_route(w.state(), A, trader, dest).unwrap();
    economy::trade::apply_establish_route(&mut w, route);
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
    let pool = selection::candidates(w.state(), w.state().players().get(A).unwrap(), M);
    assert_eq!(pool[0], [Quest::ConvertCapital(religion)]);
    assert!(pool[1].is_empty());
    assign(&mut w, A, Quest::ConvertCapital(religion));
    progression::religion::benefits::add_pressure(&mut w, dest, None, religion, 500 * 256);
    assert_eq!(w.state().effective_envoys(A, M), 2);
    assert_eq!(w.state().effective_envoys(B, M), 0);
}

#[test]
fn clearing_the_last_camp_completes_the_actors_quest_and_cancels_its_rivals() {
    let mut s = setup(1);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let target = PlotId::new(107);
    w.place_camp(PlotId::new(106), 1);
    assert!(!any_camp(w.state(), M));
    w.place_camp(target, 1);
    assert!(any_camp(w.state(), M));
    assign(&mut w, A, Quest::ClearCamp);
    assign(&mut w, B, Quest::ClearCamp);
    let unit = spawn_unit(&mut w, A, UnitKind::Warrior, target, None);
    assert!(crate::world::activate_site(&mut w, target, Some(unit)));
    assert_eq!(w.state().effective_envoys(A, M), 1);
    assert_eq!(w.state().effective_envoys(B, M), 0);
    assert!(w.state().quests().active().is_empty());
}

#[test]
fn finishing_unboosted_or_unlocking_an_upgrade_cancels_until_world_era_change() {
    let r = stock_rules();
    let mut s = setup(8);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assign(&mut w, A, Quest::Eureka(TechKind::Writing));
    assign(&mut w, B, Quest::Inspiration(CivicKind::Craftsmanship));
    progression::grant_technology(&mut w, A, TechKind::Writing);
    w.set_current_civic(B, Some(CivicKind::Craftsmanship));
    progression::credit_culture(&mut w, B, 50000);
    assert!(w.state().quests().active().is_empty());
    assign(&mut w, A, Quest::TrainUnit(UnitKind::Archer));
    let upgrade = r.unit(UnitKind::Archer).upgrade_to.unwrap();
    progression::grant_technology(&mut w, A, r.unit(upgrade).prereq_tech.unwrap());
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
    let mut s = setup(1);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assign(&mut w, A, Quest::SendTradeRoute);
    let eligible = |w: &WorldMut<'_>| {
        selection::candidates(w.state(), w.state().players().get(A).unwrap(), M)[1]
            .contains(&Quest::SendTradeRoute)
    };
    for (actor, start, recipient) in [(M, CAPITAL, A), (A, HOME, M)] {
        w.set_trade_capacity(actor, 1);
        crate::visibility::survey_world(&mut w, actor);
        let trader = spawn_unit(&mut w, actor, UnitKind::Trader, start, None);
        let route =
            economy::trade::prepare_route(w.state(), actor, trader, home(&w, recipient)).unwrap();
        economy::trade::apply_establish_route(&mut w, route);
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
    let mut s = setup(1);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let old = home(&w, A);
    // Both candidates are five hexes away. The earlier city wins.
    let first = PlotId::new(203);
    for plot in [first, PlotId::new(108)] {
        let settler = spawn_unit(&mut w, A, UnitKind::Settler, plot, None);
        crate::lifecycle::apply_found_city(&mut w, A, settler, plot, String::new());
    }
    let idle = spawn_unit(&mut w, A, UnitKind::Trader, HOME, None);
    w.set_unit_orders(idle, crate::state::UnitOrders::SLEEP);
    let other = spawn_unit(&mut w, A, UnitKind::Trader, PlotId::new(108), None);
    crate::lifecycle::ownership::transfer(&mut w, old, B, 100);
    let relocated = w.state().units().get(idle).unwrap();
    assert_eq!(relocated.plot, first);
    assert!(relocated.movement.is_zero());
    assert!(relocated.acted_this_turn);
    assert_eq!(relocated.orders, crate::state::UnitOrders::IDLE);
    assert_eq!(w.state().units().get(other).unwrap().plot, PlotId::new(108));
}

#[test]
fn viewing_contact_before_a_wonder_can_complete_astrology_in_the_same_footprint() {
    let r = stock_rules();
    for (contact, wonder, paid) in [(0, 1, true), (0, 0, true), (1, 0, false)] {
        // Seed 3 draws the fourth of five families. Astrology is the only
        // remaining Eureka. Seeing the wonder first removes that family.
        let mut s = setup(3);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        for d in &r.techs {
            if d.era == Era::Ancient && d.has_boost && d.kind != TechKind::Astrology {
                w.trigger_boost(A, c6_rules::boosts::Reward::Eureka(d.kind));
            }
        }
        let origin = PlotId::new(167);
        let ring = w.state().board().geometry().neighbors_raw(origin);
        spawn_unit(&mut w, A, UnitKind::Scout, origin, None);
        spawn_unit(&mut w, M, UnitKind::Warrior, ring[contact], None);
        w.set_natural_wonder(ring[wonder], c6_core::NaturalWonderKind::new(0));
        crate::visibility::refresh_player_mask(&mut w, c6_core::BitMask64::bit(A.index()));
        assert!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .tech_boosts
                .contains(TechKind::Astrology.index())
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
    let mut s = setup(1);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assign(&mut w, A, Quest::SendTradeRoute);
    w.set_trade_capacity(A, 1);
    let trader = spawn_unit(&mut w, A, UnitKind::Trader, HOME, None);
    crate::visibility::survey_world(&mut w, A);
    let route = economy::trade::prepare_route(w.state(), A, trader, home(&w, M)).unwrap();
    let mut context = crate::SimRuntime::setup();
    economy::trade::apply_establish_route(&mut s.world_mut(&mut context), route);
    assert_eq!(s.effective_envoys(A, M), 1);
}

#[test]
fn renaissance_train_unit_draw_places_hwacha_before_pike_and_shot() {
    let r = stock_rules();
    let mut s = setup(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    crate::traits::initialize(
        &mut w,
        A,
        r.leader(Some(c6_rules::Leader::Seondeok)).unwrap(),
    );
    w.set_era(A, Era::Renaissance);
    let mut options = selection::candidates(w.state(), w.state().players().get(A).unwrap(), M);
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
    let mut state = setup(1);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [wheat, iron] = [111, 113].map(PlotId::new);
    w.set_resource(wheat, ResourceKind::Wheat);
    w.set_resource(iron, ResourceKind::Iron);
    w.set_met(A, M);
    w.set_met(B, M);
    crate::visibility::reveal_capital(&mut w, A, CAPITAL);
    let resource = |s: &GameState, actor, plot: PlotId| {
        let p = s.players().get(actor).unwrap();
        assert!(p.discovered.contains(plot.index()));
        p.remembered[plot.index()].resource
    };
    assert!(resource(w.state(), A, wheat).is_none());
    assert!(resource(w.state(), A, iron).is_none());
    // A copied map refreshes a new tile, irrespective of the donor's
    // own resource report. Research refreshes just the unlocked type.
    crate::visibility::grant_map(&mut w, A, B);
    assert_eq!(resource(w.state(), B, wheat), ResourceKind::Wheat);
    assert!(resource(w.state(), B, iron).is_none());
    progression::grant_technology(&mut w, A, TechKind::BronzeWorking);
    assert_eq!(resource(w.state(), A, iron), ResourceKind::Iron);
    assert!(resource(w.state(), A, wheat).is_none());
    spawn_unit(&mut w, A, UnitKind::Warrior, PlotId::new(110), None);
    crate::visibility::refresh_all(&mut w);
    assert_eq!(resource(w.state(), A, wheat), ResourceKind::Wheat);
}

#[test]
fn fog_grant_hides_working_and_pillaged_roads_until_direct_sight() {
    use c6_core::RouteTier;
    let mut state = setup(1);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let damaged = PlotId::new(111);
    w.set_route(damaged, RouteTier::Railroad);
    w.set_route_pillaged(damaged, true);
    w.set_met(A, M);
    w.set_met(B, M);
    crate::visibility::reveal_capital(&mut w, A, CAPITAL);
    crate::visibility::grant_map(&mut w, A, B);
    for actor in [A, B] {
        let p = w.state().players().get(actor).unwrap();
        for plot in [CAPITAL, damaged] {
            assert!(p.discovered.contains(plot.index()));
            assert_eq!(p.remembered[plot.index()].route_tier(), RouteTier::None);
        }
    }
    spawn_unit(&mut w, A, UnitKind::Warrior, PlotId::new(110), None);
    crate::visibility::grant_map(&mut w, A, B);
    let memory = &w.state().players().get(B).unwrap().remembered;
    assert_eq!(memory[CAPITAL.index()].route, RouteTier::Ancient);
    assert_eq!(memory[damaged.index()].route, RouteTier::None);
    assert_eq!(memory[damaged.index()].pillaged_route, RouteTier::Railroad);
}

#[test]
fn revealing_the_capital_wonder_during_contact_precedes_the_first_contact_envoy() {
    for live in [false, true] {
        let mut s = setup(3);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_met(A, B);
        for d in &stock_rules().techs {
            if d.era == Era::Ancient && d.has_boost && d.kind != TechKind::Astrology {
                w.trigger_boost(A, c6_rules::boosts::Reward::Eureka(d.kind));
            }
        }
        // The survey hits the north border before the southern wonder. Meeting
        // the minor assigns Astrology and reveals its capital ring. Completing
        // the quest grants one envoy before the first-contact check, so the
        // minor skips its free envoy. A deferred reveal would grant both.
        w.set_natural_wonder(PlotId::new(132), c6_core::NaturalWonderKind::new(0));
        let mut runtime = crate::SimRuntime::live(&s);
        let mut w = s.world_mut(&mut runtime);
        if live {
            // The unit also sees the wonder in its own outer ring, after
            // placement on the northern border has triggered contact.
            spawn_unit(&mut w, A, UnitKind::Scout, PlotId::new(92), None);
            assert!(w.state().players().get(A).unwrap().visible.contains(132));
        } else {
            crate::visibility::survey_world(&mut w, A);
        }
        assert!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .tech_boosts
                .contains(TechKind::Astrology.index())
        );
        assert_eq!(w.state().effective_envoys(A, M), 1);
        assert!(w.state().quest(A, M).is_none());
    }
}

// Windows 52, 460458 and 55, 602632. The donor remembers the first
// minor's territory and currently sees the second minor's unit.
#[test]
fn shared_maps_introduce_fogged_borders_and_visible_units_in_plot_order() {
    let mut s = setup(3);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let other = w.add_player(
        String::new(),
        PlayerKind::CityState,
        c6_core::GovernmentKind::Chiefdom,
    );
    w.set_met(A, B);
    w.set_met(B, M);
    w.set_met(B, other);
    w.set_plot_discovered(B, CAPITAL, true);
    spawn_unit(&mut w, B, UnitKind::Scout, PlotId::new(215), None);
    spawn_unit(&mut w, other, UnitKind::Warrior, PlotId::new(216), None);
    let mut runtime = crate::SimRuntime::rebuild(&s);
    let mut w = s.world_mut(&mut runtime);
    w.change_shared_sight(B, A, true);
    crate::visibility::grant_map(&mut w, B, A);
    let clients: Vec<_> = w
        .state()
        .quests()
        .active()
        .iter()
        .filter(|q| q.actor == A)
        .map(|q| q.minor)
        .collect();
    assert_eq!(clients, [M, other]);
}
