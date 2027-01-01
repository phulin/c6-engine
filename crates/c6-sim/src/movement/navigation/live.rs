//! One terrain and site map shared by all players and updated on each edit.
//! Civ 6 remembers no terrain, owners or districts per player. A path reads
//! the live plot wherever its owner has explored.
use super::super::portal_area::{Links, Terrain as Part};
use super::super::{profile::TileNav, zoc::Site};
use crate::state::GameState;
use c6_core::{Direction, EntityId, HexGeometry, MovementPoints as Mp, PlotId};
use std::sync::atomic::{AtomicU64, Ordering};

/// Equal stamps imply equal contents, including across forked states.
/// They are only ever compared, so allocation order cannot affect play.
fn stamp() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

use super::super::profile::{Edge, Member};
use std::sync::Arc;

#[derive(Clone, Debug)]
struct EntryCosts {
    member: Member,
    rows: Arc<Vec<[u16; 6]>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LiveMap {
    prices: Vec<EntryCosts>,
    tiles: Vec<TileNav>,
    sites: Vec<Site>,
    /// Sites with a zone of control or a tunnel, in plot order.
    sources: Vec<PlotId>,
    portals: Links,
    pending_relink: bool,
    /// Each directed portal link and its length.
    links: Vec<(PlotId, PlotId, u32)>,
    minimum: u32,
    version: u64,
    topology: u64,
    control_version: u64,
    site_count: u64,
    // Last 64 owner and defense changes. A layer farther behind
    // discards its cached flags. Site control is projected separately.
    recent_sites: Vec<PlotId>,
}

fn is_source(s: Site) -> bool {
    s.tile || s.adjacent || s.tunnel
}

impl GameState {
    pub(crate) fn include_movement_class(&mut self, id: c6_core::UnitId) {
        if let Some(u) = self.units().get(id)
            && u.plot.is_some()
            && let Ok(member) = Member::resolve(self, u)
            && self.derived().map.costs(member).is_none()
        {
            let (board, map) = self.map_for_edit();
            map.add_class(board, member);
        }
    }

    pub(crate) fn update_navigation(&mut self, plot: PlotId) {
        let tile = TileNav::live(self, plot);
        let site = Site::live(self, plot);
        let map = &self.derived().map;
        if map.tile(plot) != tile || map.site(plot) != site {
            let rules = self.rules();
            let (board, map) = self.map_for_edit();
            map.refresh(board, rules, plot, tile, site);
        }
    }
}

impl LiveMap {
    pub(in crate::movement) fn costs(&self, m: Member) -> Option<&[[u16; 6]]> {
        self.prices
            .iter()
            .find(|p| p.member.movement_class() == m.movement_class())
            .map(|p| p.rows.as_slice())
    }

    fn add_class(&mut self, board: &crate::state::Board, member: Member) {
        let rows = (0..self.plot_count())
            .map(|i| Self::row(&self.tiles, board.geometry(), member, PlotId::from_index(i)))
            .collect();
        self.prices.push(EntryCosts {
            member,
            rows: Arc::new(rows),
        });
    }

    fn row(tiles: &[TileNav], g: &HexGeometry, m: Member, p: PlotId) -> [u16; 6] {
        let mut costs = [u16::MAX; 6];
        for (dir, to) in g.neighbors_raw(p).into_iter().enumerate() {
            if to.is_some() {
                costs[dir] = Self::price(tiles, g, m, p, dir, to);
            }
        }
        costs
    }

    #[inline]
    fn price(
        tiles: &[TileNav],
        g: &HexGeometry,
        m: Member,
        p: PlotId,
        dir: usize,
        to: PlotId,
    ) -> u16 {
        let from = tiles[p.index()];
        let to = tiles[to.index()];
        let edge = Edge {
            portal_river: false,
            dir,
            from,
            to,
            offshore: to.offshore(g, p, |n| tiles[n.index()]),
            closed: false,
            owner: None,
            guarded: None,
            occupants: Default::default(),
        };
        m.step(edge, m.embarked_at(from), true)
            .map_or(u16::MAX, |step| step.cost.q8() as u16)
    }

