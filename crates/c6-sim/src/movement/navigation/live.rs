//! One terrain and site map for every player, kept current by the delta log.
//! Civ 6 remembers no terrain, owners or districts per player. A path reads
//! the live plot wherever its owner has explored.
use super::super::portal_area::{Links, Terrain as Part};
use super::super::{profile::TileNav, zoc::Site};
use c6_core::{EntityId, MovementPoints as Mp, PlotId};
use c6_rules::CompiledRules;
use c6_state::{Delta, GameState};
use std::sync::atomic::{AtomicU64, Ordering};

/// Equal stamps imply equal contents, including across forked runtimes.
/// They are only ever compared, so allocation order cannot affect play.
fn stamp() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Debug)]
pub(crate) struct LiveMap {
    tiles: Vec<TileNav>,
    sites: Vec<Site>,
    /// Sites with a zone of control or a tunnel, in plot order.
    sources: Vec<PlotId>,
    portals: Links,
    /// Each directed portal link and its length.
    links: Vec<(PlotId, PlotId, u32)>,
    minimum: u32,
    version: u64,
    topology: u64,
}

fn is_source(s: Site) -> bool {
    s.tile || s.adjacent || s.tunnel
}

impl LiveMap {
    pub fn build(r: &CompiledRules, s: &GameState) -> Self {
        let plots = (0..s.board().plot_count()).map(PlotId::from_index);
        let mut map = Self {
            tiles: plots.clone().map(|p| TileNav::live(r, s, p)).collect(),
            sites: plots.clone().map(|p| Site::live(r, s, p)).collect(),
            sources: Vec::new(),
            portals: Links::default(),
            links: Vec::new(),
            minimum: 0,
            version: stamp(),
            topology: stamp(),
        };
        map.sources = plots.filter(|&p| is_source(map.site(p))).collect();
        map.rescan_minimum();
        map.link(r, s);
        map
    }

    /// The only changes that can affect a tile or its site.
    pub fn affected(d: &Delta) -> Option<PlotId> {
        match *d {
            Delta::PlotChanged { plot }
            | Delta::DistrictChanged { plot, .. }
            | Delta::CityFounded { plot, .. }
            | Delta::CityRemoved { plot, .. }
            | Delta::CityOwnerChanged { plot, .. } => Some(plot),
            _ => None,
        }
    }

    /// Whether the plot differs from the stored copy. Lets a shared map
    /// stay shared through edits that don't concern movement.
    pub fn stale(&self, r: &CompiledRules, s: &GameState, p: PlotId) -> bool {
        self.tile(p) != TileNav::live(r, s, p) || self.site(p) != Site::live(r, s, p)
    }

