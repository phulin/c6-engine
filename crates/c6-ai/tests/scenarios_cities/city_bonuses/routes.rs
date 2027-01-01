use super::super::{
    religion,
    trade::{send, setup},
};
use super::*;
use c6_core::Yields;
use c6_core::{DistrictKind, UnitKind};
use c6_sim::combat::occupation::Action as Occupation;
use economy::trade::route_yields;

#[test]
fn kumasi_counts_completed_origin_specialties_including_pillaged_districts() {
    scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 2);
        let town = found(w, C, 10);
        let away = found(w, B, 16);
        for (x, kind) in [
            (1, DistrictKind::Campus),
            (3, DistrictKind::TheaterSquare),
            (9, DistrictKind::HolySite),
        ] {
            economy::complete_item(
                w,
                if x == 9 { town } else { home },
                c6_sim::state::ProductionItem::District {
                    kind,
                    plot: plot(x),
                },
            );
        }
        w.set_district_pillaged(w.state().board().district(plot(1)).unwrap(), true);
        let income = |w: &WorldMut<'_>, to| route_yields(w.state(), home, to);
        let base = income(w, town);
        let other = income(w, away);
        effect(w, C, CityState::Kumasi);
        assert_eq!(income(w, town) - base, Yields::whole(0, 0, 2, 0, 4, 0));
        assert_eq!(income(w, away), other);
    });
}

#[test]
fn hunza_uses_both_endpoints_on_preview_and_the_active_itinerary() {
    for (end, extra) in [(5, 0), (6, 100), (10, 100), (11, 200)] {
        let (mut sim, (from, to, trader, baseline)) = scenario(&[Major, Major, Minor], |w| {
            let (from, to, trader) = setup(w, end);
            found(w, C, 20);
            let base = route_yields(w.state(), from, to).gold;
            effect(w, C, CityState::Hunza);
            (from, to, trader, base)
        });
        assert_eq!(route_yields(sim.state(), from, to).gold, baseline + extra);
        send(&mut sim, trader, to);
        assert_eq!(
            economy::trade::city_trade_route_yields(sim.state(), from).gold,
            baseline + extra
        );
    }
}

#[test]
fn venice_counts_each_local_luxury_and_bandar_brunei_requires_an_active_foreign_post() {
    scenario(&[Major, Major, Minor, Minor], |w| {
        let (from, to, _) = setup(w, 8);
        for x in [7, 9] {
            w.set_resource(plot(x), c6_core::ResourceKind::Silk);
        }
        let gold = |w: &WorldMut<'_>| route_yields(w.state(), from, to).gold;
        let base = gold(w);
        effect(w, C, CityState::Venice);
        assert_eq!(gold(w), base + 200);
        for city in [from, to] {
            w.set_city_trading_post_index(city, A.index(), true);
        }
        let post = gold(w);
        effect(w, PlayerId::new(3), CityState::BandarBrunei);
        assert_eq!(gold(w), post + 100);
        w.set_war(A, B, true);
        assert_eq!(gold(w), base + 200);
    });
}

#[test]
fn chinguetti_prefers_founded_religion_over_the_majority_and_applies_domestically() {
    scenario(&[Major, Major, Minor], |w| {
        let (home, abroad, trader) = setup(w, 8);
        let local = found(w, A, 13);
        effect(w, C, CityState::Chinguetti);
        let faith =
            |w: &WorldMut<'_>| [abroad, local].map(|id| route_yields(w.state(), home, id).faith);
        let other = religion(w, B, abroad);
        w.found_city_religion(home, other);
        assert_eq!(faith(w), [0, 0]);
        w.found_city_religion(local, other);
        assert_eq!(faith(w), [100, 100]);
        let own = religion(w, A, local);
        assert_eq!(faith(w), [0, 0]);
        w.found_city_religion(home, own);
        assert_eq!(faith(w), [100, 100]);

        // The outgoing route follows the founder's minority even while
        // the other religion keeps its local majority.
        w.set_city_population(home, 10);
        let pressure = |religion, n| c6_sim::state::CityFaith {
            religion,
            pressure_q8: n * 256,
            initiated: false,
        };
        w.set_city_faiths(home, vec![pressure(own, 20), pressure(other, 80)]);
        w.add_trade_route(c6_sim::state::TradeRoute {
            owner: A,
            origin: home,
            destination: abroad,
            trader_unit: trader,
            path: Vec::new(),
            started_turn: 1,
            turns_remaining: 10,
        });
        let active =
            |w: &WorldMut<'_>| economy::trade::city_trade_route_yields(w.state(), home).faith;
        assert_eq!(active(w), 200);
        w.add_city_religion_pressure(home, own, 20);
        assert_eq!(
            w.cities().get(home).unwrap().majority_religion(),
            Some(other)
        );
        assert_eq!(active(w), 300);
    });
}

