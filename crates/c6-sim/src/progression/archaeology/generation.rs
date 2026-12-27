//! Historical events reserve their plots before fallback candidates are scored.
mod ranking;
use c6_core::{BitSet, CivicKind, EntityId, PlayerId, PlotId, RouteTier};
use c6_rules::{CompiledRules, Era, Feature, archaeology::priority};
use c6_state::{
    GameState, PlayerKind, WorldMut,
    archaeology::{Record, Source},
};

pub(crate) fn remember(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    plot: PlotId,
    source: Source,
    opponent: Option<PlayerId>,
) {
    let s = w.state();
    let a = s.archaeology();
    if if source == Source::Shipwreck {
        a.sea_generated
    } else {
        a.land_generated
    } || source == Source::Camp && s.world_era() > Era::Medieval
        || source == Source::Village && s.world_era() != Era::Ancient
    {
        return;
    }
    let Some(p) = s
        .players()
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return;
    };
    let moment = Record {
        actor,
        plot,
        source,
        // Both XP2 village dispatchers put the player's numeric slot into
        // the era field. RecordSite caps that value at Industrial.
        era: if source == Source::Village {
            [
                Era::Ancient,
                Era::Classical,
                Era::Medieval,
                Era::Renaissance,
            ]
            .get(actor.index())
            .copied()
            .unwrap_or(Era::Industrial)
        } else {
            p.era
        },
        opponent: opponent.and_then(|id| Some((id, s.players().get(id)?.era))),
    };
    w.edit_archaeology(|a| a.moments.push(moment));
}

pub(crate) fn battle(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    defender: PlayerId,
    plot: PlotId,
    casualty: bool,
) {
    let source = if casualty && w.state().board().terrain(plot).is_water() {
        Source::Shipwreck
    } else {
        Source::Battle
    };
    remember(w, actor, plot, source, Some(defender));
}

#[derive(Clone, Copy)]
struct Candidate {
    plot: PlotId,
    score: u32,
    record: Option<Record>,
}

struct Selection<'a> {
    s: &'a GameState,
    water: bool,
    occupied: BitSet,
    reserved: BitSet,
    choices: Vec<Candidate>,
}

impl Selection<'_> {
    fn offer(&mut self, plot: PlotId, record: Option<Record>, weight: u32) -> bool {
        let b = self.s.board();
        if self.reserved.contains(plot.index())
            || b.has_structure(plot)
            || b.improvement(plot).is_some()
            || b.has_camp(plot)
            || b.has_goody(plot)
            || b.natural_wonder(plot).is_some()
            || b.resource(plot).is_some()
            || if self.water {
                !b.is_navigable_water(plot) || b.feature(plot) == Feature::Lake
            } else {
                !b.is_passable_land(plot)
            }
        {
            return false;
        }
        let mut score = priority(b.terrain(plot), b.feature(plot)) + plot.raw() % 10;
        if b.route_tier(plot) == RouteTier::None {
            score *= 2;
        }
        score *= match b.owner(plot).and_then(|id| self.s.players().get(id)) {
            None => 3,
            Some(p) if p.kind == PlayerKind::Major => 2,
            _ => 1,
        };
        if !self.occupied.contains(plot.index()) {
            score *= 2;
        }
        self.reserved.insert(plot.index());
        for p in b
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            self.reserved.insert(p.index());
        }
        self.choices.push(Candidate {
            plot,
            score: score * weight,
            record,
        });
        true
    }
}

fn candidates(s: &GameState, water: bool, target: usize) -> Vec<Candidate> {
    let b = s.board();
    let mut occupied = BitSet::new(b.plot_count());
    for (_, u) in s.units().iter() {
        occupied.insert(u.plot.index());
    }
    let mut selection = Selection {
        s,
        water,
        occupied,
        reserved: BitSet::new(b.plot_count()),
        choices: Vec::new(),
    };
    for &record in &s.archaeology().moments {
        if (record.source == Source::Shipwreck) != water
            || selection.offer(record.plot, Some(record), 100)
        {
            continue;
        }
        // Every eligible neighbor is considered, even after one succeeds.
        for p in b
            .geometry()
            .neighbors_raw(record.plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            selection.offer(p, Some(record), 50);
        }
    }
    if selection.choices.len() < target {
        for i in 0..b.plot_count() {
            selection.offer(PlotId::from_index(i), None, 1);
        }
    }
    ranking::rank(&mut selection.choices);
    selection.choices.truncate(target);
    selection.choices
}

