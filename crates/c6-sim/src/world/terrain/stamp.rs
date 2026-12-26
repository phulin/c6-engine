//! Continent identities are shuffled independently of landmass geometry.
//! Nonzero board identifiers store the one-based database row.
use super::super::{MapSettings, landscape::neighbors};
use c6_core::{EntityId, PlotId};
use c6_rules::Terrain;
use c6_state::{Board, WorldMut};

const CONTINENTS: usize = 43;
const EMPTY: u8 = 254;
const INTERIOR: u8 = 255;

struct Area {
    plots: Vec<usize>,
    mountains: bool,
    parts: usize,
}

impl Area {
    fn size(&self) -> usize {
        self.plots.len()
    }
    fn weight(&self) -> f32 {
        self.size() as f32 / self.parts as f32
    }
    fn centroid(&self, b: &Board) -> Option<usize> {
        let g = b.geometry();
        let n = self.size() as i32;
        let mut q = 0;
        let mut r = 0;
        for &p in &self.plots {
            let c = g.coord(PlotId::from_index(p));
            q += i32::from(c.x) - i32::from(c.y) / 2;
            r += i32::from(c.y);
        }
        let y = r / n;
        let mut x = q / n + y / 2;
        if g.wrap_x() {
            x = x.rem_euclid(i32::from(g.width()));
        }
        g.plot_at(u16::try_from(x).ok()?, y as u16)
            .map(|p| p.index())
    }
}

fn areas(b: &Board) -> (Vec<Area>, Vec<usize>) {
    let mut seen = vec![false; b.plot_count()];
    let mut land = Vec::new();
    let mut lakes = Vec::new();
    for start in 0..seen.len() {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let t = b.terrain(PlotId::from_index(start));
        let mountains = t == Terrain::Mountain;
        let mut plots = vec![start];
        let mut next = 0;
        while next < plots.len() {
            for q in neighbors(b, PlotId::from_index(plots[next])) {
                let terrain = b.terrain(q);
                if !seen[q.index()]
                    && terrain.is_water() == t.is_water()
                    && (terrain == Terrain::Mountain) == mountains
                {
                    seen[q.index()] = true;
                    plots.push(q.index());
                }
            }
            next += 1;
        }
        if !t.is_water() {
            land.push(Area {
                plots,
                mountains,
                parts: 1,
            });
        } else if plots.len() <= 9 {
            lakes.extend(plots);
        }
    }
    (land, lakes)
}

fn edge(b: &Board, i: usize, marks: &[u8], target: u8) -> bool {
    neighbors(b, PlotId::from_index(i)).any(|p| marks[p.index()] == target)
}

fn fill(b: &Board, marks: &mut [u8], seeds: &mut Vec<usize>, target: u8) {
    let mut next = 0;
    while next < seeds.len() {
        let i = seeds[next];
        next += 1;
        let adjacent = b.geometry().neighbors_raw(PlotId::from_index(i));
        // The native flood fill uses HEXVec translations in ring order.
        for d in [0, 4, 2, 3, 1, 5] {
            let p = adjacent[d];
            if p.is_some() && marks[p.index()] == target {
                marks[p.index()] = marks[i];
                seeds.push(p.index());
            }
        }
    }
}

fn split(b: &Board, area: &Area, out: &mut [u8], count: &mut u8) {
    let mut marks = vec![EMPTY; b.plot_count()];
    for &p in &area.plots {
        marks[p] = INTERIOR;
    }
    for i in 0..marks.len() {
        if marks[i] == EMPTY
            && !b.terrain(PlotId::from_index(i)).is_water()
            && neighbors(b, PlotId::from_index(i))
                .filter(|p| marks[p.index()] == INTERIOR)
                .count()
                >= 5
        {
            marks[i] = 0;
        }
    }
    for m in marks.iter_mut() {
        if *m == 0 {
            *m = INTERIOR;
        }
    }
    let mut seeds = Vec::new();
    let mut centers = Vec::new();
    // Repeated boundary floods select their last visited interior cell.
    // Earlier centers join the boundary as seeds on each successive pass.
    let mut temp = marks.clone();
    while centers.len() < area.parts {
        temp.copy_from_slice(&marks);
        seeds.clear();
        for i in 0..marks.len() {
            if marks[i] == INTERIOR && edge(b, i, &marks, EMPTY) {
                temp[i] = 0;
                seeds.push(i);
            }
        }
        for &i in &centers {
            temp[i] = 0;
            seeds.push(i);
        }
        fill(b, &mut temp, &mut seeds, INTERIOR);
        let Some(&center) = seeds.last() else { break };
        if centers.contains(&center) {
            break;
        }
        centers.push(center);
    }
    if centers.is_empty() {
        claim(area, out, count);
        return;
    }
    for (i, &center) in centers.iter().enumerate() {
        marks[center] = *count + i as u8;
    }
    *count += centers.len() as u8;
    fill(b, &mut marks, &mut centers, INTERIOR);
    for (i, &mark) in marks.iter().enumerate() {
        if mark < EMPTY {
            out[i] = mark;
        }
    }
}
fn claim(area: &Area, out: &mut [u8], count: &mut u8) {
    if !area.mountains {
        for &p in &area.plots {
            out[p] = *count;
        }
        *count += 1;
    }
}