    pub fn build(s: &GameState) -> Self {
        let plots = (0..s.board().plot_count()).map(PlotId::from_index);
        let mut map = Self {
            prices: Vec::new(),
            tiles: plots.clone().map(|p| TileNav::live(s, p)).collect(),
            sites: plots.clone().map(|p| Site::live(s, p)).collect(),
            sources: Vec::new(),
            portals: Links::default(),
            pending_relink: false,
            links: Vec::new(),
            minimum: 0,
            version: stamp(),
            topology: stamp(),
            control_version: stamp(),
            site_count: 0,
            recent_sites: Vec::new(),
        };
        map.sources = plots.filter(|&p| is_source(map.site(p))).collect();
        map.rescan_minimum();
        map.link(s.board(), s.rules());
        for (_, unit) in s.units().iter() {
            if unit.plot.is_some()
                && let Ok(m) = Member::resolve(s, unit)
                && map.costs(m).is_none()
            {
                map.add_class(s.board(), m);
            }
        }
        map
    }

    fn refresh(
        &mut self,
        board: &crate::state::Board,
        rules: &c6_rules::CompiledRules,
        p: PlotId,
        tile: TileNav,
        site: Site,
    ) {
        let i = p.index();
        let old = std::mem::replace(&mut self.tiles[i], tile);
        let was = std::mem::replace(&mut self.sites[i], site);
        let mut reshaped = old.land() != tile.land() || old.sea() != tile.sea();
        let relink = was.tunnel || site.tunnel;
        if is_source(was) != is_source(site) {
            match self.sources.binary_search(&p) {
                Ok(j) => drop(self.sources.remove(j)),
                Err(j) => self.sources.insert(j, p),
            }
        }
        let raised = old.minimum().q8() == self.minimum && tile.minimum() > old.minimum();
        self.minimum = self.minimum.min(tile.minimum().q8());
        if old != tile {
            let g = board.geometry();
            // A shallow neighbor permits embarkation onto other ocean
            // tiles. Only that transition affects non-incident edges.
            let shore_changed = old.shallow_water() != tile.shallow_water();
            for entry in &mut self.prices {
                let member = entry.member;
                let rows = Arc::make_mut(&mut entry.rows);
                rows[i] = Self::row(&self.tiles, g, member, p);
                for (dir, n) in g.neighbors_raw(p).into_iter().enumerate() {
                    if n.is_none() {
                        continue;
                    }
                    if shore_changed {
                        rows[n.index()] = Self::row(&self.tiles, g, member, n);
                    } else {
                        let back = Direction::ALL[dir].opposite() as usize;
                        rows[n.index()][back] = Self::price(&self.tiles, g, member, n, back, p);
                    }
                }
            }
        }
        self.version = stamp();
        if was.owner != site.owner
            || was.fortified != site.fortified
            || was.defensible != site.defensible
        {
            let i = self.site_count as usize % 64;
            if self.recent_sites.len() < 64 {
                self.recent_sites.push(p);
            } else {
                self.recent_sites[i] = p;
            }
            self.site_count += 1;
        }
        // Control comes from hostile sites and units. Roads and changes
        // to ordinary terrain prices leave those projections intact.
        if was.tile != site.tile
            || was.adjacent != site.adjacent
            || (site.tile || site.adjacent) && was.owner != site.owner
            || old.city() != tile.city()
            || (0..6).any(|dir| old.river(dir) != tile.river(dir))
        {
            self.control_version = self.version;
        }
        if raised {
            self.rescan_minimum();
        }
        // The engine rebuilds links on tunnel or passability edits.
        // A barrier can change without changing passability (e.g. ice
        // switching between water and land). Remember it until then.
        if !self.links.is_empty() && self.affects_portals(board.geometry(), p, old, tile) {
            self.pending_relink = true;
        }
        if relink || reshaped && self.pending_relink {
            self.link(board, rules);
            self.pending_relink = false;
            reshaped = true;
        }
        if reshaped {
            self.topology = stamp();
        }
    }