fn closest(
    s: &GameState,
    plot: PlotId,
    counts: &[u32],
    exclude: Option<PlayerId>,
) -> Option<PlayerId> {
    s.players()
        .iter()
        .filter_map(|(id, p)| Some((id, p.start_plot?)))
        .filter(|(id, _)| Some(*id) != exclude)
        .min_by_key(|&(id, start)| {
            (
                s.board().geometry().distance(start, plot) + 2 * counts[id.index()],
                id,
            )
        })
        .map(|(id, _)| id)
}

// XP2 stock ChronologyIndex starts at 1 even for Ancient. The loop
// includes the player's current era, with two entries for that era.
// No player era (including a custom starting era) produces an empty pool.
fn fallback_era(era: Era, roll: impl FnOnce(usize) -> usize) -> Era {
    let current = era as usize + 1;
    let mut draw = roll(current * (current + 3) / 2);
    for (i, era) in [
        Era::Ancient,
        Era::Classical,
        Era::Medieval,
        Era::Renaissance,
    ]
    .into_iter()
    .enumerate()
    {
        let weight = current + 1 - i;
        if draw < weight {
            return era;
        }
        draw -= weight;
    }
    Era::Industrial
}

pub(crate) fn reveal(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, civic: CivicKind) {
    let Some(def) = r.archaeology else {
        return;
    };
    let water = civic == def.heritage;
    if !water && civic != def.history {
        return;
    }
    let data = w.state().archaeology();
    let generated = if water {
        data.sea_generated
    } else {
        data.land_generated
    };
    let resource = if water { def.shipwreck } else { def.antiquity };
    if !generated {
        generate(def, w, water);
    }
    // Resource placement updates every informed observer, including a city-state
    // sharing its suzerain's reveals. Later research only refreshes the researcher.
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        if id != actor
            && (generated
                || !w
                    .state()
                    .players()
                    .get(id)
                    .is_some_and(|p| p.alive && w.state().sees_resource(p, r.resource(resource))))
        {
            continue;
        }
        w.update_player_sight(id, |p, board, _| {
            for index in p.discovered.iter_ones() {
                if board.resource(PlotId::from_index(index)) == Some(resource) {
                    p.remembered[index].resource = resource;
                }
            }
        });
    }
}

fn generate(def: c6_rules::archaeology::Archaeology, w: &mut WorldMut<'_>, water: bool) {
    let s = w.state();
    let target = s
        .players()
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .count()
        * if water { 2 } else { 6 };
    let selected = candidates(s, water, target);
    let mut counts = vec![0; s.players().slot_count()];
    for record in selected.iter().filter_map(|c| c.record) {
        counts[record.actor.index()] += 1;
        if let Some((id, _)) = record.opponent {
            counts[id.index()] += 1;
        }
    }
    let mut sites = Vec::with_capacity(selected.len());
    for Candidate { plot, record, .. } in selected {
        let site = if let Some(mut rec) = record {
            rec.plot = plot;
            rec.era = rec.era.min(Era::Industrial);
            rec.opponent = rec.opponent.map(|(id, era)| (id, era.min(Era::Industrial)));
            rec
        } else {
            let Some(actor) = closest(w.state(), plot, &counts, None) else {
                continue;
            };
            let current = w.state().players().get(actor).unwrap().era;
            let era = fallback_era(current, |n| w.gameplay_rng().draw_index(n));
            let opponent = closest(w.state(), plot, &counts, Some(actor));
            counts[actor.index()] += 1;
            if let Some(id) = opponent {
                counts[id.index()] += 1;
            }
            Record {
                plot,
                actor,
                era,
                opponent: opponent.map(|id| (id, era)),
                source: if water {
                    Source::Shipwreck
                } else {
                    Source::Battle
                },
            }
        };
        sites.push(site);
        w.set_resource(plot, if water { def.shipwreck } else { def.antiquity });
    }
    w.edit_archaeology(|a| {
        if water {
            a.sea_generated = true;
        } else {
            a.land_generated = true;
        }
        a.moments
            .retain(|rec| (rec.source == Source::Shipwreck) != water);
        a.sites.extend(sites);
    });
}

#[test]
fn chronology_is_one_based_and_clamps_only_after_the_draw() {
    use Era::*;
    for (era, n) in [(Ancient, 2), (Classical, 5), (Future, 54)] {
        let choices: Vec<_> = (0..n)
            .map(|i| {
                fallback_era(era, |size| {
                    assert_eq!(size, n);
                    i
                })
            })
            .collect();
        match era {
            Ancient => assert_eq!(choices, [Ancient, Ancient]),
            Classical => assert_eq!(choices, [Ancient, Ancient, Ancient, Classical, Classical]),
            Future => assert_eq!(choices.iter().filter(|&&e| e == Industrial).count(), 20),
            _ => unreachable!(),
        }
    }
}
