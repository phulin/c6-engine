use c6_core::{EntityId, HexCoord, PlotId};
use crate::state::Board;

#[derive(Clone, Copy, Default)]
pub(super) struct Region {
    pub area: usize,
    pub score: u32,
    pub divisions: u32,
    pub west: i32,
    pub east: i32,
    pub south: i32,
    pub north: i32,
    pub chopped: [bool; 4],
}

impl Region {
    fn new(area: usize, c: HexCoord) -> Self {
        Self {
            area,
            west: c.x.into(),
            east: c.x.into(),
            south: c.y.into(),
            north: c.y.into(),
            ..Self::default()
        }
    }
    fn extend(&mut self, c: HexCoord, score: u32) {
        self.score += score;
        let (x, y) = (i32::from(c.x), i32::from(c.y));
        // Native AddAreaInfo extends only the first matching boundary.
        if x < self.west {
            self.west = x;
        } else if x > self.east {
            self.east = x;
        } else if y < self.south {
            self.south = y;
        } else if y > self.north {
            self.north = y;
        }
    }
    pub(super) fn plots<'a>(
        self,
        b: &'a Board,
        areas: &'a [usize],
    ) -> impl Iterator<Item = PlotId> + 'a {
        (self.south..=self.north)
            .flat_map(move |y| {
                (self.west..=self.east)
                    .filter_map(move |x| b.geometry().plot_at(x as u16, y as u16))
            })
            .filter(move |p| areas[p.index()] == self.area)
    }
    fn split(
        &mut self,
        b: &Board,
        areas: &[usize],
        fertility: &[u32],
        by_row: bool,
        percent: u32,
    ) -> Self {
        let target = self.score.wrapping_mul(percent) / 100;
        let mut slice = *self;
        let mut amount = 0u32;
        let (mut cursor, end) = if by_row {
            (self.south, self.north)
        } else {
            (self.west, self.east)
        };
        while amount < target && cursor < end {
            if by_row {
                slice.south = cursor;
                slice.north = cursor;
            } else {
                slice.west = cursor;
                slice.east = cursor;
            }
            amount += slice
                .plots(b, areas)
                .map(|p| fertility[p.index()])
                .sum::<u32>();
            cursor += 1;
        }
        let mut rest = Self {
            score: self.score.wrapping_sub(amount),
            chopped: [false; 4],
            ..*self
        };
        self.score = amount;
        if by_row {
            self.north = cursor - 1;
            self.chopped[3] = true;
            rest.south = cursor;
            rest.chopped[2] = true;
        } else {
            self.east = cursor - 1;
            self.chopped[1] = true;
            rest.west = cursor;
            rest.chopped[0] = true;
        }
        rest
    }
    fn divide(mut self, b: &Board, areas: &[usize], fertility: &[u32], output: &mut Vec<Self>) {
        let (children, quota) = match self.divisions {
            0 | 1 => {
                output.push(self);
                return;
            }
            2 => (2, 1),
            3 => (3, 1),
            4 => (2, 2),
            5 | 6 => (3, 2),
            7 | 8 => (2, 4),
            9 => (3, 3),
            10..=12 => (3, 4),
            13..=16 => (2, 8),
            17 | 18 => (3, 6),
            19 | 20 => (2, 10),
            21..=24 => (3, 8),
            _ => return,
        };
        self.divisions = quota;
        let by_row = self.north - self.south >= self.east - self.west;
        let mut rest = self.split(b, areas, fertility, by_row, 100 / children);
        self.divide(b, areas, fertility, output);
        if children == 3 {
            let end = rest.split(b, areas, fertility, by_row, 50);
            rest.divide(b, areas, fertility, output);
            end.divide(b, areas, fertility, output);
        } else {
            rest.divide(b, areas, fertility, output);
        }
    }
}

