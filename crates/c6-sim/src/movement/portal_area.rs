//! Areas are partitioned by water and impassability. Only the first
//! plot's mountain status qualifies the area for portal connections.
use c6_core::{BitSet, HexGeometry, PlotId};

#[derive(Clone, Copy)]
pub(super) enum Terrain {
    Entrance,
    Barrier { mountain: bool, tunnel: bool },
    Other,
}

/// Enumerate a known impassable land component. Unknown ground must
/// never be classified as a barrier merely because movement rejects it.
pub(super) fn exits(
    g: &HexGeometry,
    start: PlotId,
    seen: &mut BitSet,
    open: &mut Vec<PlotId>,
    entrances: &mut Vec<PlotId>,
    inspect: impl Fn(PlotId) -> Terrain,
) {
    open.clear();
    entrances.clear();
    if !seen.insert(start.index()) {
        return;
    }
    let mut first = start;
    open.push(start);
    let mut cursor = 0;
    while cursor < open.len() {
        let p = open[cursor];
        cursor += 1;
        first = first.min(p);
        let active = matches!(inspect(p), Terrain::Barrier { tunnel: true, .. });
        for n in g.neighbors_raw(p) {
            if n.is_none() {
                continue;
            }
            match inspect(n) {
                Terrain::Barrier { .. } if seen.insert(n.index()) => open.push(n),
                Terrain::Entrance if active => entrances.push(n),
                _ => {}
            }
        }
    }
    if !matches!(inspect(first), Terrain::Barrier { mountain: true, .. }) {
        open.clear();
        entrances.clear();
        return;
    }
    entrances.sort_unstable();
    entrances.dedup();
}

struct Entrance {
    plot: PlotId,
    sources: Vec<(PlotId, PlotId)>,
    exits: Vec<PlotId>,
}

impl Entrance {
    fn connect(&mut self, p: PlotId) {
        if !self.exits.contains(&p) {
            self.exits.push(p);
        }
    }
}

/// Portal rows use dense iteration and swap removal. Adding the first
/// link between two entrances appends a destination to both rows.
/// Replay only observed sources and entrances. Absent a visible link,
/// remembered destinations keep their geometry order, independent of
/// construction, removal and repair outside this observer's sight.
pub(super) fn order(
    g: &HexGeometry,
    changes: impl Iterator<Item = (PlotId, bool)>,
    areas: &[(PlotId, PlotId)],
    entrance: impl Fn(PlotId) -> bool,
    portals: &mut [Vec<PlotId>],
) {
    let mut rows = Vec::<Entrance>::new();
    for (source, active) in changes {
        let Some(&(_, area)) = areas.iter().find(|&&(p, _)| p == source) else {
            continue;
        };
        for plot in g.neighborhood(source, 1).skip(1).filter(|&p| entrance(p)) {
            let i = match rows.iter().position(|e| e.plot == plot) {
                Some(i) => i,
                None if active => {
                    rows.push(Entrance {
                        plot,
                        sources: Vec::new(),
                        exits: Vec::new(),
                    });
                    rows.len() - 1
                }
                None => continue,
            };
            if active {
                rows[i].sources.push((source, area));
            } else {
                rows[i].sources.retain(|&(p, _)| p != source);
            }
            for j in 0..rows.len() {
                let peer = rows[j].plot;
                if i == j || g.is_adjacent(plot, peer) {
                    continue;
                }
                let shared = rows[i]
                    .sources
                    .iter()
                    .any(|&(_, a)| rows[j].sources.iter().any(|&(_, b)| a == b));
                if active && shared {
                    rows[i].connect(peer);
                    rows[j].connect(plot);
                } else if !active && !shared {
                    rows[i].exits.retain(|&p| p != peer);
                    rows[j].exits.retain(|&p| p != plot);
                }
            }
            if rows[i].sources.is_empty() {
                rows.swap_remove(i);
            }
        }
    }
    for mut row in rows {
        let destinations = &mut portals[row.plot.index()];
        row.exits.retain(|p| destinations.contains(p));
        let mut it = row.exits.iter();
        for p in destinations {
            if row.exits.contains(p) {
                *p = *it.next().unwrap();
            }
        }
    }
}

#[test]
fn first_impassable_land_plot_determines_the_whole_area() {
    let g = HexGeometry::new(8, 4, false);
    for (first, middle, expected) in [
        (false, true, false),
        (true, false, true),
        (true, true, true),
    ] {
        let mut ends = Vec::new();
        exits(
            &g,
            PlotId::new(12),
            &mut BitSet::new(g.plot_count()),
            &mut Vec::new(),
            &mut ends,
            |p| match p.index() {
                8 | 13 => Terrain::Entrance,
                9..=12 => Terrain::Barrier {
                    mountain: match p.index() {
                        9 => first,
                        11 => middle,
                        _ => true,
                    },
                    tunnel: matches!(p.index(), 10 | 12),
                },
                _ => Terrain::Other,
            },
        );
        assert_eq!(ends.contains(&PlotId::new(13)), expected);
    }
}