#[test]
fn singapore_counts_distinct_foreign_major_partners_per_origin_outside_route_yields() {
    scenario(&[Major, Major, Minor, Major], |w| {
        let home = found(w, A, 2);
        let local = found(w, A, 6);
        let minor = found(w, C, 10);
        let other = found(w, PlayerId::new(3), 14);
        let first = found(w, B, 18);
        let second = found(w, B, 22);
        effect(w, C, CityState::Singapore);
        let output = |w: &WorldMut<'_>| {
            Evaluation::for_city(w.state(), home)
                .sum_yields(TargetKind::City, Channel::YieldFlat)
                .production
        };
        let initial = output(w);
        for (dest, count) in [(local, 0), (minor, 0), (first, 1), (second, 1), (other, 2)] {
            let trader = spawn(w, A, UnitKind::Trader, 2);
            let before = economy::city_yields(w.state(), home).production;
            let id = w.add_trade_route(c6_sim::state::TradeRoute {
                owner: A,
                origin: home,
                destination: dest,
                trader_unit: trader,
                path: Vec::new(),
                started_turn: 1,
                turns_remaining: 10,
            });
            assert_eq!(output(w), initial + count * 200);
            if dest == other {
                assert!(economy::city_yields(w.state(), home).production > before);
                w.remove_trade_route(id);
                assert_eq!(economy::city_yields(w.state(), home).production, before);
            }
        }
        let with_bonus = economy::city_yields(w.state(), home).production;
        w.remove_envoys(A, C, 1);
        assert_eq!(output(w), initial);
        assert!(economy::city_yields(w.state(), home).production < with_bonus);
        w.add_envoys(A, C, 1);
        assert_eq!(economy::city_yields(w.state(), home).production, with_bonus);
    });
}

#[test]
fn mogadishu_checks_the_plot_water_domain_for_both_view_and_execution() {
    for sea in [true, false] {
        let (mut sim, unit) = scenario(&[Major, Major, Minor], |w| {
            found(w, A, 2);
            found(w, B, 16);
            found(w, C, 22);
            w.set_war(A, B, true);
            w.set_met(B, C);
            w.set_city_state_identity(C, Some(CityState::Mogadishu));
            w.add_envoys(B, C, 3);
            if sea {
                w.set_terrain(plot(10), Terrain::Coast, false);
            }
            spawn(w, B, UnitKind::Trader, 10);
            spawn(
                w,
                A,
                if sea {
                    UnitKind::Galley
                } else {
                    UnitKind::Warrior
                },
                10,
            )
        });
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_occupy(unit, Occupation::Plunder),
            !sea
        );
        assert_eq!(
            sim.execute(
                A,
                Command::Combat(CombatOrder::Occupy(unit, Occupation::Plunder))
            )
            .is_ok(),
            !sea
        );
    }
}

#[test]
fn shared_hunza_uses_the_saved_detour_until_the_route_is_replaced() {
    scenario(&[Major, Major, Minor], |w| {
        let (from, to, trader) = setup(w, 5);
        w.set_met(B, C);
        w.set_city_state_identity(C, Some(CityState::Hunza));
        w.add_envoys(B, C, 3);
        super::super::pacts::agreement(w, A, B, Some(Alliance::Economic));
        w.set_met(A, C);
        w.set_alliance_points(A, B, 959);
        let income = |w: &WorldMut<'_>| route_yields(w.state(), from, to).gold;
        let detour = PlotId::new(4 * 24 + 3);
        let id = w.add_trade_route(c6_sim::state::TradeRoute {
            owner: A,
            origin: from,
            destination: to,
            trader_unit: trader,
            path: vec![plot(2), detour, plot(3), plot(4), plot(5)],
            started_turn: 1,
            turns_remaining: 20,
        });
        let baseline = income(w);
        w.set_alliance_points(A, B, 960);
        assert_eq!(income(w), baseline + 100);
        assert_eq!(
            economy::trade::city_trade_route_yields(w.state(), from).gold,
            baseline + 100
        );
        w.remove_trade_route(id);
        assert_eq!(income(w), baseline + 100);
        w.remember_itinerary(from, to, (2..=5).map(plot).collect());
        assert_eq!(income(w), baseline);
    });
}