// Native sort has a different equal-score permutation from script table.sort.
// The Linux/x86 build finishes its median partitions at 28 entries with
// insertion sort, preserving the order of equal scores within each partition.
pub(super) fn order<T>(rows: &mut [T], score: impl Fn(&T) -> u32 + Copy) {
    fn partition<T>(rows: &mut [T], score: impl Fn(&T) -> u32 + Copy, depth: u32) {
        if rows.len() <= 28 || depth == 0 {
            return;
        }
        let mut values = [
            score(&rows[0]),
            score(&rows[rows.len() / 2]),
            score(rows.last().unwrap()),
        ];
        values.sort_unstable();
        let pivot = values[1];
        let (mut low, mut high) = (0, rows.len() - 1);
        loop {
            while score(&rows[low]) > pivot {
                low += 1;
            }
            while score(&rows[high]) < pivot {
                high -= 1;
            }
            if low >= high {
                break;
            }
            rows.swap(low, high);
            low += 1;
            high -= 1;
        }
        let (left, right) = rows.split_at_mut(low);
        partition(left, score, depth - 1);
        partition(right, score, depth - 1);
    }
    if rows.len() > 28 {
        partition(rows, score, 2 * rows.len().ilog2());
    }
    rows.sort_by_key(|r| std::cmp::Reverse(score(r)));
}

pub(super) struct Regions {
    pub area: Vec<usize>,
    pub major: Vec<Region>,
    pub minor: Vec<Region>,
}
impl Regions {
    pub fn new(b: &Board, scores: &[u32], minimum: (u32, u32), majors: usize) -> Self {
        let mut land = vec![usize::MAX; b.plot_count()];
        let mut queue = Vec::new();
        let mut area = land.clone();
        let mut keys = Vec::new();
        let mut all: Vec<Region> = Vec::new();
        for (i, &score) in scores.iter().enumerate() {
            let p = PlotId::from_index(i);
            let continent = b.continent(p);
            if continent == 0 {
                continue;
            }
            if land[i] == usize::MAX {
                // A landmass spans connected tiles of the same water class,
                // regardless of mountains or continent borders.
                queue.clear();
                queue.push(p);
                land[i] = i;
                let mut j = 0;
                while j < queue.len() {
                    for n in super::neighbors(b, queue[j]) {
                        if land[n.index()] == usize::MAX
                            && b.terrain(n).is_water() == b.terrain(p).is_water()
                        {
                            land[n.index()] = i;
                            queue.push(n);
                        }
                    }
                    j += 1;
                }
            }
            let key = (land[i], continent);
            let k = keys.iter().position(|v| *v == key).unwrap_or_else(|| {
                keys.push(key);
                all.push(Region::new(all.len(), b.geometry().coord(p)));
                keys.len() - 1
            });
            all[k].extend(b.geometry().coord(p), score);
            area[i] = k;
        }
        order(&mut all, |v| v.score);
        let (mut major, minor) = all
            .into_iter()
            .filter(|r| r.score >= minimum.1)
            .partition(|r| r.score >= minimum.0);
        allocate(&mut major, b, &area, scores, majors);
        Self { area, major, minor }
    }

    pub fn minors(
        &mut self,
        s: &crate::state::GameState,
        scores: &[u32],
        starts: &[PlotId],
        minors: usize,
    ) {
        let b = s.board();
        self.minor.append(&mut self.major);
        for region in &mut self.minor {
            region.divisions = 0;
            region.score = region
                .plots(b, &self.area)
                .map(|p| super::fertility::weighted(s, scores[p.index()], p, None, starts, true))
                .sum();
        }
        // The division targets use distance penalties, but individual
        // rows are still chopped by their unpenalized fertility.
        allocate(&mut self.minor, b, &self.area, scores, minors);
    }
}

fn allocate(regions: &mut Vec<Region>, b: &Board, area: &[usize], scores: &[u32], count: usize) {
    if regions.is_empty() {
        return;
    }
    for _ in 0..count {
        order(regions, |r| r.score / (r.divisions + 1));
        regions[0].divisions += 1;
    }
    let initial = std::mem::take(regions);
    for r in initial {
        r.divide(b, area, scores, regions);
    }
    order(regions, |r| r.score);
}
