//! XP2 territory labels are independent of continents and barbarian regions.
//! Generation freezes the boundaries. A major's first unit sight names
//! the entire territory, including tiles the major hasn't seen.
use super::{MapSize, landscape};
use crate::WorldMut;
use crate::state::Board;
use c6_core::{EntityId, PlayerId, PlotId};
use c6_rules::{NamePool, Terrain, TerritoryClass as Class};

struct Labels {
    size: MapSize,
    ids: Vec<u16>,
    classes: Vec<(Class, bool, Option<usize>)>,
}

impl Labels {
    fn add(&mut self, plots: &[usize], class: Class, counted: usize) {
        // Maps_XP2 plot thresholds in map-size order.
        let minimum = match class {
            Class::Lake => 1,
            Class::Sea => [3, 4, 4, 5, 5, 6][self.size as usize],
            Class::Ocean => [6, 8, 8, 10, 10, 12][self.size as usize],
            Class::Desert | Class::Mountain => [3, 3, 4, 4, 5, 5][self.size as usize],
            _ => usize::MAX,
        };
        self.classes.push((
            class,
            counted >= minimum,
            (counted != plots.len()).then(|| plots[0]),
        ));
        let id = u16::try_from(self.classes.len()).unwrap();
        for &i in plots {
            self.ids[i] = id;
        }
    }
}

// Wave fronts in grid order. For tied claims the host visits NE, W,
// SE, SW, E, NW. The final ocean merge has its own clockwise order.
struct Grid<'a> {
    board: &'a Board,
    marks: Vec<i32>,
}

const OUT: i32 = -1;
const OPEN: i32 = -2;
const SHELF: i32 = -3;
const DEEP: i32 = -4;
const RIM: i32 = -5;
const SEA: i32 = -6;

