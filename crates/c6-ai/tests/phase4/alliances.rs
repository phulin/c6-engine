use super::*;
use c6_core::{TechKind, UnitKind};
use c6_rules::{Alliance, Channel, Leader, TargetKind};
use c6_sim::state::{
    ProductionItem, TradeRoute,
    diplomacy::{Deal, Terms},
};
use c6_sim::{
    diplomacy::{
        self, alliances,
        deals::{self, Order::*},
    },
    modifiers::{self, EvalContext},
};

fn terms(kind: Alliance) -> Terms {
    Terms {
        alliance: Some(kind),
        ..Default::default()
    }
}
fn pair(w: &mut WorldMut<'_>, kind: Alliance, points: i32) -> (CityId, CityId) {
    let a = found(w, A, 3);
    let b = found(w, B, 12);
    w.set_met(A, B);
    w.add_deal(Deal {
        from: A,
        to: B,
        terms: terms(kind),
        active: true,
        expires: 31,
    });
    w.set_alliance_points(A, B, points);
    (a, b)
}
fn resume(sim: &Simulator, turn: u32, actor: PlayerId) -> Simulator {
    let mut s: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(turn);
    w.set_active_player(actor);
    Simulator::from_snapshot(s).with_runtime_verification(true)
}
fn route(w: &mut WorldMut<'_>, origin: CityId, destination: CityId) {
    w.add_trade_route(TradeRoute {
        owner: w.state().cities().get(origin).unwrap().owner,
        origin,
        destination,
        turns_remaining: 10,
        started_turn: 1,
        path: vec![],
        trader_unit: UnitId::NONE,
    });
}

#[test]
fn alliance_promotion_and_expiry_rebuild_sight_on_round_boundary() {
    let (mut sim, _) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            pair(w, Alliance::Military, 316);
            found(w, C, 20);
            w.set_active_player(C);
        },
    );
    let visible = |s: &Simulator| {
        PlayerView::from_simulator(s, A)
            .unwrap()
            .is_visible(plot(12))
    };
    assert!(!visible(&sim));
    sim.execute(C, Command::EndTurn).unwrap();
    assert!(visible(&sim));
    for id in [A, B] {
        assert!(
            sim.state()
                .players()
                .get(id)
                .unwrap()
                .tech_boosts
                .contains(TechKind::Chemistry.index())
        );
    }
    let rel = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .relation(B)
        .unwrap();
    assert_eq!(
        (
            rel.alliance_points,
            rel.alliance_level(sim.state().game_speed())
        ),
        (320, 2)
    );
    let mut sim = resume(&sim, 31, C);
    sim.execute(C, Command::EndTurn).unwrap();
    assert!(!visible(&sim));
    let rel = sim.state().diplomacy().get(B, A);
    assert_eq!(
        (
            rel.alliance_points,
            rel.alliance_level(sim.state().game_speed())
        ),
        (324, 0)
    );
    assert!(!rel.friendship && !rel.open_borders);
    let mut sim = resume(&sim, 32, C);
    sim.execute(C, Command::EndTurn).unwrap();
    assert_eq!(sim.state().diplomacy().get(A, B).alliance_points, 324);
}

#[test]
fn alliance_routes_count_once_per_direction_and_add_both_players_modifiers() {
    let rules = stock_rules();
    scenario(&[PlayerKind::Major; 3], |w| {
        let (a, b) = pair(w, Alliance::Cultural, 0);
        let points = |w: &WorldMut<'_>| alliances::points_per_turn(rules, w.state(), A, B);
        assert_eq!(points(w), 4);
        route(w, a, b);
        route(w, a, b);
        assert_eq!(points(w), 5);
        route(w, b, a);
        w.player_mut(A).unwrap().leader = Some(Leader::Cleopatra);
        w.player_mut(B).unwrap().leader = Some(Leader::Gilgamesh);
        assert_eq!(points(w), 8);
        w.set_war(A, C, true);
        assert_eq!(points(w), 8);
        w.set_war(B, C, true);
        assert_eq!(points(w), 10);
        let card = rules
            .policies
            .iter()
            .find(|p| p.key == "wisselbanken")
            .unwrap()
            .kind;
        for id in [A, B] {
            w.player_mut(id).unwrap().active_policies_mut().push(card);
        }
        assert_eq!(points(w), 12);
        deals::settle(w);
        assert_eq!(w.state().diplomacy().get(B, A).alliance_points, 12);
    });
}

#[test]
fn alliance_renewal_requires_consent_and_restarts_the_research_timer() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        pair(w, Alliance::Research, 956);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Sailing.index());
        w.player_mut(B)
            .unwrap()
            .techs
            .insert(TechKind::Writing.index());
    });
    let offer = |k| {
        Command::Deal(Offer {
            to: B,
            terms: terms(k),
        })
    };
    let mut sim = resume(&sim, 25, A);
    assert!(sim.execute(A, offer(Alliance::Research)).is_err());
    let mut sim = resume(&sim, 26, A);
    assert!(sim.execute(A, offer(Alliance::Military)).is_err());
    sim.execute(A, offer(Alliance::Research)).unwrap();
    assert_eq!(sim.state().diplomacy().deals()[0].expires, 31);
    let mut sim = resume(&sim, 26, B);
    sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
    assert_eq!(sim.state().diplomacy().deals().len(), 1);
    assert_eq!(sim.state().diplomacy().deals()[0].expires, 56);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for turn in 27..=56 {
        w.set_turn(turn);
        deals::settle(&mut w);
        assert_eq!(
            w.state()
                .diplomacy()
                .get(A, B)
                .alliance_level(w.state().game_speed()),
            3
        );
        for (id, tech) in [(A, TechKind::Writing), (B, TechKind::Sailing)] {
            assert_eq!(
                w.state()
                    .players()
                    .get(id)
                    .unwrap()
                    .tech_boosts
                    .contains(tech.index()),
                turn == 56
            );
        }
    }
    assert_eq!(w.state().diplomacy().get(A, B).alliance_points, 1076);
}

