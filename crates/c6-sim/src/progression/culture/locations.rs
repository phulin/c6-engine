//! RecordTourism is a separate ledger from international influence. Each
//! addition rounds independently and belongs to the owner at that time.
use super::*;
use crate::state::{City, entities::TourismLocation, works::Venue};
use c6_core::PlotId;
use c6_rules::{DistrictRole, ModifierOp, ModifierSource};

#[derive(Default)]
pub(super) struct Records {
    pub entries: Vec<(PlotId, i32)>,
    pub percent: Option<i32>,
}

impl Records {
    pub fn add(&mut self, plot: PlotId, value: i32) {
        if let Some(pct) = self.percent {
            self.entries.push((plot, value * pct / 100));
        }
    }

    pub fn collection(&mut self, s: &GameState, city: &City, venue: Venue, value: i32) {
        let plot = match venue {
            Venue::Building(k) => city.building_plot(k).or_else(|| {
                // RecordTourismFromGreatWorks also records copied rows
                // whose location was cleared on transfer (plot index -1).
                (!city.has_building(k)).then_some(PlotId::NONE)
            }),
            Venue::Wonder(k) => city
                .territory
                .iter()
                .copied()
                .find(|&p| s.board().wonder(p) == Some(k)),
        };
        if let Some(plot) = plot {
            self.add(plot, value);
        }
    }

    pub fn apply(&self, history: &mut Vec<TourismLocation>) {
        for &(plot, amount) in &self.entries {
            if let Some(row) = history.iter_mut().find(|row| row.plot == plot) {
                row.lifetime = row.lifetime.wrapping_add(amount);
            } else {
                // Even an eligible zero-yield improvement participates in
                // the minimum-one allocation when another plot earns tourism.
                history.push(TourismLocation {
                    plot,
                    lifetime: amount,
                    visitors: 0,
                });
            }
        }
    }
}

/// Combine all district changes before recording each district once. Holy
/// City tourism is a separate addition, even on the same plot.
pub(super) fn districts(
    r: &CompiledRules,
    s: &GameState,
    city: &City,
    holy: i32,
    records: &mut Records,
) -> (i32, Option<(c6_rules::Era, i32)>) {
    let ctx = EvalContext::for_city(city.owner, city.id);
    let mut total = 0;
    let mut changes = Vec::<(PlotId, i32)>::new();
    let mut coastal_bonus = 0;
    let mut change = |source: ModifierSource, value: i32| {
        total += value;
        if records.percent.is_none() || value == 0 {
            return;
        }
        let plot = match source {
            ModifierSource::Building(k) => city.building_plot(k),
            ModifierSource::District(k) => city
                .districts
                .iter()
                .filter_map(|&d| s.districts().get(d))
                .find(|d| d.kind == k)
                .map(|d| d.plot),
            ModifierSource::Civilization(_) => city
                .districts
                .iter()
                .filter_map(|&d| s.districts().get(d))
                .find(|d| r.district(d.kind).role == DistrictRole::HolySite)
                .map(|d| d.plot),
            _ => None,
        };
        if let Some(plot) = plot {
            changes.push((plot, value));
        }
    };
    for m in modifiers::Evaluation::new(r, s, &ctx).matching(TargetKind::City, Channel::TourismFlat)
    {
        let value = match m.def.op {
            ModifierOp::Add(n) => n,
            ModifierOp::PerCoastalWonder(n) => {
                coastal_bonus += n;
                continue;
            }
            _ => continue,
        };
        change(m.source, value);
    }
    let mut enhanced = None;
    for i in city.buildings.iter_ones() {
        if !city.pillaged_buildings.contains(i) {
            let b = &r.buildings[i];
            change(ModifierSource::Building(b.kind), b.tourism);
            enhanced = enhanced.or(b.enhanced_tourism);
        }
    }
    // Aquatics Center targets the district, including sites with an
    // unfinished or pillaged building. Merge those districts in placement
    // order before the separate Great Work and wonder building passes.
    let mut coastal = (coastal_bonus != 0)
        .then(|| modifiers::coastal_wonders(s, city))
        .into_iter()
        .flatten()
        .peekable();
    let rewards = s.players().get(city.owner).unwrap().competition_rewards;
    for index in 0..=city.districts.len() {
        while let Some((_, plot)) = coastal.next_if(|&(before, _)| before == index) {
            total += coastal_bonus;
            records.add(plot, coastal_bonus);
        }
        let Some(d) = city
            .districts
            .get(index)
            .and_then(|&id| s.districts().get(id))
        else {
            continue;
        };
        let mut value = 0;
        // EmergencyDistricts keeps completed districts through pillage.
        // Venue rewards separately require an intact building.
        if (rewards.campus_tourism > 0 || rewards.stadium_tourism > 0) && d.completed {
            let base = r.district(d.kind).replaces.unwrap_or(d.kind);
            value = r.district(base).games_tourism(
                rewards.campus_tourism,
                rewards.stadium_tourism,
                |group| {
                    city.buildings.iter_ones().any(|i| {
                        !city.pillaged_buildings.contains(i)
                            && r.buildings[i]
                                .regional
                                .as_ref()
                                .is_some_and(|b| b.group == group)
                    })
                },
            );
            total += value;
        }
        // GetTourismFromDistricts includes adjacency. RecordTourismFromDistricts
        // reads only GetTourismChange, even when the same plot hosts works.
        total += crate::economy::adjacency_tourism(r, s, d, ctx);
        value += changes
            .iter()
            .filter(|(plot, _)| *plot == d.plot)
            .map(|(_, n)| n)
            .sum::<i32>();
        if value > 0 {
            records.add(d.plot, value);
        }
        if holy > 0 && r.district(d.kind).role == DistrictRole::HolySite {
            records.add(d.plot, holy);
        }
    }
    (total, enhanced)
}

