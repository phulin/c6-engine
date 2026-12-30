//! Areas are partitioned by water and impassability. Only the first
//! plot's mountain status qualifies the area for portal connections.
use c6_core::{BitSet, HexGeometry, PlotId};

#[derive(Clone, Copy)]
pub(crate) enum Terrain {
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

/// The same ordered links serve movement and trade. The caller supplies
/// terrain from the appropriate observation and its own exit eligibility.
/// Trade can traverse a link in one leg, just as a formation crosses it in
/// a single step. Neither search moves onto the mountain improvement.
#[derive(Default, Clone, Debug)]
pub(crate) struct Links {
    seen: BitSet,
    pending: Vec<PlotId>,
    entrances: Vec<PlotId>,
    pub(super) rows: Vec<Vec<PlotId>>,
}

impl Links {
    pub(crate) fn exits(&self, p: PlotId) -> &[PlotId] {
        self.rows.get(p.index()).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn build(
        &mut self,
        r: &c6_rules::CompiledRules,
        b: &crate::state::Board,
        sources: impl Iterator<Item = PlotId>,
        visible: Option<&BitSet>,
        inspect: impl Fn(PlotId) -> Terrain,
        allowed: impl Fn(PlotId) -> bool,
    ) -> u32 {
        let g = b.geometry();
        let mut sources = sources.peekable();
        if sources.peek().is_none() {
            self.rows.clear();
            return 0;
        }
        if self.seen.len() != b.plot_count() {
            self.seen = BitSet::new(b.plot_count());
        } else {
            self.seen.clear();
        }
        self.rows.resize_with(b.plot_count(), Vec::new);
        for row in &mut self.rows {
            row.clear();
        }
        let changes = || {
            b.mountain_changes().filter(|&(p, k, _)| {
                visible.is_none_or(|bits| bits.contains(p.index())) && r.improvement(k).tunnel
            })
        };
        let mut max_span = 0;
        let mut areas = Vec::new();
        for start in sources.chain(changes().map(|(p, _, _)| p)) {
            if !matches!(inspect(start), Terrain::Barrier { mountain: true, .. }) {
                continue;
            }
            exits(
                g,
                start,
                &mut self.seen,
                &mut self.pending,
                &mut self.entrances,
                &inspect,
            );
            areas.extend(self.pending.iter().map(|&p| (p, start)));
            for &p in &self.entrances {
                for &n in &self.entrances {
                    if n != p
                        && !g.is_adjacent(p, n)
                        && allowed(n)
                        && !self.rows[p.index()].contains(&n)
                    {
                        self.rows[p.index()].push(n);
                        max_span = max_span.max(g.distance(p, n));
                    }
                }
            }
        }
        order(
            g,
            changes().map(|(p, _, on)| (p, on)),
            &areas,
            |p| {
                visible.is_none_or(|bits| bits.contains(p.index()))
                    && matches!(inspect(p), Terrain::Entrance)
            },
            &mut self.rows,
        );
        max_span
    }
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
