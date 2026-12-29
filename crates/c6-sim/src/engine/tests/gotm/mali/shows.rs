//! Occurrence and visibility rows checked by observations_226.py.
//! The game turn and result are observations. RNG draws and unit orders are supplied.
use super::*;
use crate::{diplomacy::intelligence::gossip, progression::concerts, world::spawn_unit};
use c6_core::{CityId, StockRng};
use c6_state::{
    WorldMut,
    intelligence::{CitizenId, Contact, Gossip, Source},
    works::Band,
};

fn load() -> GameState {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    opening(&pair, Leader::MansaMusa)
}

pub(super) fn found(w: &mut WorldMut<'_>, owner: PlayerId, center: u32) -> CityId {
    let (r, i) = stock_rules();
    let plot = PlotId::new(center);
    let u = spawn_unit(r, w, owner, i.settler, plot, None);
    crate::lifecycle::apply_found_city(r, i, w, owner, u, plot, String::new())
}

pub(super) fn band(
    w: &mut WorldMut<'_>,
    plot: PlotId,
    name: &str,
    level: i32,
    sales: i32,
) -> UnitId {
    performer(w, PlayerId::new(0), plot, name, level, sales)
}

fn performer(
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    plot: PlotId,
    name: &str,
    level: i32,
    sales: i32,
) -> UnitId {
    let (r, _) = stock_rules();
    let kind = r
        .units
        .iter()
        .find(|u| u.promotion_class == c6_rules::UnitClass::RockBand)
        .unwrap()
        .kind;
    let unit = spawn_unit(r, w, owner, kind, plot, None);
    w.player_mut(owner).unwrap().tourism_mut().bands.push(Band {
        unit,
        name: name.into(),
        level,
        sales,
        max_level: false,
        max_promotions: false,
        played: vec![],
    });
    unit
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_concert_outcomes_survive_retirement_and_visibility_changes() {
    let mut state = load();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let (r, _) = stock_rules();
    let [mali, host, korea, maya] = [0, 1, 5, 6].map(PlayerId::new);
    let games = found(&mut w, host, 1612);
    let borsippa = found(&mut w, host, 1858);
    for (city, q, index) in [(games, 1779, 55), (borsippa, 1772, 126)] {
        let plot = PlotId::new(q);
        w.transfer_territory(city, plot);
        let kind = r
            .wonders
            .iter()
            .find(|d| d.collection_index == index)
            .unwrap()
            .kind;
        w.complete_wonder(kind, city, plot);
    }
    w.set_met(mali, host);
    w.set_met(maya, host);
    w.set_met(maya, mali);
    w.set_open_borders(host, mali, true);
    let contact = |since, level, source, citizen| Contact {
        since,
        level,
        source: Some(source),
        citizen: Some(CitizenId(citizen)),
    };
    w.edit_intelligence(|i| {
        i.record(maya, host, contact(129, 1, Source::Printing, 20));
        i.record(mali, host, contact(203, 3, Source::Mission, 35));
    });
    // Supply pre-show levels and album sales accumulated from previous
    // results. No bonus for competitions, promotions or policy cards.
    for (turn, city, site, name, level, sales, stars, tourism) in [
        (215, games, 1779, "Petit Books", 1, 0, 4, 2500),
        (222, borsippa, 1772, "Petit Books", 2, 450, 2, 6500),
        (231, borsippa, 1772, "Arctic Buffalo", 1, 250, 3, 3250),
    ] {
        if turn == 231 {
            w.set_met(korea, host);
            w.set_met(korea, mali);
            w.edit_intelligence(|i| {
                i.record(korea, host, contact(229, 2, Source::Journalism, 10));
                i.record(korea, host, contact(230, 3, Source::Journalism, 31));
            });
        }
        w.set_turn(turn);
        let plot = PlotId::new(site);
        let unit = band(&mut w, plot, name, level, sales);
        let q = concerts::prepare(r, w.state(), mali, unit).unwrap();
        assert_eq!(
            (q.effective_level, q.base_tourism, q.sales),
            (level, 1000, sales)
        );
        let draw: u32 = q.weights[..6 - stars as usize].iter().sum();
        *w.gameplay_rng() = (0..)
            .map(StockRng::from_seed)
            .find(|&rng| {
                let mut copy = rng;
                copy.below(q.weights.iter().sum()) == draw
            })
            .unwrap();
        let retired = stars == 2;
        assert_eq!(
            concerts::apply(r, &mut w, q),
            GameEvent::ConcertPerformed {
                unit,
                plot,
                stars,
                tourism,
                retired
            }
        );
        assert_eq!(w.state().units().get(unit).is_none(), retired);
        let debut = w
            .state()
            .players()
            .get(mali)
            .unwrap()
            .tourism
            .first_concert
            .as_ref()
            .unwrap();
        assert_eq!((debut.turn, debut.plot), (215, PlotId::new(1779)));
        if !retired {
            let u = w.state().units().get(unit).unwrap();
            assert!(u.has_moved && u.movement.is_zero() && !u.acted_this_turn);
        }
        let intel = w.state().intelligence();
        let show = intel.concerts.last().unwrap();
        assert_eq!(
            (
                show.turn,
                show.host,
                show.performer,
                show.city,
                show.name.as_str(),
                show.stars
            ),
            (turn, host, mali, city, name, stars)
        );
        assert_eq!(intel.pending.len(), 1);
        gossip::flush(&mut w);
        let intel = w.state().intelligence();
        let reports = intel.reports(mali);
        assert_eq!(reports.last().unwrap().kind, Gossip::Concert(city, stars));
        assert_eq!(intel.band_name(mali, reports.len() - 1), Some(name));
        assert_eq!(intel.reports(korea).len(), usize::from(turn == 231));
        assert!(intel.reports(host).is_empty() && intel.reports(maya).is_empty());
        // Stage the next independent observation without earlier units.
        if !retired {
            w.remove_unit(unit);
        }
    }
    let intel = w.state().intelligence();
    let saved = serde_json::to_vec(intel).unwrap();
    let loaded: c6_state::intelligence::Intelligence = serde_json::from_slice(&saved).unwrap();
    assert_eq!(loaded, *intel);
    assert_eq!(loaded.contact_history(korea, host).len(), 2);
    assert_eq!(loaded.reports(korea)[0].contact.since, 230);
    assert_eq!(loaded.band_name(korea, 0), Some("Arctic Buffalo"));
    assert_eq!(loaded.band_name(mali, 1), Some("Petit Books"));
    assert_eq!(loaded.band_name(maya, 0), None);
    assert_eq!(loaded.concerts.len(), 3);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_concert_space_rock_can_play_the_seowon() {
    // Counterfactual destination check. Korea hosts no recorded concert.
    let mut state = load();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let (r, i) = stock_rules();
    let [mali, korea] = [0, 5].map(PlayerId::new);
    let city = found(&mut w, korea, 2154);
    let plot = PlotId::new(1985);
    w.transfer_territory(city, plot);
    let kind = r.leader(Some(Leader::Sejong)).unwrap().district(i.campus);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District { kind, plot },
    );
    w.set_met(korea, mali);
    w.set_open_borders(korea, mali, true);
    let unit = band(&mut w, plot, "Petit Books", 1, 0);
    assert!(concerts::prepare(r, w.state(), mali, unit).is_none());
    let space = r
        .promotions
        .iter()
        .find(|p| p.key == "space_rock")
        .unwrap()
        .kind;
    w.edit_unit(unit, |u| {
        u.promotions.insert(space.index());
    });
    let q = concerts::prepare(r, w.state(), mali, unit).unwrap();
    assert_eq!((q.base_tourism, q.effective_level), (500, 2));
    assert_eq!(q.tourism_by_result(), [1500, 500, 1250, 375, 1000, 375]);
    let id = w.state().board().district(plot).unwrap();
    w.edit_district(id, |d| d.pillaged = true);
    assert!(concerts::prepare(r, w.state(), mali, unit).is_none());
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_concert_political_hippos_tour() {
    let mut state = load();
    let mut log = DeltaLog::new();
    let (r, ids) = stock_rules();
    let [mali, host] = [0, 1].map(PlayerId::new);
    let mut w = state.world_mut(&mut log);
    w.set_active_player(mali);
    w.edit_intelligence(|i| {
        i.record(
            mali,
            host,
            Contact {
                since: 203,
                level: 3,
                source: Some(Source::Mission),
                citizen: Some(CitizenId(35)),
            },
        );
    });
    // Keep all eight majors alive through the promotion command barriers.
    for (seat, center) in [
        (0, 3059),
        (2, 1296),
        (3, 3830),
        (4, 896),
        (5, 1989),
        (6, 3115),
        (7, 3438),
    ] {
        found(&mut w, PlayerId::new(seat), center);
    }
    w.set_met(mali, host);
    w.set_open_borders(host, mali, true);
    w.player_mut(host).unwrap().set_lifetime_culture(100_000);
    let games = found(&mut w, host, 1612);
    let first = PlotId::new(1779);
    w.transfer_territory(games, first);
    let wonder = r
        .wonders
        .iter()
        .find(|d| d.collection_index == 55)
        .unwrap()
        .kind;
    w.complete_wonder(wonder, games, first);
    for (center, campus, space) in [(1358, 1359, 1191), (1193, 1192, 1027)] {
        let city = found(&mut w, host, center);
        for (kind, site) in [(ids.campus, campus), (ids.spaceport, space)] {
            let plot = PlotId::new(site);
            w.transfer_territory(city, plot);
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                &mut w,
                &rt,
                city,
                ProductionItem::District { kind, plot },
            );
        }
        economy::create_building(r, &mut w, city, ids.university);
    }
    // The save records the final set. Supply Hallyu and a compatible
    // promotion order, with a free turn to promote between early shows.
    let policy = r
        .policies
        .iter()
        .find(|p| p.key == "future_victory_culture")
        .unwrap()
        .kind;
    w.player_mut(mali)
        .unwrap()
        .active_policies_mut()
        .push(policy);
    let unit = band(&mut w, first, "Political Hippos", 1, 0);
    crate::progression::choices::offer(r, &mut w, unit);
    let mut total = 0;
    for (turn, site, promotion, stars, award, sales, rank, xp, flags) in [
        (
            229,
            1779,
            Some("space_rock"),
            5,
            1000,
            150,
            2,
            45,
            (false, false),
        ),
        (
            231,
            1359,
            Some("reggae_rock"),
            5,
            2500,
            300,
            3,
            90,
            (false, false),
        ),
        (
            233,
            1191,
            Some("surf_rock"),
            6,
            3000,
            500,
            4,
            90,
            (false, true),
        ),
        (234, 1192, None, 5, 6000, 650, 4, 90, (true, true)),
        (236, 1027, None, 4, 4500, 750, 4, 90, (true, true)),
    ] {
        if let Some(key) = promotion {
            let promotion = r.promotions.iter().find(|p| p.key == key).unwrap().kind;
            let mut w = state.world_mut(&mut log);
            w.set_turn(turn - 1);
            w.edit_unit(unit, |u| u.movement = MovementPoints::ONE);
            let mut sim = Simulator::from_snapshot(state);
            sim.execute(
                mali,
                Command::Unit(UnitOrder::PromoteUnit { unit, promotion }),
            )
            .unwrap();
            state = sim.snapshot();
        }
        let mut w = state.world_mut(&mut log);
        w.set_turn(turn);
        let plot = PlotId::new(site);
        if plot != first {
            w.move_unit(unit, plot);
        }
        w.edit_unit(unit, |u| u.movement = MovementPoints::ONE);
        let q = concerts::prepare(r, w.state(), mali, unit).unwrap();
        let draw: u32 = q.weights[..6 - stars as usize].iter().sum();
        *w.gameplay_rng() = (0..)
            .map(StockRng::from_seed)
            .find(|&rng| {
                let mut copy = rng;
                copy.below(q.weights.iter().sum()) == draw
            })
            .unwrap();
        assert_eq!(
            concerts::apply(r, &mut w, q),
            GameEvent::ConcertPerformed {
                unit,
                plot,
                stars,
                tourism: award,
                retired: false
            }
        );
        let u = w.state().units().get(unit).unwrap();
        assert_eq!((u.xp, u.can_promote()), (xp, turn < 233));
        let actor = w.state().players().get(mali).unwrap();
        let b = &actor.tourism.bands[0];
        assert_eq!((b.sales, b.level), (sales, rank));
        assert_eq!((b.max_level, b.max_promotions), flags);
        total += i64::from(award);
        assert_eq!(actor.cumulative_tourism[host.index()], total);
        assert_eq!(
            i64::from(actor.tourism.from[host.index()].visitors),
            total / 1600
        );
    }
    let b = &state.players().get(mali).unwrap().tourism.bands[0];
    assert_eq!(b.played, [1779, 1359, 1191, 1192, 1027].map(PlotId::new));
    assert_eq!(state.units().get(unit).unwrap().level, 3);
    assert_eq!(state.intelligence().concerts.len(), 5);
    assert_eq!(total, 17000);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_concert_moments_belong_to_performers() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let (r, i) = stock_rules();
    let [mali, babylon, maya] = [0, 1, 6].map(PlayerId::new);
    let home = found(&mut w, mali, 3059);
    let taj = r.wonders.iter().find(|d| d.key == "taj_mahal").unwrap();
    w.complete_wonder(taj.kind, home, PlotId::new(2976));
    let games = found(&mut w, babylon, 1612);
    let colosseum = r.wonders.iter().find(|d| d.collection_index == 55).unwrap();
    w.transfer_territory(games, PlotId::new(1779));
    w.complete_wonder(colosseum.kind, games, PlotId::new(1779));
    // Supply an eligible building at both recorded Theater Squares.
    let mut theater = |center, site| {
        let city = found(&mut w, mali, center);
        let plot = PlotId::new(site);
        w.set_feature(plot, Feature::None);
        w.transfer_territory(city, plot);
        republic::district(
            &pair,
            &mut w,
            city,
            site as usize,
            i.theater_square,
            "DISTRICT_THEATER",
        );
        economy::create_building(r, &mut w, city, i.amphitheater);
        city
    };
    let kayes = theater(2288, 2204);
    let kumbi = theater(2708, 2791);
    for (turn, owner, city, site, name, stars, score) in [
        (215, mali, games, 1779, "LOC_CITY_NAME_MASHKAN_SHAPIR", 4, 4),
        (219, babylon, kayes, 2204, "LOC_CITY_NAME_KAYES", 4, 2),
        (221, maya, kumbi, 2791, "LOC_CITY_NAME_KUMBI_SALEH", 5, 2),
    ] {
        w.set_turn(turn);
        w.edit_city(city, |c| c.name = name.into());
        let host = w.state().cities().get(city).unwrap().owner;
        w.set_met(owner, host);
        w.set_open_borders(host, owner, true);
        let plot = PlotId::new(site);
        let unit = performer(&mut w, owner, plot, "Debut", 1, 0);
        let kind = w.state().units().get(unit).unwrap().kind;
        let plan = concerts::prepare(r, w.state(), owner, unit).unwrap();
        let draw: u32 = plan.weights[..6 - stars as usize].iter().sum();
        *w.gameplay_rng() = (0..)
            .map(StockRng::from_seed)
            .find(|&seed| {
                let mut rng = seed;
                rng.below(plan.weights.iter().sum()) == draw
            })
            .unwrap();
        let player = |s: &GameState, id| s.players().get(id).unwrap().ages.era_score;
        let before = player(w.state(), owner);
        let previous = w
            .state()
            .players()
            .get(host)
            .unwrap()
            .tourism
            .first_concert
            .clone();
        assert!(
            matches!(concerts::apply(r, &mut w, plan), GameEvent::ConcertPerformed {stars: n, ..} if n == stars)
        );
        assert_eq!(player(w.state(), owner), before + score);
        w.remove_unit(unit);
        w.edit_city(city, |c| c.name.clear());
        assert_eq!(
            w.state().players().get(host).unwrap().tourism.first_concert,
            previous
        );
        assert_eq!(
            w.state()
                .players()
                .get(owner)
                .unwrap()
                .tourism
                .first_concert,
            Some(c6_state::works::FirstConcert {
                turn,
                plot,
                unit: kind,
                city_name: name.into(),
                world_first: owner == mali,
                era_score: score,
            })
        );
    }
    let saved = serde_json::to_vec(w.state()).unwrap();
    let restored: GameState = serde_json::from_slice(&saved).unwrap();
    assert_eq!(restored, *w.state());
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_concert_live_visitors_between_settlements() {
    use crate::progression::culture::*;
    use c6_rules::great_people::actions::Legacy;
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let (r, i) = stock_rules();
    let [mali, babylon] = [0, 1].map(PlayerId::new);
    w.set_turn(242);
    let home = found(&mut w, mali, 3059);
    let site = PlotId::new(3142);
    w.set_feature(site, Feature::None);
    w.transfer_territory(home, site);
    republic::district(
        &pair,
        &mut w,
        home,
        3142,
        i.theater_square,
        "DISTRICT_THEATER",
    );
    for name in ["amphitheater", "museum_art", "broadcast_center"] {
        let kind = r.buildings.iter().find(|b| b.key == name).unwrap().kind;
        economy::create_building(r, &mut w, home, kind);
    }
    // Isolate the last show from ordinary yield. The submission gives the
    // final influence, not a pre-show balance. Remove the conditional award.
    let influence = [
        23967997i64,
        0,
        2343628,
        538560,
        2083468,
        481536,
        3309862,
        2082254,
    ];
    for (seat, raw) in influence.into_iter().enumerate() {
        let id = PlayerId::new(seat as u32);
        if id == babylon {
            continue;
        }
        w.set_met(babylon, id);
        w.player_mut(id).unwrap().set_lifetime_culture(1_000_000);
        let before = raw - if id == mali { 11750 * 256 } else { 0 };
        let mut p = w.player_mut(babylon).unwrap();
        p.cumulative_tourism_mut()[seat] = before / 256;
        p.tourism_mut().from.resize(8, Default::default());
        p.tourism_mut().from[seat].fraction_q8 = before as u8;
    }
    settle_tourism(r, &mut w, babylon);
    let before = international_tourism(r, w.state(), babylon);
    assert_eq!(before[0].visitors, 51);
    assert_eq!(visiting_tourists(w.state(), babylon), 76);
    let unit = performer(&mut w, babylon, site, "Political Improvement", 4, 1100);
    let plan = concerts::prepare(r, w.state(), babylon, unit).unwrap();
    assert_eq!(plan.base_tourism, 1000);
    let result = c6_rules::ConcertResult::STOCK[3];
    assert_eq!(result.stars, 3);
    assert!(matches!(
        concerts::resolve(r, &mut w, plan, result),
        GameEvent::ConcertPerformed { tourism: 11750, .. }
    ));
    let live = international_tourism(r, w.state(), babylon);
    assert_eq!(live[0].cumulative_q8, influence[0]);
    assert_eq!(live[0].visitors, 58);
    assert_eq!(live[0].rate_q8, before[0].rate_q8);
    assert_eq!(live[1..], before[1..]);
    assert_eq!(visiting_tourists(w.state(), babylon), 83);
    assert_eq!(
        w.state()
            .players()
            .get(babylon)
            .unwrap()
            .tourism
            .last_visitors,
        76
    );

    // Bilateral routes 135 and 158. Use their endpoints only. No
    // assumption about either route's path or earlier policy timing.
    let other = found(&mut w, mali, 2708);
    let dest = found(&mut w, babylon, 858);
    let origin = found(&mut w, babylon, 849);
    for (owner, origin, destination, started_turn) in
        [(mali, home, dest, 203), (babylon, origin, other, 224)]
    {
        w.add_trade_route(c6_state::TradeRoute {
            owner,
            origin,
            destination,
            started_turn,
            trader_unit: UnitId::NONE,
            path: vec![],
            turns_remaining: 0,
        });
    }
    recorded_policy(&mut w, "online_communities", None);
    for legacy in [Legacy::TradeTourism, Legacy::AdditionalTradeTourism] {
        w.retire_person(mali, legacy);
    }
    w.complete_wonder(
        r.wonders.iter().find(|d| d.key == "petra").unwrap().kind,
        home,
        PlotId::new(3143),
    );
    assert_eq!(extra_trade_route_tourism_modifier(r, w.state(), mali), 100);
    let base = player_tourism_per_turn(r, w.state(), mali);
    assert!(base > 0);
    assert_eq!(
        trade_tourism_q8(r, w.state(), mali),
        [i64::from(base) * 225 * 256 / 100]
    );
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_concert_goes_to_eleven_credits_maya_once() {
    use crate::progression::culture::*;
    let mut s = load();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let (r, _) = stock_rules();
    let [mali, babylon, maya] = [0, 1, 6].map(PlayerId::new);
    w.set_turn(236);
    let plot = PlotId::new(1779);
    let city = found(&mut w, babylon, 1612);
    w.transfer_territory(city, plot);
    w.complete_wonder(
        r.wonders
            .iter()
            .find(|d| d.collection_index == 55)
            .unwrap()
            .kind,
        city,
        plot,
    );
    for (site, distance) in [(2450, 8), (2361, 10), (2615, 10)] {
        found(&mut w, maya, site);
        assert_eq!(
            w.state()
                .board()
                .geometry()
                .distance(plot, PlotId::new(site)),
            distance
        );
    }
    for id in [babylon, maya] {
        w.set_met(mali, id);
    }
    let unit = band(&mut w, plot, "Political Jacket", 1, 0);
    // The save fixes the final promotion, but not its selection turn.
    let promotion = r
        .promotions
        .iter()
        .find(|p| p.key == "goes_to")
        .unwrap()
        .kind;
    w.edit_unit(unit, |u| {
        u.promotions.insert(promotion.index());
    });
    let plan = concerts::prepare(r, w.state(), mali, unit).unwrap();
    concerts::resolve(r, &mut w, plan, c6_rules::ConcertResult::STOCK[3]);
    let ledger = international_tourism(r, w.state(), mali);
    assert_eq!(
        ledger
            .iter()
            .map(|l| (l.source, l.cumulative_q8))
            .collect::<Vec<_>>(),
        [(babylon, 750 * 256), (maya, 375 * 256)]
    );
}