impl Grid<'_> {
    fn adjacent(&self, i: usize) -> [PlotId; 6] {
        self.board.geometry().neighbors_raw(PlotId::from_index(i))
    }

    fn edge(&mut self, from: i32, near: i32, mark: i32) -> Vec<usize> {
        let mut seeds = Vec::new();
        for i in 0..self.marks.len() {
            if self.marks[i] == from
                && self
                    .adjacent(i)
                    .iter()
                    .any(|p| p.is_some() && self.marks[p.index()] == near)
            {
                self.marks[i] = mark;
                seeds.push(i);
            }
        }
        seeds
    }

    // Multi-source flood. Terminal cells of the wave are the candidates
    // for ocean cores and, on the second pass, short-distance merges.
    fn expand(
        &mut self,
        mut front: Vec<usize>,
        through: i32,
        depth: usize,
        mut terminal: impl FnMut(usize, usize),
    ) {
        let mut next = Vec::new();
        for distance in 0..depth {
            if front.is_empty() {
                break;
            }
            for &i in &front {
                let before = next.len();
                let neighbors = self.adjacent(i);
                for d in [0, 4, 2, 3, 1, 5] {
                    let p = neighbors[d];
                    if p.is_some() && self.marks[p.index()] == through {
                        self.marks[p.index()] = self.marks[i];
                        next.push(p.index());
                    }
                }
                if distance > 0 && before == next.len() {
                    terminal(i, distance);
                }
            }
            std::mem::swap(&mut front, &mut next);
            next.clear();
        }
    }

    fn component(&mut self, start: usize, into: i32) -> Vec<usize> {
        let from = std::mem::replace(&mut self.marks[start], into);
        debug_assert_ne!(from, into);
        let mut cells = vec![start];
        let mut pos = 0;
        while pos < cells.len() {
            for p in self.adjacent(cells[pos]) {
                if p.is_some() && self.marks[p.index()] == from {
                    self.marks[p.index()] = into;
                    cells.push(p.index());
                }
            }
            pos += 1;
        }
        cells
    }

    fn groups(&mut self, from: i32, minimum: usize, small: i32, mut mark: impl FnMut() -> i32) {
        for i in 0..self.marks.len() {
            if self.marks[i] != from {
                continue;
            }
            let group = self.component(i, OUT);
            let to = if group.len() < minimum { small } else { mark() };
            for i in group {
                self.marks[i] = to;
            }
            // IDs here start at 1. The native byte marks run from 0 through 248.
            if from == SEA && to == 249 {
                break;
            }
        }
    }

    fn collect(&mut self, class: Class, labels: &mut Labels) {
        for i in 0..self.marks.len() {
            if self.marks[i] >= 0 {
                let cells = self.component(i, OUT);
                labels.add(&cells, class, cells.len());
            }
        }
    }

    fn water(&mut self, plots: &[usize], labels: &mut Labels) {
        self.marks.fill(OUT);
        for &i in plots {
            self.marks[i] = OPEN;
        }
        // Erode three rings from the shore. Restore three out from
        // substantial deep basins, then resolve the two-tile overlap.
        let shore = self.edge(OPEN, OUT, SHELF);
        self.expand(shore, OPEN, 2, |_, _| {});
        self.groups(OPEN, 5, SHELF, || DEEP);
        let rim = self.edge(SHELF, DEEP, RIM);
        self.expand(rim, SHELF, 2, |_, _| {});
        let overlap = self.edge(RIM, SHELF, OPEN);
        self.expand(overlap, SHELF, 1, |_, _| {});
        self.groups(SHELF, 5, OPEN, || SEA);
        let mut sources = self.edge(RIM, OPEN, RIM);
        sources.extend(self.edge(SEA, OPEN, SEA));
        self.expand(sources, OPEN, usize::MAX, |_, _| {});

        // Split the shallow basins away from their coastline first.
        self.edge(SEA, OUT, SHELF);
        let mut count = 0;
        self.groups(SEA, 3, SHELF, || {
            count += 1;
            count
        });
        let mut seeds = Vec::new();
        for id in 1..=count {
            seeds.extend(self.edge(id, SHELF, id));
        }
        self.expand(seeds, SHELF, usize::MAX, |_, _| {});
        self.collect(Class::Sea, labels);
        for &i in plots {
            if self.marks[i] == SHELF {
                let cells = self.component(i, OUT);
                labels.add(&cells, Class::Sea, cells.len());
            }
        }

        // Ice obstructs the distance calculation but is restored before
        // spreading out from the deep-water cores.
        let mut basin = Vec::new();
        for &i in plots {
            if !matches!(self.marks[i], OUT | SEA) {
                basin.push(i);
                self.marks[i] = if self.board.is_impassable(PlotId::from_index(i)) {
                    1
                } else {
                    OPEN
                };
            }
        }
        if basin.is_empty() {
            return;
        }
        let mut seeds = self.edge(OPEN, OUT, 0);
        seeds.extend(self.edge(OPEN, 1, 0));
        let mut ends = Vec::new();
        self.expand(seeds, OPEN, usize::MAX, |i, d| ends.push((i, d)));
        if ends.is_empty() {
            let sea: Vec<_> = basin
                .iter()
                .copied()
                .filter(|&i| self.marks[i] == 0)
                .collect();
            labels.add(&sea, Class::Sea, sea.len());
            for i in sea {
                self.marks[i] = OUT;
            }
        } else {
            for &i in &basin {
                self.marks[i] = OPEN;
            }
            for (i, d) in ends.drain(..) {
                if d >= 4 {
                    self.marks[i] = 0;
                }
            }
            let mut id = 0;
            self.groups(0, 1, OUT, || {
                id += 1;
                id
            });
            let seeds = self
                .marks
                .iter()
                .enumerate()
                .filter_map(|(i, &v)| (v > 0).then_some(i))
                .collect();
            self.expand(seeds, OPEN, usize::MAX, |i, d| {
                if d <= 2 {
                    ends.push((i, d))
                }
            });
            for (i, _) in ends {
                let keep = self.marks[i];
                let neighbors = self.adjacent(i);
                for d in [0, 5, 4, 3, 2, 1] {
                    let p = neighbors[d];
                    if p.is_some() && self.marks[p.index()] > 0 && self.marks[p.index()] != keep {
                        self.component(p.index(), keep);
                    }
                }
            }
            self.collect(Class::Ocean, labels);
        }
    }
}

