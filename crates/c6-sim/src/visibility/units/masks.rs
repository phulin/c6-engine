//! Sight at placement time. Bits run clockwise in the same order as unit_sight.
use super::*;
use c6_core::Direction;

pub(super) const RANGE: u32 = 4;
pub(super) const DISK: [u64; 5] = [0, 127, (1 << 19) - 1, (1 << 37) - 1, (1 << 61) - 1];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Mask {
    pub visible: u64,
    pub detected: u64,
}

#[derive(Clone, Debug)]
pub(super) struct Origin {
    pub plots: [PlotId; 61],
    clear: u64,
    regular: u64,
    through: u64,
    water: u64,
}

impl Origin {
    fn new(s: &GameState, origin: PlotId) -> Self {
        let b = s.board();
        let eye = elevation(s.rules(), b, s.districts(), origin);
        let mut out = Self {
            plots: [PlotId::NONE; 61],
            clear: 0,
            regular: 0,
            through: 0,
            water: 0,
        };
        let mut record = |i: usize, p: PlotId, visible: bool| {
            let bit = 1 << i;
            out.plots[i] = p;
            out.clear |= bit;
            if b.terrain(p).is_water() {
                out.water |= bit;
            }
            if visible {
                out.regular |= bit;
            }
        };
        record(0, origin, true);
        for (i, p) in b.geometry().neighbors_raw(origin).into_iter().enumerate() {
            if p.is_some() {
                record(i + 1, p, true);
            }
        }
        rays::walk::<true>(b, origin, RANGE, eye, |p| rays::level(b, p), record);
        out.through = out.clear & DISK[1];
        rays::walk::<true>(
            b,
            origin,
            RANGE,
            eye,
            |p| rays::elevation(b.terrain(p), b.is_hills(p)),
            |i, _, visible| out.through |= (visible as u64) << i,
        );
        out
    }

    pub fn sight(&self, r: &CompiledRules, source: Source) -> Mask {
        let def = r.unit(source.kind);
        let field = if def.flags.unobstructed_view {
            self.clear
        } else if source.through {
            self.through
        } else {
            self.regular
        };
        let visible = field & DISK[source.range as usize];
        let detection = self.detection(def);
        Mask {
            visible,
            detected: visible & detection,
        }
    }

    pub(super) fn detection(&self, def: &c6_rules::UnitDef) -> u64 {
        let mut detection = DISK[1];
        if def.flags.detects_concealed {
            detection |= match def.domain {
                c6_rules::Domain::Land => !self.water,
                c6_rules::Domain::Sea => self.water,
                c6_rules::Domain::Air => 0,
            };
        }
        detection
    }
}

impl Footprints {
    pub(in crate::visibility) fn init_origins(&mut self, s: &GameState) {
        let g = s.board().geometry();
        // Small cylinders can wrap two rays onto the same plot. Keep their
        // exact multiplicity in the explicit representation.
        if !g.wrap_x() || g.width() > 2 * RANGE as u16 + 1 {
            self.origins = (0..g.plot_count())
                .map(|i| Origin::new(s, PlotId::from_index(i)))
                .collect();
        }
    }

    pub(super) fn update_origins(&mut self, s: &GameState, edit: &geometry::Edit) {
        if self.origins.is_empty() {
            return;
        }
        match *edit {
            geometry::Edit::District(p) => self.origins[p.index()] = Origin::new(s, p),
            geometry::Edit::Terrain(p) | geometry::Edit::Feature(p) => {
                let terrain = matches!(edit, geometry::Edit::Terrain(_));
                // A feature never changes the observer's own eye height.
                if terrain {
                    self.origins[p.index()] = Origin::new(s, p);
                }
                let b = s.board();
                for i in BitMask64(self.origins[p.index()].clear & !1).iter_ones() {
                    let at = self.origins[p.index()].plots[i];
                    let target = &mut self.origins[at.index()];
                    let j = rays::opposite(i);
                    let eye = elevation(s.rules(), b, s.districts(), at);
                    rays::recast(b, &target.plots, eye, j, false, &mut target.regular);
                    if terrain {
                        target.water =
                            (target.water & !(1 << j)) | ((b.terrain(p).is_water() as u64) << j);
                        rays::recast(b, &target.plots, eye, j, true, &mut target.through);
                    }
                }
            }
        }
    }

    pub(super) fn mask(&self, r: &CompiledRules, src: Source) -> Option<Mask> {
        if src.range > RANGE || src.kind.is_none() {
            return None;
        }
        Some(self.origins.get(src.plot.index())?.sight(r, src))
    }
}

