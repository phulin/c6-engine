//! Conditional replay of the six last shows. No plot is recorded for
//! either retiree. Keep each closing venue branch independent.
use super::*;
use crate::progression::concerts;
use c6_core::UnitKind;
use c6_rules::ConcertResult;
use crate::state::works::Band;

const USA: PlayerId = PlayerId::new(0);

pub(super) fn check(s: &GameState, d: &Value, kind: UnitKind) {
    let bands = d["bands"].as_array().unwrap();
    let mut unassigned = Vec::new();
    for (key, count) in d["band_selections"].as_object().unwrap() {
        let live = bands
            .iter()
            .filter(|b| {
                b["promotions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p == key.as_str())
            })
            .count();
        unassigned.extend(std::iter::repeat_n(
            key.as_str(),
            num(count) as usize - live,
        ));
    }
    unassigned.sort_unstable();
    assert_eq!(unassigned, ["album_cover_art", "indie", "pop"]);
    for band in bands {
        venue_modifiers(s.clone(), band, kind);
    }
    for wonder in [1255, 1423] {
        for site in [2643, 2644, 2559] {
            closing(s.clone(), d, kind, wonder, site);
        }
    }
}

// Probe the saved per-district effect vectors against the same placed
// Arena, varying its district only. This does not assert a visit there.
fn venue_modifiers(mut state: GameState, band: &Value, kind: UnitKind) {
    let (r, _) = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let plot = PlotId::new(1882);
    let id = w.state().board().district(plot).unwrap();
    let unit = spawn_unit(r, &mut w, USA, kind, plot, None);
    w.edit_unit(unit, |u| {
        for key in band["promotions"].as_array().unwrap() {
            let promotion = r.promotions.iter().find(|p| *key == p.key).unwrap();
            u.promotions.insert(promotion.kind.index());
        }
    });
    let level = num(&band["level"]) as i32;
    w.player_mut(USA).unwrap().tourism_mut().bands.push(Band {
        unit,
        name: band["name"].as_str().unwrap().into(),
        level,
        sales: 0,
        max_level: false,
        max_promotions: false,
        played: vec![],
    });
    let mut checked = 0;
    for def in r.districts.iter().filter(|d| d.venue.is_some()) {
        w.edit_district(id, |d| d.kind = def.kind);
        let q = concerts::prepare(r, w.state(), USA, unit).unwrap();
        let i = def.collection_index as usize;
        assert_eq!(
            band["district_levels"][i],
            q.effective_level - level,
            "{}",
            def.key
        );
        assert_eq!(
            band["district_values"][i],
            q.base_tourism - 250,
            "{}",
            def.key
        );
        if def.key == "hippodrome" && band["district_levels"][i] == 2 {
            assert_eq!(q.effective_level, level + 2);
            checked += 1;
        }
    }
    assert_eq!(
        checked,
        usize::from(
            band["promotions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|key| key == "arena_rock")
        )
    );
}

fn closing(mut state: GameState, d: &Value, kind: UnitKind, wonder: u32, site: u32) {
    let (r, _) = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let end = &d["major_culture"][0];
    let lower = site == 2559;
    // Staging the host cities can trigger inspirations. Restore the
    // recorded culture and the departures from all eight visitor rows.
    let rows = d["major_culture"].as_array().unwrap();
    for (i, row) in rows.iter().enumerate() {
        let mut p = w.player_mut(PlayerId::new(i as u32)).unwrap();
        p.set_lifetime_culture_precise(i64::from(num(&row["lifetime_q8"])) * 25);
        p.tourism_mut().departed = rows
            .iter()
            .map(|other| num(&other["visitors"][i]) as i32)
            .sum();
    }
    // Reverse only the candidate awards. Known contacts, no other credits,
    // no shortage of domestic tourists. Preserve all sub-point residues.
    let mut p = w.player_mut(USA).unwrap();
    for (i, amount) in [(4, 5437), (6, if lower { 1750 } else { 3500 }), (7, 2062)] {
        p.cumulative_tourism_mut()[i] -= amount;
        let visitors = p.cumulative_tourism[i] / 1600;
        p.tourism_mut().from[i].visitors = visitors as i32;
    }
    p.tourism_mut().last_visitors = num(&end["last_visitors"]) as i32;
    for (i, n) in [(4, 4), (6, if lower { 1 } else { 2 }), (7, 1)] {
        w.player_mut(PlayerId::new(i))
            .unwrap()
            .tourism_mut()
            .departed -= n;
    }
    let before = culture::visiting_tourists(w.state(), USA);
    assert_eq!(
        before,
        i64::from(num(&end["last_visitors"])) + i64::from(lower)
    );
    let shows = d["concerts"].as_array().unwrap();
    let mut gains = Vec::new();
    for show in shows.iter().filter(|show| show["turn"] == 203) {
        let name = show["name"].as_str().unwrap();
        let plot = PlotId::new(match name {
            "Industrial Cars" => wonder,
            "Gold Bucket" => site,
            _ => num(&show["plot"]),
        });
        let host = PlayerId::new(num(&show["host"]));
        assert_eq!(w.state().board().owner(plot), Some(host));
        let unit = spawn_unit(r, &mut w, USA, kind, plot, None);
        let mut b = Band {
            unit,
            name: name.into(),
            level: 1,
            sales: 0,
            max_level: false,
            max_promotions: false,
            played: vec![],
        };
        for earlier in shows
            .iter()
            .filter(|x| x["name"] == name && num(&x["turn"]) < 203)
        {
            let row = ConcertResult::STOCK[6 - num(&earlier["stars"]) as usize];
            b.sales += row.album_sales;
            b.level += i32::from(row.advances);
            if let Some(id) = earlier["plot"].as_u64() {
                b.played.push(PlotId::new(id as _));
            }
        }
        w.player_mut(USA).unwrap().tourism_mut().bands.push(b);
        // Conditional assignment. Only Indie is needed to check the
        // host's loyalty. Neither of the other two changes the award.
        if name == "Gold Bucket" {
            let promo = r.promotions.iter().find(|p| p.key == "indie").unwrap();
            w.edit_unit(unit, |u| {
                u.promotions.insert(promo.kind.index());
            });
        }
        let q = concerts::prepare(r, w.state(), USA, unit).unwrap();
        let result = ConcertResult::STOCK[6 - num(&show["stars"]) as usize];
        let visitors = culture::visiting_tourists(w.state(), USA);
        let event = concerts::resolve(r, &mut w, q, result);
        let crate::GameEvent::ConcertPerformed {
            tourism, retired, ..
        } = event
        else {
            panic!()
        };
        assert_eq!(retired, show["plot"].is_null());
        assert_eq!(w.state().units().get(unit).is_none(), retired);
        gains.push((
            tourism,
            culture::visiting_tourists(w.state(), USA) - visitors,
        ));
    }
    assert_eq!(
        gains,
        [
            (687, 1),
            (1750, 1),
            (3000, 2),
            (812, 0),
            (1250, 1),
            if lower { (1750, 1) } else { (3500, 2) }
        ]
    );
    let s = w.state();
    let p = s.players().get(USA).unwrap();
    assert_eq!(p.tourism.bands.len(), 4);
    assert_eq!(p.tourism.last_visitors, 190);
    assert_eq!(culture::visiting_tourists(s, USA), 197);
    for i in 1..8 {
        assert_eq!(
            p.cumulative_tourism[i] * 256 + i64::from(p.tourism.from[i].fraction_q8),
            i64::from(num(&end["tourism_q8"][i]))
        );
        assert_eq!(p.tourism.from[i].visitors, num(&end["visitors"][i]) as i32);
        assert_eq!(
            culture::domestic_tourists(s, PlayerId::new(i as u32)),
            i64::from(num(&d["major_culture"][i]["domestic"]))
        );
    }
    let (_, city) = s.city_at_plot(PlotId::new(2560)).unwrap();
    let identity = &d["identity_2560"];
    assert_eq!(city.loyalty_q8(), 60 * 256);
    assert_eq!(
        city.loyalty_q8() + num(&identity["change"]) as i32,
        num(&identity["loyalty"]) as i32
    );
}