pub(super) fn distribute(history: &mut [TourismLocation], visitors: i32) {
    let mut total = 0i32;
    for row in history.iter_mut() {
        row.visitors = 0;
        total = total.wrapping_add(row.lifetime);
    }
    if total <= 0 || visitors <= 0 {
        return;
    }
    // The previous distribution leaves the ledger in its new order.
    super::super::ranking::descending(history, |row| row.lifetime);
    let mut left = visitors;
    for row in history.iter_mut() {
        let share = row.lifetime.wrapping_mul(visitors).wrapping_add(total / 2) / total;
        row.visitors = share.clamp(1, left);
        left -= row.visitors;
        if left == 0 {
            return;
        }
    }
    history[0].visitors += left;
}

#[test]
fn distribution_rounds_clamps_and_clears_stale_visitors() {
    let mut history = [2, 2, 3, 3]
        .into_iter()
        .enumerate()
        .map(|(i, lifetime)| TourismLocation {
            plot: PlotId::new(i as u32),
            lifetime,
            visitors: 0,
        })
        .collect::<Vec<_>>();
    distribute(&mut history, 4);
    assert_eq!(
        history.iter().map(|l| l.visitors).collect::<Vec<_>>(),
        [1, 1, 1, 1]
    );
    distribute(&mut history, 1);
    assert_eq!(
        history.iter().map(|l| l.visitors).collect::<Vec<_>>(),
        [1, 0, 0, 0]
    );
    assert_eq!(history[0].plot, PlotId::new(2));
    history[0].lifetime = 12;
    history[1].lifetime = 4;
    distribute(&mut history, 7);
    // 4 + 1 + 1 + 1 fills the pool after rounding.
    assert_eq!(
        history.iter().map(|l| l.visitors).collect::<Vec<_>>(),
        [4, 1, 1, 1]
    );
    history[0].lifetime = 8;
    history[1].lifetime = 8;
    distribute(&mut history, 6);
    assert_eq!(
        history.iter().map(|l| l.visitors).collect::<Vec<_>>(),
        [2, 2, 1, 1]
    );
    history.pop();
    history[2].lifetime = 8;
    distribute(&mut history, 4);
    assert_eq!(
        history.iter().map(|l| l.visitors).collect::<Vec<_>>(),
        [2, 1, 1]
    );
    distribute(&mut history, 0);
    assert!(history.iter().all(|row| row.visitors == 0));
}

