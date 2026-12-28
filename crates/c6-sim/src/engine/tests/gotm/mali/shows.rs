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

fn found(w: &mut WorldMut<'_>, owner: PlayerId, center: u32) -> CityId {
    let (r, i) = stock_rules();
    let plot = PlotId::new(center);
    let u = spawn_unit(r, w, owner, i.settler, plot, None);
    crate::lifecycle::apply_found_city(r, i, w, owner, u, plot, String::new())
}

fn band(w: &mut WorldMut<'_>, plot: PlotId, name: &str, level: i32, sales: i32) -> UnitId {
    let (r, _) = stock_rules();
    let owner = PlayerId::new(0);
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
    let [mali, host, korea, norway] = [0, 1, 5, 6].map(PlayerId::new);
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
    w.set_met(norway, host);
    w.set_met(norway, mali);
    w.set_open_borders(host, mali, true);
    let contact = |since, level, source, citizen| Contact {
        since,
        level,
        source: Some(source),
        citizen: Some(CitizenId(citizen)),
    };
    w.edit_intelligence(|i| {
        i.record(norway, host, contact(129, 1, Source::Printing, 20));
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
        assert!(intel.reports(host).is_empty() && intel.reports(norway).is_empty());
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
    assert_eq!(loaded.band_name(norway, 0), None);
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