#[test]
fn alliance_military_production_requires_a_major_war_and_promotions_require_level_three() {
    let rules = stock_rules();
    scenario(&[PlayerKind::Major; 3], |w| {
        let (a, _) = pair(w, Alliance::Military, 320);
        let mut ctx = EvalContext::for_city(A, a);
        ctx.unit.target = Some(UnitKind::Warrior);
        let bonus = |w: &WorldMut<'_>, ctx: &EvalContext| {
            modifiers::sum_i32(
                rules,
                w.state(),
                TargetKind::City,
                Channel::UnitProductionPercent,
                ctx,
            )
        };
        assert_eq!(bonus(w, &ctx), 0);
        w.set_war(B, C, true);
        assert_eq!(bonus(w, &ctx), 15);
        ctx.unit.target = Some(UnitKind::Builder);
        assert_eq!(bonus(w, &ctx), 0);
        for points in [959, 960] {
            w.set_alliance_points(A, B, points);
            economy::construction::complete_item(w, a, ProductionItem::Unit(UnitKind::Warrior));
            let id = *w.state().players().get(A).unwrap().units.last().unwrap();
            assert_eq!(
                w.state().units().get(id).unwrap().can_promote(),
                points == 960
            );
        }
    });
}

#[test]
fn alliance_economic_influence_uses_ally_suzerainties_and_favor_uses_level() {
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            w.set_met(A, C);
            w.set_met(B, C);
            pair(w, Alliance::Economic, 319);
            found(w, C, 20);
            w.add_envoys(B, C, 3);
            let settle = |w: &mut WorldMut<'_>| {
                let p = w.state().players().get(A).unwrap();
                let (i, f) = (p.influence_points, p.diplomatic_favor);
                diplomacy::settle_influence(w, A);
                let p = w.state().players().get(A).unwrap();
                (p.influence_points - i, p.diplomatic_favor - f)
            };
            let (i, f) = settle(w);
            w.set_alliance_points(A, B, 320);
            assert_eq!(settle(w), (i + 100, f + 1));
            assert!(!w.state().receives_suzerain_bonus(A, C));
            w.set_alliance_points(A, B, 960);
            assert_eq!(settle(w), (i + 100, f + 2));
            assert_eq!(w.state().suzerain(C), Some(B));
            assert!(w.state().receives_suzerain_bonus(A, C));
        },
    );
}

#[test]
fn alliance_cultural_points_require_an_outgoing_route_and_poundmaker_shares_sight() {
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        let (a, b) = pair(w, Alliance::Cultural, 320);
        w.player_mut(B).unwrap().leader = Some(Leader::Poundmaker);
        route(w, a, b);
        let bonus = |actor, city| {
            modifiers::sum_i32(
                stock_rules(),
                w.state(),
                TargetKind::Player,
                Channel::GreatPersonPointsFlat,
                &EvalContext::for_city(actor, city),
            )
        };
        assert_eq!(bonus(A, a), 1);
        assert_eq!(bonus(B, b), 0);
    });
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(12))
    );
    assert!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .is_visible(plot(3))
    );
}

#[test]
fn alliance_science_requires_same_or_already_known_research() {
    let rules = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        pair(w, Alliance::Research, 960);
        let extra = |w: &WorldMut<'_>, id| {
            modifiers::sum_yields(
                rules,
                w.state(),
                TargetKind::Player,
                Channel::LocalYieldPercent,
                &EvalContext::for_player(id),
            )
            .science
        };
        w.player_mut(A)
            .unwrap()
            .set_current_tech(Some(TechKind::Writing));
        w.player_mut(B)
            .unwrap()
            .set_current_tech(Some(TechKind::Writing));
        assert_eq!(extra(w, A), 10);
        w.player_mut(B)
            .unwrap()
            .set_current_tech(Some(TechKind::Sailing));
        assert_eq!(extra(w, A), 0);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Sailing.index());
        assert_eq!(extra(w, A), 10);
        assert_eq!(extra(w, B), 10);
    });
}

#[test]
fn democracy_and_its_legacy_supply_both_trade_endpoints_and_quarter_points() {
    use c6_core::Yields;
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let (a, b) = pair(w, Alliance::Cultural, 0);
        route(w, a, b);
        let read = |w: &WorldMut<'_>| {
            [a, b].map(|id| economy::trade::city_trade_route_yields(r, w.state(), id))
        };
        let before = read(w);
        let base = alliances::points_per_turn(r, w.state(), A, B);
        let democracy = r
            .governments
            .iter()
            .find(|g| g.key == "democracy")
            .unwrap()
            .kind;
        let legacy = r
            .policies
            .iter()
            .find(|p| p.restriction == c6_rules::PolicyRestriction::Legacy(democracy))
            .unwrap()
            .kind;
        w.player_mut(A).unwrap().set_government(democracy);
        for use_card in [false, true] {
            if use_card {
                let p = w.player_mut(A).unwrap();
                p.set_government(c6_core::GovernmentKind::Chiefdom);
                p.government_legacies.insert(democracy.index());
                p.active_policies_mut().push(legacy);
            }
            assert_eq!(alliances::points_per_turn(r, w.state(), A, B), base + 1);
            assert_eq!(read(w), before.map(|y| y + Yields::whole(4, 4, 0, 0, 0, 0)));
        }
    });
}