fn tag(b: &Board, desired: usize) -> Vec<u8> {
    let (mut areas, lakes) = areas(b);
    let mut marks = vec![EMPTY; b.plot_count()];
    let total = areas.iter().map(|a| a.size()).sum::<usize>();
    let mut cutoff = total / desired / 3;
    areas.sort_by_key(|a| std::cmp::Reverse(a.size()));
    if areas.first().is_none_or(|a| a.size() < cutoff) {
        let Some(nth) = areas.get(desired - 1) else {
            return marks;
        };
        cutoff = nth.size();
    }
    let mut used = areas.iter().take_while(|a| a.size() > cutoff).count();
    let selected = used.clamp(1, desired);
    if areas.is_empty() {
        return marks;
    }
    while used < desired {
        areas[0].parts += 1;
        used += 1;
        for i in 1..selected {
            if areas[i - 1].weight() > areas[i].weight() {
                break;
            }
            areas.swap(i - 1, i);
        }
    }
    let mut count = 0;
    for area in &areas[..selected] {
        if area.parts > 1 {
            split(b, area, &mut marks, &mut count);
        } else {
            claim(area, &mut marks, &mut count);
        }
    }
    let mut seeds = Vec::new();
    let mut temp = marks.clone();
    if areas[selected..].iter().any(|a| !a.mountains) {
        // Island centroids are assigned by the nearest passable part
        // of a continent, even if padding claimed adjacent mountains.
        for (i, m) in temp.iter_mut().enumerate() {
            if *m != EMPTY && !b.is_passable_land(PlotId::from_index(i)) {
                *m = EMPTY;
            }
        }
        for index in 0..count {
            for i in 0..temp.len() {
                if temp[i] == index && edge(b, i, &temp, EMPTY) {
                    seeds.push(i);
                }
            }
        }
        fill(b, &mut temp, &mut seeds, EMPTY);
        for area in &areas[selected..] {
            if !area.mountains
                && let Some(center) = area.centroid(b)
            {
                for &p in &area.plots {
                    marks[p] = temp[center];
                }
            }
        }
    }
    // Final expansion includes every marked tile in plot order. Only
    // unassigned land and small inland water bodies retain its labels.
    temp.copy_from_slice(&marks);
    seeds.clear();
    for i in 0..marks.len() {
        if marks[i] < EMPTY && edge(b, i, &marks, EMPTY) {
            seeds.push(i);
        }
    }
    fill(b, &mut temp, &mut seeds, EMPTY);
    for area in areas {
        for p in area.plots {
            marks[p] = temp[p];
        }
    }
    for p in lakes {
        marks[p] = temp[p];
    }
    marks
}

pub(super) fn assign(world: &mut WorldMut<'_>, settings: MapSettings) {
    let mut names = std::array::from_fn::<_, CONTINENTS, _>(|i| i as u8 + 1);
    world.map_rng().shuffle(&mut names);
    let marks = tag(world.state().board(), usize::from(settings.continents));
    for (i, m) in marks.into_iter().enumerate() {
        if let Some(&id) = names.get(m as usize) {
            world.set_continent(PlotId::from_index(i), id);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::super::MapSize;
    use super::*;
    use c6_state::{DeltaLog, GameState};
    #[test]
    fn single_continent_claims_islands_lakes_and_impassable_peaks_but_not_ocean() {
        let mut state = GameState::new(1, 17, 100, Board::new(20, 12, true, Terrain::Ocean), 0);
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        for y in 2..10 {
            for x in 1..9 {
                w.set_terrain(PlotId::from_index(y * 20 + x), Terrain::Grassland, false);
            }
        }
        let pond = PlotId::from_index(124);
        let island = PlotId::from_index(136);
        let peak = PlotId::from_index(164);
        w.set_terrain(pond, Terrain::Coast, false);
        w.set_terrain(island, Terrain::Plains, false);
        w.set_terrain(peak, Terrain::Mountain, false);
        assign(&mut w, MapSettings::stock(MapSize::Duel));
        let b = state.board();
        let c = b.continent(PlotId::from_index(122));
        assert_eq!(
            c,
            1 + ((17u32.wrapping_mul(1_103_515_245).wrapping_add(12345) >> 16) * 43 >> 16) as u8
        );
        for p in [pond, island, peak] {
            assert_eq!(b.continent(p), c);
        }
        assert_eq!(b.continent(PlotId::from_index(0)), 0);
        assert_eq!(state.rng().map.call_count(), 43);
    }
    #[test]
    fn one_landmass_splits_interior_centers_and_retains_seam_connectivity() {
        let mut state = GameState::new(1, 17, 100, Board::new(24, 12, true, Terrain::Ocean), 0);
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        for y in 2..10 {
            for x in 0..24 {
                if x < 7 || x >= 14 {
                    w.set_terrain(PlotId::from_index(y * 24 + x), Terrain::Plains, false);
                }
            }
        }
        assign(&mut w, MapSettings::stock(MapSize::Small));
        let b = state.board();
        let mut counts = [0; 44];
        for p in (0..288).map(PlotId::from_index) {
            counts[b.continent(p) as usize] += 1;
        }
        assert_eq!(counts[0], 288 - 17 * 8);
        assert_eq!(counts[1..].iter().filter(|&&n| n > 0).count(), 3);
        assert!((2..10).any(|y| b.continent(PlotId::from_index(y * 24))
            == b.continent(PlotId::from_index(y * 24 + 23))));
    }
}
