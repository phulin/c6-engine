//! The levy and cancellation pairs are checked in observations_226.py.
//! Token balances, Warrior, treasury and survivor are controlled inputs.
use super::*;
use crate::{
    diplomacy::{apply_send_envoy, levy},
    economy::trade,
    world::spawn_unit,
};
use c6_core::UnitKind;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_five_levy_interruptions() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mali = PlayerId::new(0);
    for (start, end, site, host, incumbent, challenger, award, renewal) in [
        (60, 63, 2163, 18, 5, 7, 2, Some(73)),
        (128, 144, 2050, 10, 0, 6, 2, None),
        (158, 175, 2900, 11, 3, 5, 2, Some(192)),
        (172, 195, 1922, 13, 5, 0, 3, None),
        (192, 219, 819, 17, 4, 0, 3, None),
    ] {
        assert_eq!(pair["end"]["plots"][site as usize]["saved_owner"], host);
        let [minor, old, rival] = [host, incumbent, challenger].map(PlayerId::new);
        let mut state = opening(&pair, Leader::MansaMusa);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for _ in 8..=host {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                PlayerKind::CityState,
                w.state().board().plot_count(),
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                c6_core::GovernmentKind::Chiefdom,
            ));
        }
        w.player_mut(mali)
            .unwrap()
            .set_human_difficulty(Some(Difficulty::Deity));
        if incumbent == 4 {
            w.player_mut(old)
                .unwrap()
                .set_leader(Some(Leader::HaraldVarangian));
        }
        let home = shows::found(&mut w, mali, 3059);
        let destination = shows::found(&mut w, minor, site);
        for id in [old, rival] {
            w.set_met(id, minor);
            w.add_envoys(id, minor, 2);
            w.player_mut(id).unwrap().set_envoys_available(2);
        }
        w.set_turn(start);
        apply_send_envoy(&mut w, old, minor);
        w.player_mut(old).unwrap().set_gold(100000);
        spawn_unit(&mut w, minor, UnitKind::Warrior, PlotId::new(site), None);
        let price = levy::prepare(r, w.state(), old, minor).unwrap();
        assert_eq!(price, if incumbent == 4 { 1000 } else { 4000 });
        let score = |s: &GameState, id| s.players().get(id).unwrap().ages.era_score;
        let original = score(w.state(), old);
        levy::apply(&mut w, old, minor, price);
        assert_eq!(score(w.state(), old), original + 1);
        let active = levy::contract(w.state(), old, minor).unwrap();
        assert_eq!(active.expires, start + 29);
        let borrowed = active.units[0];
        assert_eq!(w.state().units().get(borrowed).unwrap().owner, old);
        assert!(levy::cost(r, w.state(), old, minor).is_none());

        w.set_turn(end);
        if rival == mali {
            let taj = r.wonders.iter().find(|d| d.key == "taj_mahal").unwrap();
            assert_eq!(
                pair["end"]["plots"][2976]["wonder_type"],
                "BUILDING_TAJ_MAHAL"
            );
            w.complete_wonder(taj.kind, home, PlotId::new(2976));
        }
        // Route 111 left Niani earlier this turn. Supply surveyed land
        // and let the pathfinder choose a route. The original leg is lost.
        let dispatched = (host == 11).then(|| {
            w.set_world_era(c6_rules::Era::Industrial);
            w.set_met(mali, minor);
            w.player_mut(mali).unwrap().set_trade_capacity(1);
            let count = w.state().board().plot_count();
            w.update_player_sight(mali, |s, _, _| {
                for p in 0..count {
                    s.discovered.insert(p);
                }
            });
            let trader = spawn_unit(&mut w, mali, UnitKind::Trader, PlotId::new(3059), None);
            let route = trade::prepare_route(r, w.state(), mali, trader, destination).unwrap();
            trade::apply_establish_route(&mut w, route);
            let yields = trade::city_trade_route_yields(r, w.state(), home);
            assert!(yields.gold > 0);
            (trader, w.state().units().get(trader).unwrap().plot, yields)
        });
        let before = score(w.state(), rival);
        apply_send_envoy(&mut w, rival, minor);
        assert_eq!(score(w.state(), rival), before + award);
        assert_eq!(w.state().suzerain(minor), None);
        assert!(levy::contract(w.state(), old, minor).is_none());
        assert!(w.state().units().get(borrowed).is_none());
        let returned = *w
            .state()
            .players()
            .get(minor)
            .unwrap()
            .units
            .last()
            .unwrap();
        let unit = w.state().units().get(returned).unwrap();
        assert_eq!((unit.owner, unit.kind), (minor, UnitKind::Warrior));
        let former = w.state().players().get(old).unwrap();
        assert_eq!(former.gold, 100000 - price);
        assert_eq!(i64::from(former.gold_spent_levying), price / 100);
        assert_eq!(
            w.state().usurpation_notices(old).collect::<Vec<_>>(),
            if old == mali {
                vec![(minor, Some(PlotId::new(site)))]
            } else {
                vec![]
            }
        );
        assert_eq!(w.state().usurpation_notices(rival).count(), 0);
        if let Some((trader, plot, income)) = dispatched {
            assert!(trade::is_active_trader(w.state(), trader));
            assert_eq!(w.state().units().get(trader).unwrap().plot, plot);
            assert_eq!(trade::city_trade_route_yields(r, w.state(), home), income);
        }
        if let Some(turn) = renewal {
            // Supply a renewed lead. Only the later levy is recorded.
            w.set_turn(turn);
            apply_send_envoy(&mut w, old, minor);
            let quote = levy::prepare(r, w.state(), old, minor).unwrap();
            assert_eq!(quote, price);
            levy::apply(&mut w, old, minor, quote);
            assert_eq!(
                levy::contract(w.state(), old, minor).unwrap().expires,
                turn + 29
            );
        }
    }
}