    pub fn refresh(&mut self, r: &CompiledRules, s: &GameState, plots: &[PlotId]) {
        let mut relink = false;
        let mut raised = false;
        let mut reshaped = false;
        for &p in plots {
            let i = p.index();
            let (tile, site) = (TileNav::live(r, s, p), Site::live(r, s, p));
            let old = std::mem::replace(&mut self.tiles[i], tile);
            let was = std::mem::replace(&mut self.sites[i], site);
            reshaped |= old.land() != tile.land() || old.sea() != tile.sea();
            relink |= was.tunnel || site.tunnel;
            if is_source(was) != is_source(site) {
                match self.sources.binary_search(&p) {
                    Ok(j) => drop(self.sources.remove(j)),
                    Err(j) => self.sources.insert(j, p),
                }
            }
            raised |= old.minimum().q8() == self.minimum && tile.minimum() > old.minimum();
            self.minimum = self.minimum.min(tile.minimum().q8());
        }
        self.version = stamp();
        if raised {
            self.rescan_minimum();
        }
        if relink || reshaped && !self.links.is_empty() {
            self.link(r, s);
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

    fn link(&mut self, r: &CompiledRules, s: &GameState) {
        let (tiles, sites) = (&self.tiles, &self.sites);
        self.portals.build(
            r,
            s.board(),
            self.sources
                .iter()
                .copied()
                .filter(|p| sites[p.index()].tunnel),
            None,
            |p| {
                let tile = tiles[p.index()];
                if tile.water() {
                    Part::Other
                } else if tile.blocked() {
                    Part::Barrier {
                        mountain: tile.mountain(),
                        tunnel: sites[p.index()].tunnel,
                    }
                } else {
                    Part::Entrance
                }
            },
            |_| true,
        );
        let g = s.board().geometry();
        self.links.clear();
        for (i, exits) in self.portals.rows.iter().enumerate() {
            let p = PlotId::from_index(i);
            self.links
                .extend(exits.iter().map(|&to| (p, to, g.distance(p, to))));
        }
    }

    pub fn verify(&self, r: &CompiledRules, s: &GameState) -> Result<(), String> {
        let fresh = Self::build(r, s);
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
    /// Identifies passability and portals alone.
    pub fn topology(&self) -> u64 {
        self.topology
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SimRuntime, world::spawn_unit};
    use c6_core::{PlayerId, RouteTier};
    use c6_rules::{Feature, GameSpeed, Terrain, stock_rules};
    use c6_state::{Board, DeltaLog, Player, PlayerKind};

    fn board() -> GameState {
        let (r, ids) = stock_rules();
        let mut s = GameState::new_at_speed(
            1,
            1,
            500,
            Board::new(12, 9, false, Terrain::Grassland),
            r.wonders.len(),
            GameSpeed::Standard,
        );
        let mut log = DeltaLog::new();
        s.world_mut(&mut log).add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            108,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
        s
    }

    #[test]
    fn synced_edits_match_a_rebuild_and_move_the_topology_only_when_reshaped() {
        let (r, ids) = stock_rules();
        let mut s = board();
        let mut log = DeltaLog::new();
        let mut rt = SimRuntime::rebuild(&s);
        rt.live_map(r, &s);
        let p = PlotId::new;
        // Each edit, and whether it changes where a unit could ever go.
        type Edit = fn(&mut c6_state::WorldMut<'_>, PlotId);
        let edits: [(u32, bool, Edit); 6] = [
            (50, false, |w, p| w.set_route(p, RouteTier::Railroad)),
            (50, false, |w, p| w.set_route(p, RouteTier::None)),
            (51, false, |w, p| w.set_feature(p, Feature::Woods)),
            (52, true, |w, p| w.set_terrain(p, Terrain::Mountain, false)),
            (52, true, |w, p| {
                w.set_improvement(p, stock_rules().1.mountain_tunnel)
            }),
            (52, true, |w, p| w.set_improvement_pillaged(p, true)),
        ];
        for (i, (plot, reshapes, edit)) in edits.into_iter().enumerate() {
            let (version, topology) = {
                let map = rt.live_map(r, &s);
                (map.version(), map.topology())
            };
            edit(&mut s.world_mut(&mut log), p(plot));
            rt.sync_spatial(r, &s, &mut log);
            let map = rt.live_map(r, &s);
            map.verify(r, &s).unwrap();
            assert_ne!(map.version(), version, "edit {i}");
            assert_eq!(map.topology() != topology, reshapes, "edit {i}");
        }
        let settler = {
            let mut w = s.world_mut(&mut log);
            let actor = PlayerId::new(0);
            let u = spawn_unit(r, &mut w, actor, ids.settler, p(30), None);
            crate::lifecycle::apply_found_city(r, ids, &mut w, actor, u, p(30), String::new())
        };
        rt.sync_spatial(r, &s, &mut log);
        rt.live_map(r, &s).verify(r, &s).unwrap();
        assert!(rt.live_map(r, &s).tile(p(30)).city());
        assert!(s.cities().get(settler).is_some());
    }

    #[test]
    fn a_fork_shares_the_map_until_either_side_changes_it() {
        let (r, _) = stock_rules();
        let mut s = board();
        let mut log = DeltaLog::new();
        let mut rt = SimRuntime::rebuild(&s);
        rt.live_map(r, &s);
        let (before, fork) = (s.clone(), rt.clone());
        assert!(std::ptr::eq(rt.live_map(r, &s), fork.live_map(r, &before)));
        let plot = PlotId::new(40);
        s.world_mut(&mut log)
            .set_terrain(plot, Terrain::Mountain, false);
        rt.sync_spatial(r, &s, &mut log);
        rt.live_map(r, &s).verify(r, &s).unwrap();
        fork.live_map(r, &before).verify(r, &before).unwrap();
        assert_ne!(
            rt.live_map(r, &s).version(),
            fork.live_map(r, &before).version()
        );
    }
}
