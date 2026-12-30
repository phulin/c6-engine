//! One terrain and site map shared by all players and updated on each edit.
//! Civ 6 remembers no terrain, owners or districts per player. A path reads
//! the live plot wherever its owner has explored.
use super::super::portal_area::{Links, Terrain as Part};
use super::super::{profile::TileNav, zoc::Site};
use crate::state::GameState;
use c6_core::{EntityId, MovementPoints as Mp, PlotId};
use c6_rules::CompiledRules;
use std::sync::atomic::{AtomicU64, Ordering};

/// Equal stamps imply equal contents, including across forked runtimes.
/// They are only ever compared, so allocation order cannot affect play.
fn stamp() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

use super::super::profile::{Edge, Member, MoveClass};
use std::sync::{Arc, Mutex, OnceLock};
pub(in crate::movement) type Costs = Arc<Vec<OnceLock<[u16; 6]>>>;
#[derive(Default, Debug)]
struct Prices(Mutex<Vec<(MoveClass, Costs)>>);
impl Clone for Prices {
    fn clone(&self) -> Self {
        Self(Mutex::new(self.0.lock().unwrap().clone()))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct LiveMap {
    prices: Prices,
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
    pub(in crate::movement) fn costs(&self, m: Member) -> Costs {
        let mut prices = self.prices.0.lock().unwrap();
        let class = m.movement_class();
        if let Some((_, rows)) = prices.iter().find(|(c, _)| *c == class) {
            return rows.clone();
        }
        let rows = Arc::new(vec![OnceLock::new(); self.plot_count()]);
        prices.push((class, rows.clone()));
        rows
    }
    pub(in crate::movement) fn row(
        &self,
        g: &c6_core::HexGeometry,
        m: Member,
        p: PlotId,
    ) -> [u16; 6] {
        let from = self.tile(p);
        let mut costs = [u16::MAX; 6];
        for (dir, to) in g.neighbors_raw(p).into_iter().enumerate() {
            if to.is_none() {
                continue;
            }
            let edge = Edge {
                dir,
                from,
                to: self.tile(to),
                source_claimed: self.site(p).owner.is_some(),
                closed: false,
                owner: None,
                guarded: None,
                occupants: Default::default(),
            };
            if let Ok(step) = m.step(edge, m.embarked_at(from), true) {
                costs[dir] = step.cost.q8() as u16;
            }
        }
        costs
    }

    pub fn build(r: &CompiledRules, s: &GameState) -> Self {
        let plots = (0..s.board().plot_count()).map(PlotId::from_index);
        let mut map = Self {
            prices: Prices::default(),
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
            for (_, rows) in self.prices.0.get_mut().unwrap() {
                let rows = Arc::make_mut(rows);
                rows[i].take();
                for n in s.board().geometry().neighbors_raw(p) {
                    if n.is_some() {
                        rows[n.index()].take();
                    }
                }
            }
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

    #[cfg(test)]
    fn verify(&self, r: &CompiledRules, s: &GameState) -> Result<(), String> {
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
    use crate::state::{Board, Player, PlayerKind};
    use crate::{SimRuntime, world::spawn_unit};
    use c6_core::{PlayerId, RouteTier};
    use c6_rules::{Feature, GameSpeed, Terrain, stock_rules};

    fn board() -> GameState {
        let r = stock_rules();
        let mut s = GameState::new_at_speed(
            1,
            1,
            500,
            Board::new(12, 9, false, Terrain::Grassland),
            r.wonders.len(),
            GameSpeed::Standard,
        );
        let mut context = crate::SimRuntime::setup();
        s.world_mut(&mut context).add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            108,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
        s
    }

    #[test]
    fn synced_edits_match_a_rebuild_and_move_the_topology_only_when_reshaped() {
        let r = stock_rules();
        let mut s = board();

        let mut rt = SimRuntime::live(&s, r);
        rt.live_map(r, &s);
        let p = PlotId::new;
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
        for (i, (plot, reshapes, edit)) in edits.into_iter().enumerate() {
            let (version, topology) = {
                let map = rt.live_map(r, &s);
                (map.version(), map.topology())
            };
            edit(&mut s.world_with_rules(r, &mut rt), p(plot));

            let map = rt.live_map(r, &s);
            map.verify(r, &s).unwrap();
            assert_ne!(map.version(), version, "edit {i}");
            assert_eq!(map.topology() != topology, reshapes, "edit {i}");
        }
        let settler = {
            let mut w = s.world_with_rules(r, &mut rt);
            let actor = PlayerId::new(0);
            let u = spawn_unit(&mut w, actor, c6_core::UnitKind::Settler, p(30), None);
            crate::lifecycle::apply_found_city(&mut w, actor, u, p(30), String::new())
        };

        rt.live_map(r, &s).verify(r, &s).unwrap();
        assert!(rt.live_map(r, &s).tile(p(30)).city());
        assert!(s.cities().get(settler).is_some());
    }

    #[test]
    fn a_fork_shares_the_map_until_either_side_changes_it() {
        let r = stock_rules();
        let mut s = board();

        let mut rt = SimRuntime::live(&s, r);
        rt.live_map(r, &s);
        let (before, fork) = (s.clone(), rt.clone());
        assert!(std::ptr::eq(rt.live_map(r, &s), fork.live_map(r, &before)));
        let plot = PlotId::new(40);
        s.world_with_rules(r, &mut rt)
            .set_terrain(plot, Terrain::Mountain, false);

        rt.live_map(r, &s).verify(r, &s).unwrap();
        fork.live_map(r, &before).verify(r, &before).unwrap();
        assert_ne!(
            rt.live_map(r, &s).version(),
            fork.live_map(r, &before).version()
        );
    }
}