// Translate eight offsets at a time between adjacent origins. Derive the
// permutation from the same ordered rings as the masks on an unclipped disk.
type Translation = [[u64; 256]; 8];
const fn translations() -> [Translation; 6] {
    // Axial offsets. The second and later rings start one step past NW.
    let dirs = [(0, 1), (1, 0), (1, -1), (0, -1), (-1, 0), (-1, 1)];
    let mut slots = [0i32; 61];
    let mut n = 1;
    let mut r = 1;
    while r <= 4 {
        let mut step = 0;
        while step < 6 * r {
            let i = if r == 1 {
                step
            } else {
                (step + 5 * r + 1) % (6 * r)
            };
            let (a, b) = dirs[i / r];
            let (c, d) = dirs[(i / r + 1) % 6];
            slots[n] = (a + 16 * b) * (r - i % r) as i32 + (c + 16 * d) * (i % r) as i32;
            n += 1;
            step += 1;
        }
        r += 1;
    }
    let mut table = [[[0; 256]; 8]; 6];
    let mut dir = 0;
    while dir < 6 {
        let mut i = 0;
        while i < 61 {
            let mut j = 0;
            while j < 61 {
                if slots[i] == slots[j] + slots[dir + 1] {
                    table[dir][i / 8][1 << (i % 8)] = 1 << j;
                }
                j += 1;
            }
            i += 1;
        }
        let mut chunk = 0;
        while chunk < 8 {
            let row = &mut table[dir][chunk];
            let mut byte = 1usize;
            while byte < 256 {
                row[byte] = row[byte & (byte - 1)] | row[byte & byte.wrapping_neg()];
                byte += 1;
            }
            chunk += 1;
        }
        dir += 1;
    }
    table
}

pub(super) fn translate(mut bits: u64, dir: Direction) -> u64 {
    static TABLE: [Translation; 6] = translations();
    let mut out = 0;
    for row in &TABLE[dir as usize] {
        if bits == 0 {
            break;
        }
        out |= row[bits as u8 as usize];
        bits >>= 8;
    }
    out
}

#[test]
fn placed_masks_and_translations_follow_ordered_rays() {
    use c6_rules::{Feature, Terrain};
    for wrap in [false, true] {
        let mut s = GameState::new(
            Board::new(11, 9, wrap, Terrain::Grassland),
            Default::default(),
        );
        let mut setup = SimRuntime::setup();
        let mut w = s.world_mut(&mut setup);
        for i in 0..99 {
            let p = PlotId::from_index(i);
            match i % 7 {
                1 => w.set_feature(p, Feature::Woods),
                2 => w.set_terrain(p, Terrain::Mountain, false),
                3 => w.set_terrain(p, Terrain::Grassland, true),
                4 => w.set_terrain(p, Terrain::Coast, false),
                _ => {}
            }
        }
        let mut rt = SimRuntime::live(&s);
        let mut w = s.world_mut(&mut rt);
        for i in [0, 1, 17, 32, 44, 49, 65, 83, 97] {
            w.set_feature(PlotId::from_index(i), Feature::Woods);
        }
        for i in [3, 18, 22, 37, 47, 56, 77, 88, 98] {
            w.set_terrain(PlotId::from_index(i), Terrain::Coast, false);
        }
        let index = &rt.unit_sight;
        for (i, origin) in index.origins.iter().enumerate() {
            let plot = PlotId::from_index(i);
            for dir in Direction::ALL {
                let Some(p) = s.board().geometry().neighbor(plot, dir) else {
                    continue;
                };
                let to = &index.origins[p.index()];
                for j in BitMask64(origin.clear).iter_ones() {
                    let translated = translate(1 << j, dir);
                    let expected = to
                        .plots
                        .iter()
                        .position(|&other| other == origin.plots[j])
                        .map_or(0, |bit| 1 << bit);
                    assert_eq!(translated, expected);
                }
            }
            for kind in [
                UnitKind::Warrior,
                UnitKind::Scout,
                UnitKind::Destroyer,
                UnitKind::Drone,
            ] {
                for through in [false, true] {
                    for range in 0..=RANGE {
                        let source = Source {
                            owner: PlayerId::new(0),
                            kind,
                            plot,
                            range,
                            through,
                        };
                        let mut expected = Vec::new();
                        source.visit(s.rules(), s.board(), s.districts(), |i, d| {
                            expected.push((PlotId::from_index(i), d))
                        });
                        let footprint = Footprint {
                            source,
                            plots: Coverage::Local(origin.sight(s.rules(), source)),
                        };
                        assert_eq!(footprint.expand(index), expected, "{source:?}");
                    }
                }
            }
        }
    }
}