fn partition(b: &Board, size: MapSize) -> Labels {
    let mut labels = Labels {
        size,
        ids: vec![0; b.plot_count()],
        classes: Vec::new(),
    };
    let mut grid = Grid {
        board: b,
        marks: vec![OUT; b.plot_count()],
    };
    let mut waters = Vec::new();
    for area in landscape::areas(b) {
        if b.terrain(PlotId::from_index(area[0])).is_water() {
            if area.len() <= 9 {
                labels.add(&area, Class::Lake, area.len());
            } else {
                waters.push(area);
            }
        }
    }
    waters.sort_by_key(|a| std::cmp::Reverse(a.len()));
    for area in waters {
        grid.water(&area, &mut labels);
    }
    for (i, mark) in grid.marks.iter_mut().enumerate() {
        let terrain = b.terrain(PlotId::from_index(i));
        *mark = if labels.ids[i] != 0 {
            OUT
        } else if terrain.is_water() {
            Terrain::Ocean as i32
        } else {
            terrain as i32
        };
    }
    for i in 0..grid.marks.len() {
        if grid.marks[i] == OUT {
            continue;
        }
        let class = match b.terrain(PlotId::from_index(i)) {
            Terrain::Grassland => Class::Grassland,
            Terrain::Plains => Class::Plains,
            Terrain::Snow => Class::Snow,
            Terrain::Tundra => Class::Tundra,
            Terrain::Desert => Class::Desert,
            Terrain::Mountain => Class::Mountain,
            Terrain::Ocean | Terrain::Coast => Class::Ocean,
        };
        let cells = grid.component(i, OUT);
        labels.add(&cells, class, cells.len() - 1);
    }
    labels
}

pub(super) fn assign(w: &mut WorldMut<'_>, size: MapSize) {
    let labels = partition(w.state().board(), size);
    w.assign_territories(labels.ids, labels.classes);
}

pub(crate) fn discover(w: &mut WorldMut<'_>, actor: PlayerId, p: PlotId) {
    w.discover_hazards(actor, p);
    if let Some(t) = w
        .board()
        .territory(p)
        .filter(|t| t.nameable && t.name.is_none())
        && let Some(name) = choose_name(w, actor, NamePool::Territory(t.class))
    {
        w.name_territory(p, actor, name);
    }
}