    fn rescan_minimum(&mut self) {
        self.minimum = self
            .tiles
            .iter()
            .map(|t| t.minimum().q8())
            .min()
            .unwrap_or(Mp::ONE.q8());
    }

    // A tunnel edit always relinks. For other edits, only a change of
    // barrier or entrance next to impassable land can affect a tunnel
    // component. Canals can change sea connectivity independently.
    fn affects_portals(&self, g: &HexGeometry, p: PlotId, old: TileNav, tile: TileNav) -> bool {
        (old.water() != tile.water() || old.blocked() != tile.blocked())
            && g.neighbors_raw(p)
                .into_iter()
                .any(|n| n.is_some() && !self.tile(n).water() && self.tile(n).blocked())
    }

    fn link(&mut self, board: &crate::state::Board, r: &c6_rules::CompiledRules) {
        let (tiles, sites) = (&self.tiles, &self.sites);
        self.portals.build(
            r,
            board,
            self.sources
                .iter()
                .copied()
                .filter(|p| sites[p.index()].tunnel),
            |p| {
                let tile = tiles[p.index()];
                if tile.water() {
                    Part::Other
                } else if tile.blocked() {
                    Part::Barrier {
                        tunnel: sites[p.index()].tunnel,
                    }
                } else {
                    Part::Entrance
                }
            },
            |_| true,
        );
        let g = board.geometry();
        self.links.clear();
        for (i, exits) in self.portals.rows.iter().enumerate() {
            let p = PlotId::from_index(i);
            self.links
                .extend(exits.iter().map(|&to| (p, to, g.distance(p, to))));
        }
    }

    #[cfg(test)]
    fn verify(&self, s: &GameState) -> Result<(), String> {
        let fresh = Self::build(s);
        for i in 0..fresh.tiles.len() {
            if self.tiles[i] != fresh.tiles[i] || self.sites[i] != fresh.sites[i] {
                return Err(format!(
                    "turn {} live map #{i} {:?} {:?} vs {:?} {:?}",
                    s.turn(),
                    self.tiles[i],
                    self.sites[i],
                    fresh.tiles[i],
                    fresh.sites[i]
                ));
            }
        }
        for class in &fresh.prices {
            if self.costs(class.member) != Some(class.rows.as_slice()) {
                return Err("live entry costs drifted".into());
            }
        }
        if self.tiles.len() != fresh.tiles.len()
            || self.sources != fresh.sources
            || self.links != fresh.links
            || self.minimum != fresh.minimum
        {
            return Err("live map sources, portals or cost floor drifted".into());
        }
        Ok(())
    }

    #[inline]
    pub(in crate::movement) fn tile(&self, p: PlotId) -> TileNav {
        self.tiles[p.index()]
    }
    #[inline]
    pub(in crate::movement) fn site(&self, p: PlotId) -> Site {
        self.sites[p.index()]
    }
    pub fn plot_count(&self) -> usize {
        self.tiles.len()
    }
    pub fn sources(&self) -> &[PlotId] {
        &self.sources
    }
    pub fn exits(&self, p: PlotId) -> &[PlotId] {
        self.portals.exits(p)
    }
    pub fn links(&self) -> &[(PlotId, PlotId, u32)] {
        &self.links
    }
    /// Cheapest possible step anywhere, in Q8.
    pub fn minimum(&self) -> u32 {
        self.minimum
    }
    /// Identifies the entire contents.
    pub fn version(&self) -> u64 {
        self.version
    }
    pub(super) fn site_count(&self) -> u64 {
        self.site_count
    }
    pub(super) fn site_edits(&self, since: u64) -> impl Iterator<Item = PlotId> + '_ {
        (since..self.site_count).map(|n| self.recent_sites[n as usize % 64])
    }
    pub(super) fn control_version(&self) -> u64 {
        self.control_version
    }
    /// Identifies passability and portals alone.
    pub fn topology(&self) -> u64 {
        self.topology
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Board, PlayerKind};
    use crate::{SimRuntime, world::spawn_unit};
    use c6_core::{PlayerId, RouteTier};
    use c6_rules::{Feature, GameSpeed, Terrain, stock_rules};