#[test]
fn negative_alliance_share_borrows_from_whole_tourism() {
    let mut s = crate::Simulator::new_stock_with_setup(
        Default::default(),
        crate::StockSetup {
            leaders: &[c6_rules::Leader::Trajan, c6_rules::Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(0);
    let b = PlayerId::new(1);
    w.set_met(a, b);
    w.player_mut(a).unwrap().cumulative_tourism[1] = 400;
    w.player_mut(b).unwrap().set_lifetime_culture(20_000);
    credit(&mut w, a, b, -51);
    let p = w.state().players().get(a).unwrap();
    assert_eq!(
        (p.cumulative_tourism[1], p.tourism.from[1].fraction_q8),
        (399, 205)
    );
    assert_eq!(visiting_tourists(w.state(), a), 0);
}

#[test]
fn a_large_ledger_repartitions_tied_places_on_each_distribution() {
    let mut rows = (0..29)
        .map(|i| TourismLocation {
            plot: PlotId::new(i),
            lifetime: 2,
            visitors: 0,
        })
        .collect::<Vec<_>>();
    distribute(&mut rows[..28], 1);
    assert_eq!(rows[0].plot, PlotId::new(0));
    distribute(&mut rows, 2);
    assert_eq!(
        (rows[0].plot, rows[1].plot),
        (PlotId::new(28), PlotId::new(27))
    );
    assert_eq!(rows[0].visitors + rows[1].visitors, 2);
    distribute(&mut rows, 1);
    assert_eq!((rows[0].plot, rows[0].visitors), (PlotId::new(0), 1));
    assert!(rows[1..].iter().all(|row| row.visitors == 0));
}

#[test]
fn concert_spillover_from_an_unmet_major_counts_only_at_attractions() {
    let mut s = crate::Simulator::new_stock_with_setup(
        Default::default(),
        crate::StockSetup {
            leaders: &[c6_rules::Leader::Trajan, c6_rules::Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let source = PlayerId::new(1);
    assert!(!w.state().diplomacy().has_met(actor, source));
    w.player_mut(source).unwrap().set_lifetime_culture(10_000);
    w.player_mut(actor)
        .unwrap()
        .tourism
        .locations
        .push(TourismLocation {
            plot: PlotId::new(0),
            lifetime: 100,
            visitors: 0,
        });
    let visits = |s: &GameState| s.players().get(actor).unwrap().tourism.locations[0].visitors;
    // A 50% Goes to 11 share of 1600. The source does not include
    // the unknown destination in its denominator until contact.
    credit(&mut w, actor, source, 800 * 256);
    assert_eq!(visits(w.state()), 0);
    settle_tourism(&mut w, actor);
    assert_eq!(visits(w.state()), 2);
    assert_eq!(visiting_tourists(w.state(), actor), 0);
    w.set_met(actor, source);
    settle_tourism(&mut w, actor);
    assert_eq!(visits(w.state()), 1);
    assert_eq!(visiting_tourists(w.state(), actor), 1);
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_attraction_visitors() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: serde_json::Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let mut rows: Vec<_> = d["tourism_lifetime"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(plot, value)| TourismLocation {
            plot: PlotId::new(plot.parse().unwrap()),
            lifetime: value.as_i64().unwrap() as i32,
            visitors: 0,
        })
        .collect();
    let last = d["major_culture"][0]["last_visitors"].as_i64().unwrap() as i32;
    assert_eq!(last, 190);
    distribute(&mut rows, last);
    // The save only preserves the resulting order, so compare tied
    // locations as a group at the allocation cutoff.
    let mut actual: Vec<_> = rows.iter().map(|v| (v.lifetime, v.visitors)).collect();
    let mut observed: Vec<_> = rows
        .iter()
        .map(|v| {
            (
                v.lifetime,
                d["location_visitors"][v.plot.raw().to_string()]
                    .as_i64()
                    .unwrap() as i32,
            )
        })
        .collect();
    actual.sort_unstable();
    observed.sort_unstable();
    assert_eq!(actual, observed);
}

#[test]
#[ignore = "requires GOTM 227 C6_GOTM_JSON"]
fn gotm_227_attraction_visitors() {
    let path = std::env::var("C6_GOTM_JSON").unwrap();
    let d: serde_json::Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let sites = d["attractions"].as_object().unwrap();
    let mut rows: Vec<_> = sites
        .iter()
        .map(|(plot, row)| TourismLocation {
            plot: PlotId::new(plot.parse().unwrap()),
            lifetime: row[0].as_i64().unwrap() as i32,
            visitors: 0,
        })
        .collect();
    assert_eq!(rows.len(), 230);
    assert_eq!(rows.iter().map(|r| r.lifetime).sum::<i32>(), 12840);
    // The source vector independently gives 87. The preceding sort
    // order is unavailable, so compare tied attractions as a group.
    distribute(&mut rows, 87);
    let mut actual: Vec<_> = rows.iter().map(|r| (r.lifetime, r.visitors)).collect();
    let mut expected: Vec<_> = sites
        .values()
        .map(|v| (v[0].as_i64().unwrap() as i32, v[1].as_i64().unwrap() as i32))
        .collect();
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}