pub(crate) fn choose_name(w: &mut WorldMut<'_>, actor: PlayerId, pool: NamePool) -> Option<u16> {
    let s = w.state();
    let r = s.rules();
    let hazards = &s.climate().disasters;
    let mut free = vec![true; usize::from(pool.count())];
    match pool {
        NamePool::Territory(class) => {
            for t in s.board().territories().iter().filter(|t| t.class == class) {
                if let Some((name, _)) = t.name {
                    free[usize::from(name)] = false;
                }
            }
        }
        NamePool::River => {
            for river in &hazards.rivers {
                if let Some(name) = river.name.index() {
                    free[usize::from(name)] = false;
                }
            }
        }
        NamePool::Volcano => {
            for v in &hazards.volcanoes {
                if let Some(name) = v.name.index() {
                    free[usize::from(name)] = false;
                }
            }
        }
    }
    let civ = r
        .leader(s.players().get(actor)?.leader)
        .map(|d| d.civilization);
    let mut choices: Vec<_> = civ
        .map_or(&[][..], |c| pool.preferred(c))
        .iter()
        .copied()
        .filter(|&n| free[usize::from(n)])
        .collect();
    if choices.is_empty() {
        for (_, player) in s.players().iter() {
            if player.kind == crate::state::PlayerKind::Major
                && let Some(d) = r.leader(player.leader)
                && Some(d.civilization) != civ
            {
                for &name in pool.preferred(d.civilization) {
                    free[usize::from(name)] = false;
                }
            }
        }
        choices.extend((0..pool.count()).filter(|&n| free[usize::from(n)]));
    }
    (!choices.is_empty()).then(|| choices[w.draw_gameplay_index(choices.len())])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::GameState;

    #[test]
    fn geography_wraps_land_and_distinguishes_lakes_from_narrow_seas() {
        let mut state = GameState::new(
            Board::new(20, 12, true, Terrain::Grassland),
            Default::default(),
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        for i in [38, 39, 20, 21] {
            w.set_terrain(PlotId::new(i), Terrain::Desert, false);
        }
        for i in 46..49 {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
        for i in (80..89).chain(140..150) {
            w.set_terrain(PlotId::new(i), Terrain::Coast, false);
        }
        let labels = partition(state.board(), MapSize::Duel);
        assert_eq!(labels.classes.len(), 5);
        assert_eq!(labels.ids[20], labels.ids[38]);
        let class = |i: usize| labels.classes[usize::from(labels.ids[i]) - 1].0;
        assert_eq!(class(20), Class::Desert);
        assert_eq!(class(46), Class::Mountain);
        assert!(!labels.classes[usize::from(labels.ids[46]) - 1].1);
        assert_eq!(class(0), Class::Grassland);
        assert_eq!(class(80), Class::Lake);
        assert_eq!(class(140), Class::Sea);
    }

    #[test]
    fn geography_river_names_are_unique_and_exhaustion_does_not_draw() {
        let mut state = crate::world::generate(Default::default()).unwrap();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let actor = PlayerId::new(0);
        let plot = PlotId::new(21);
        w.set_river(plot, c6_core::Direction::East);
        for id in 1000..=1000 + u32::from(NamePool::River.count()) {
            w.add_river_bank(plot, id);
        }
        w.discover_hazards(actor, plot);
        let rivers = &w.state().climate().disasters.rivers;
        let names: Vec<_> = rivers.iter().filter_map(|r| r.name.index()).collect();
        assert!(!names.is_empty());
        assert_eq!(
            names.len(),
            names
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
        );
        assert!(!rivers.last().unwrap().name.is_named());
        let calls = w.state().rng().gameplay.call_count();
        w.discover_hazards(actor, plot);
        assert_eq!(w.state().rng().gameplay.call_count(), calls);
    }

    #[test]
    fn geography_exhausted_preference_reserves_other_civilizations_names() {
        use c6_rules::Leader;
        let mut s = crate::world::generate(crate::MatchConfig {
            roster: crate::Roster {
                leaders: &[Leader::Trajan, Leader::QinShiHuang],
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let mut indices = vec![0; w.state().board().plot_count()];
        for i in 1..=55 {
            indices[i] = i as u16;
        }
        w.set_territories(indices, vec![Class::Desert; 55]);
        let start = w.state().rng().gameplay.call_count();
        for i in 1..=54 {
            discover(&mut w, PlayerId::new(0), PlotId::new(i));
        }
        let rows = w.state().board().territories();
        assert_eq!(rows[0].name, Some((0, PlayerId::new(0))));
        assert!(
            rows[..53]
                .iter()
                .all(|t| !matches!(t.name, Some((13 | 44, _))))
        );
        assert_eq!(rows[53].name, None);
        assert_eq!(w.state().rng().gameplay.call_count(), start + 53);
        for i in 54..=55 {
            discover(&mut w, PlayerId::new(1), PlotId::new(i));
        }
        let mut last = w.state().board().territories()[53..]
            .iter()
            .map(|t| t.name.unwrap().0)
            .collect::<Vec<_>>();
        last.sort_unstable();
        assert_eq!(last, [13, 44]);
    }
}