    fn board() -> GameState {
        let r = stock_rules();
        let mut s = GameState::new(
            Board::new(12, 9, false, Terrain::Grassland),
            crate::GameSettings {
                content: r.content,
                speed: GameSpeed::Standard,
                ..Default::default()
            },
        );
        let mut context = crate::SimRuntime::setup();
        s.world_mut(&mut context).add_player(
            String::new(),
            PlayerKind::Major,
            c6_core::GovernmentKind::Chiefdom,
        );
        s
    }

    #[test]
    fn synced_edits_match_a_rebuild_and_move_the_topology_only_when_reshaped() {
        let mut s = board();

        let mut rt = SimRuntime::live(&s);
        let p = PlotId::new;
        // The initial map had no classes. Spawning registers the class and
        // every subsequent edit must maintain its entry costs.
        let mut w = s.world_mut(&mut rt);
        spawn_unit(
            &mut w,
            PlayerId::new(0),
            c6_core::UnitKind::Warrior,
            p(20),
            None,
        );
        assert!(!s.derived().map.as_ref().prices.is_empty());
        // Each edit, and whether it changes where a unit could ever go.
        type Edit = fn(&mut crate::WorldMut<'_>, PlotId);
        let edits: [(u32, bool, Edit); 6] = [
            (50, false, |w, p| w.set_route(p, RouteTier::Railroad)),
            (50, false, |w, p| w.set_route(p, RouteTier::None)),
            (51, false, |w, p| w.set_feature(p, Feature::Woods)),
            (52, true, |w, p| w.set_terrain(p, Terrain::Mountain, false)),
            (52, true, |w, p| {
                w.set_improvement(p, c6_core::ImprovementKind::MountainTunnel)
            }),
            (52, true, |w, p| w.set_improvement_pillaged(p, true)),
        ];
        let control = s.derived().map.control_version();
        for (i, (plot, reshapes, edit)) in edits.into_iter().enumerate() {
            let (version, topology) = {
                let map = s.derived().map.as_ref();
                (map.version(), map.topology())
            };
            edit(&mut s.world_mut(&mut rt), p(plot));

            let map = s.derived().map.as_ref();
            map.verify(&s).unwrap();
            assert_ne!(map.version(), version, "edit {i}");
            assert_eq!(map.control_version(), control, "edit {i}");
            assert_eq!(map.topology() != topology, reshapes, "edit {i}");
        }
        let settler = {
            let mut w = s.world_mut(&mut rt);
            let actor = PlayerId::new(0);
            let u = spawn_unit(&mut w, actor, c6_core::UnitKind::Settler, p(30), None);
            crate::lifecycle::apply_found_city(&mut w, actor, u, p(30), String::new())
        };

        s.derived().map.as_ref().verify(&s).unwrap();
        assert!(s.derived().map.as_ref().tile(p(30)).city());
        assert_ne!(s.derived().map.control_version(), control);
        assert!(s.cities().get(settler).is_some());
    }

    #[test]
    fn shallow_water_changes_other_ocean_entries_and_site_edits_share_prices() {
        let mut s = board();
        let mut rt = SimRuntime::live(&s);
        let from = PlotId::new(40);
        let [shore, ocean, ..] = s.board().geometry().neighbors_raw(from);
        let mut w = s.world_mut(&mut rt);
        w.set_terrain(ocean, Terrain::Ocean, false);
        let unit = spawn_unit(
            &mut w,
            PlayerId::new(0),
            c6_core::UnitKind::Warrior,
            from,
            None,
        );
        let mut member = Member::resolve(&s, s.units().get(unit).unwrap()).unwrap();
        member.can_embark = true;
        member.ocean = true;
        let mut map = s.derived().map.as_ref().clone();
        map.add_class(s.board(), member);
        let price =
            |map: &LiveMap| map.costs(member).unwrap()[from.index()][Direction::East as usize];
        assert_eq!(price(&map), u16::MAX);

        for terrain in [Terrain::Coast, Terrain::Grassland] {
            s.world_mut(&mut rt).set_terrain(shore, terrain, false);
            map.refresh(
                s.board(),
                s.rules(),
                shore,
                TileNav::live(&s, shore),
                Site::live(&s, shore),
            );
            assert_eq!(price(&map) != u16::MAX, terrain == Terrain::Coast);
        }

        let before = map.clone();
        let mut site = map.site(from);
        site.owner = Some(PlayerId::new(0));
        map.refresh(s.board(), s.rules(), from, map.tile(from), site);
        assert_ne!(before.site(from), map.site(from));
        for (a, b) in before.prices.iter().zip(&map.prices) {
            assert!(Arc::ptr_eq(&a.rows, &b.rows));
        }
    }

    #[test]
    fn only_changes_near_the_mountains_affect_tunnel_exits() {
        let mut s = board();
        let mut rt = SimRuntime::live(&s);
        let peak = PlotId::new(40);
        let entrance = PlotId::new(41);
        let mut w = s.world_mut(&mut rt);
        w.set_terrain(peak, Terrain::Mountain, false);
        w.set_improvement(peak, c6_core::ImprovementKind::MountainTunnel);
        assert!(!s.derived().map.exits(entrance).is_empty());
        for (p, terrain) in [
            (PlotId::new(86), Terrain::Ocean),
            (entrance, Terrain::Coast),
            (entrance, Terrain::Grassland),
        ] {
            s.world_mut(&mut rt).set_terrain(p, terrain, false);
            let map = s.derived().map.as_ref();
            map.verify(&s).unwrap();
            assert_eq!(map.exits(entrance).is_empty(), terrain == Terrain::Coast);
        }
    }

    #[test]
    fn a_deferred_barrier_edit_is_seen_on_the_next_topology_change() {
        let mut s = board();
        let mut rt = SimRuntime::live(&s);
        let p = PlotId::new;
        let mut w = s.world_mut(&mut rt);
        for peak in [p(40), p(42)] {
            w.set_terrain(peak, Terrain::Mountain, false);
            w.set_improvement(peak, c6_core::ImprovementKind::MountainTunnel);
        }
        w.set_terrain(p(41), Terrain::Coast, false);
        w.set_feature(p(41), Feature::Ice);
        // Both ice tiles block land and sea. Only ice on land connects
        // the barriers, with relinking deferred until a topology change.
        w.set_terrain(p(41), Terrain::Grassland, false);
        assert!(!s.derived().map.exits(p(39)).contains(&p(43)));
        s.world_mut(&mut rt)
            .set_terrain(p(86), Terrain::Ocean, false);
        let map = s.derived().map.as_ref();
        assert!(map.exits(p(39)).contains(&p(43)));
        map.verify(&s).unwrap();
    }

    #[test]
    fn a_fork_shares_the_map_until_either_side_changes_it() {
        let mut s = board();

        let mut rt = SimRuntime::setup();
        let before = s.clone();
        assert!(std::ptr::eq(
            s.derived().map.as_ref(),
            before.derived().map.as_ref()
        ));
        let plot = PlotId::new(40);
        s.world_mut(&mut rt)
            .set_terrain(plot, Terrain::Mountain, false);

        s.derived().map.as_ref().verify(&s).unwrap();
        before.derived().map.as_ref().verify(&before).unwrap();
        use serde::Deserialize;
        let bytes = serde_json::to_vec(&s).unwrap();
        let restored =
            GameState::deserialize(&mut serde_json::Deserializer::from_slice(&bytes)).unwrap();
        restored.derived().map.verify(&restored).unwrap();
        assert!(restored.derived().map.tile(plot).mountain());
        assert_ne!(
            s.derived().map.as_ref().version(),
            before.derived().map.as_ref().version()
        );
    }
}
