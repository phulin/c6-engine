//! Movement queries read one live map through a player's own masks. Explored
//! plots are always current, exactly as Civ 6 prices them. Current sight
//! decides only which units are known. Occupancy and zones of control are
//! relative to the moving player and updated from changed plots.
use super::profile::{Edge, Occupants, TileNav, UnitMoveProfile};
use super::zoc::{self, Site};

use crate::state::GameState;
use c6_core::{BitMask64, BitSet, EntityId, HexGeometry, MovementPoints as Mp, PlayerId, PlotId};
use c6_rules::Domain;
use std::sync::atomic::{AtomicU8, AtomicU16, Ordering::Relaxed};

mod live;
pub(crate) use live::LiveMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavView {
    #[default]
    Actual,
    /// Explored plots and currently visible units. Nothing else can be entered.
    Observed(PlayerId),
    /// As above, but assume flat land or coast beyond the frontier until
    /// a live step can validate it.
    Explore(PlayerId, Domain),
}

impl NavView {
    pub(super) fn observer(self) -> Option<PlayerId> {
        match self {
            Self::Actual => None,
            Self::Observed(p) | Self::Explore(p, _) => Some(p),
        }
    }
    fn unexplored(self) -> TileNav {
        match self {
            Self::Explore(_, domain) => TileNav::unexplored(domain),
            _ => TileNav::unknown(),
        }
    }
}

/// Reusable storage for everything that isn't shared between players.
#[derive(Default, Debug)]
pub(crate) struct Navigation {
    layers: Vec<Layer>,
    affected: BitSet,
    empty: Layer,
    /// By the player whose exploration masks the map.
    regions: Vec<Regions>,
}

impl Clone for Navigation {
    fn clone(&self) -> Self {
        // Pure scratch. A fork derives its own.
        Self::default()
    }
}

// A source can project both domains. A hostile site stops either domain
// and also affects units outside the primary layer.
const LAND: u8 = 1;
const SEA: u8 = 2;
const SITE: u8 = 4;

/// Full rebuilds often serve only a short path. Project units and control
/// from sparse sources, then fill the other fields on first use. Shared
/// readers derive identical values from the same snapshot. Each atomic is
/// independent and only an exclusive layer refresh can invalidate it.
#[derive(Default, Debug)]
struct PlotNav {
    occupants: Occupants,
    flags: AtomicU16,
    control: u8,
    // Store count + 1 so that a zeroed record starts invalid.
    unseen_neighbors: AtomicU8,
}

/// The mover's sight drives scoring. The observer independently masks
/// terrain, borders and occupants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PlotFlags(u16);

impl PlotFlags {
    const READY: u16 = 1 << 15;
    const REVEALED: u16 = 1;
    const VISIBLE: u16 = 2;
    const EXPLORED: u16 = 4;
    const OWNED: u16 = 8;
    const HOSTILE: u16 = 16;
    const CLOSED: u16 = 32;
    const GUARDED: u16 = 64;
    const OCCUPIED: u16 = 128;

    #[inline]
    pub fn revealed(&self) -> bool {
        self.0 & Self::REVEALED != 0
    }
    #[inline]
    pub fn visible(&self) -> bool {
        self.0 & Self::VISIBLE != 0
    }
    #[inline]
    pub fn explored(&self) -> bool {
        self.0 & Self::EXPLORED != 0
    }
    #[inline]
    pub fn owned(&self) -> bool {
        self.0 & Self::OWNED != 0
    }
    #[inline]
    pub fn hostile(&self) -> bool {
        self.0 & Self::HOSTILE != 0
    }
    #[inline]
    pub fn closed(&self) -> bool {
        self.0 & Self::CLOSED != 0
    }
    #[inline]
    pub fn guarded(self) -> Option<bool> {
        (self.0 & Self::GUARDED != 0).then(|| self.hostile())
    }
    #[inline]
    pub fn empty(self) -> bool {
        self.0 & Self::OCCUPIED == 0
    }
}

#[derive(Default, Debug)]
struct Layer {
    // The mover and the player whose sight reveals the other units.
    key: Option<(PlayerId, Option<PlayerId>)>,
    branch: u64,
    tick: u64,
    control_version: u64,
    site_count: u64,
    // Sight at the last refresh and plots to clear at the next rebuild.
    last_visible: BitSet,
    projected: BitSet,
    plots: Vec<PlotNav>,
    discovered: BitSet,
    // A religious source controls units of another faith even at peace.
    religious_zoc: Vec<(PlotId, PlotId, Option<c6_core::ReligionId>)>,
    friendly: BitMask64,
    war: BitMask64,
    open: BitMask64,
}

/// The live map as one player may use it, with one mover's occupancy.
#[derive(Clone, Copy)]
pub(crate) struct Nav<'a> {
    geometry: &'a c6_core::HexGeometry,
    pub(super) map: &'a LiveMap,
    layer: &'a Layer,
    mover: &'a crate::state::Player,
    explored: Option<&'a BitSet>,
    /// Portal exits must be explored even in an omniscient view.
    exits: &'a BitSet,
    unexplored: TileNav,
    max_span: u32,
}

/// Everything but the boundary that can change a reverse frontier search.
#[derive(Default)]
pub(super) struct ReverseInputs {
    version: u64,
    actor: Option<PlayerId>,
    occupants: Vec<Occupants>,
    war: BitMask64,
    open: BitMask64,
}

impl ReverseInputs {
    pub fn sync(&mut self, nav: &Nav<'_>) -> bool {
        let layer = nav.layer;
        let actor = layer.key.map(|k| k.0);
        if self.version == nav.map.version()
            && self.actor == actor
            && self.war == layer.war
            && self.open == layer.open
            && self
                .occupants
                .iter()
                .copied()
                .eq(layer.plots.iter().map(|p| p.occupants))
        {
            return true;
        }
        self.version = nav.map.version();
        self.actor = actor;
        self.occupants.clear();
        self.occupants
            .extend(layer.plots.iter().map(|p| p.occupants));
        self.war = layer.war;
        self.open = layer.open;
        false
    }
}

/// Connected components, valid for as long as the passability of the map
/// and the explored area are unchanged. Zero labels are impassable.
#[derive(Debug, Default)]
struct Components {
    labels: Vec<u32>,
    /// Longest portal link by label. Empty without portals.
    span: Vec<u32>,
    topology: u64,
    unexplored: Option<TileNav>,
    explored: BitSet,
    /// Usable portal links when labeled.
    links: usize,
    /// A search found no path that the labels allowed.
    distrusted: bool,
}

impl Components {
    fn matches(&self, nav: &Nav<'_>) -> bool {
        self.same_map(nav) && self.explored == *nav.exits
    }

    fn same_map(&self, nav: &Nav<'_>) -> bool {
        self.topology == nav.map.topology()
            && self.unexplored == nav.explored.map(|_| nav.unexplored)
    }

    /// Exploring can only close ground that was assumed to be open. Older
    /// labels then still join everything that is connected now. They may
    /// permit a hopeless search, but never reject a possible one.
    fn permits(&self, nav: &Nav<'_>, pass: impl Fn(TileNav) -> bool) -> bool {
        !self.distrusted
            && nav.explored.is_some()
            && pass(nav.unexplored)
            && self.same_map(nav)
            && self.explored.is_subset(nav.exits)
            && self.links == nav.links().count()
    }

    fn prepare(
        &mut self,
        geom: &HexGeometry,
        nav: &Nav<'_>,
        portals: bool,
        pass: impl Fn(TileNav) -> bool,
    ) {
        if self.permits(nav, &pass) || self.matches(nav) {
            return;
        }
        self.distrusted = false;
        self.links = nav.links().count();
        self.topology = nav.map.topology();
        self.unexplored = nav.explored.map(|_| nav.unexplored);
        self.explored.clone_from(nav.exits);
        self.label(geom, |p| pass(nav.tile(p)));
        self.span.clear();
        if portals && nav.max_span != 0 {
            self.merge(nav);
        }
    }

    // Scan south to north. A nonzero label is the one-based index of
    // the first plot in its component. Keep temporary parents in the
    // labels themselves and join the two ends of a wrapped row last.
    fn label(&mut self, geom: &HexGeometry, pass: impl Fn(PlotId) -> bool) {
        fn root(labels: &[u32], mut id: u32) -> u32 {
            while labels[id as usize - 1] != id {
                id = labels[id as usize - 1];
            }
            id
        }

        fn join(labels: &mut [u32], a: u32, b: u32) -> u32 {
            if a == 0 || b == 0 || a == b {
                return a.max(b);
            }
            let a = root(labels, a);
            let b = root(labels, b);
            labels[a.max(b) as usize - 1] = a.min(b);
            a.min(b)
        }

        let labels = &mut self.labels;
        labels.clear();
        labels.reserve(geom.plot_count());
        let width = geom.width() as usize;
        for row in (0..geom.plot_count()).step_by(width) {
            let mut west = 0;
            for i in row..row + width {
                let p = PlotId::from_index(i);
                if !pass(p) {
                    west = 0;
                } else {
                    if row != 0 {
                        let [_, _, se, sw, _, _] = geom.neighbors_raw(p);
                        for next in [se, sw] {
                            let south = labels.get(next.index()).copied().unwrap_or(0);
                            west = join(labels, west, south);
                        }
                    }
                    if west == 0 {
                        west = i as u32 + 1;
                    }
                }
                labels.push(west);
            }
            if geom.wrap_x() {
                let first = labels[row];
                join(labels, first, west);
            }
        }
        // Every parent precedes its children, so one pass suffices.
        for i in 0..labels.len() {
            let id = labels[i];
            if id != 0 {
                labels[i] = labels[id as usize - 1];
            }
        }
    }

    // Weak connectivity is conservative for directed exits. A one-way
    // link may permit a search but must never reject a legal route.
    fn merge(&mut self, nav: &Nav<'_>) {
        fn root(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                let p = parent[x as usize];
                parent[x as usize] = parent[p as usize];
                x = parent[x as usize];
            }
            x
        }
        let labels = &mut self.labels;
        let mut parent: Vec<u32> = (0..=labels.len() as u32).collect();
        for (from, to, _) in nav.links() {
            if labels[from.index()] != 0 {
                let a = root(&mut parent, labels[from.index()]);
                let b = root(&mut parent, labels[to.index()]);
                parent[a.max(b) as usize] = a.min(b);
            }
        }
        for label in labels.iter_mut() {
            *label = root(&mut parent, *label);
        }
        self.span.resize(parent.len(), 0);
        for (from, _, length) in nav.links() {
            let span = &mut self.span[labels[from.index()] as usize];
            *span = (*span).max(length);
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Regions {
    land: Components,
    sea: Components,
}

impl Regions {
    /// Label the map again before the next check, if it has changed.
    pub fn distrust(&mut self) {
        self.land.distrusted = true;
        self.sea.distrusted = true;
    }

    fn land(&mut self, g: &HexGeometry, nav: &Nav<'_>) -> &[u32] {
        self.land.prepare(g, nav, true, TileNav::land);
        &self.land.labels
    }
    fn sea(&mut self, g: &HexGeometry, nav: &Nav<'_>) -> &[u32] {
        self.sea.prepare(g, nav, false, TileNav::sea);
        &self.sea.labels
    }

    /// Reuse labels prepared by an earlier route. Never spend a full
    /// flood fill just to narrow the frontier seeds.
    pub fn labeled(&self, nav: &Nav<'_>, profile: &UnitMoveProfile) -> &[u32] {
        let c = match profile.lead.domain {
            Domain::Land if !profile.lead.can_embark => &self.land,
            Domain::Sea => &self.sea,
            _ => return &[],
        };
        if c.matches(nav) { &c.labels } else { &[] }
    }

    /// A portal can connect discounted route tiles. Its minimum cost
    /// per hex is bounded by the terrain floor divided by its span.
    pub fn minimum(&self, nav: &Nav<'_>, profile: &UnitMoveProfile, start: PlotId) -> u32 {
        let floor = nav.map.minimum();
        if nav.max_span == 0 || profile.lead.domain != Domain::Land {
            return floor;
        }
        let label = if profile.lead.can_embark || !self.land.matches(nav) {
            0
        } else {
            self.land.labels[start.index()]
        };
        let span = if label == 0 {
            nav.max_span
        } else {
            self.land.span[label as usize]
        };
        floor / span.max(1)
    }

    pub fn connected(
        &mut self,
        g: &HexGeometry,
        nav: &Nav<'_>,
        profile: &UnitMoveProfile,
        from: PlotId,
        to: PlotId,
    ) -> bool {
        // Terrain components include city centers and ignore occupancy.
        // An isolated lake may connect to the sea only through a hostile
        // city. Check for a possible last edge before opening the search.
        // A stranded unit can leave an invalid origin, and a tunnel can
        // supply a non-neighbor predecessor. Friendly transit is legal.
        if (!nav.has_portals() || profile.lead.domain == Domain::Sea)
            && (!nav.passable(profile, to)
                || !g
                    .neighbors_raw(to)
                    .into_iter()
                    .any(|p| p == from || (p.is_some() && nav.passable(profile, p))))
        {
            return false;
        }
        self.connected_terrain(g, nav, profile, from, to)
    }

    /// Component-only precheck when occupancy may change before arrival.
    pub fn connected_terrain(
        &mut self,
        g: &HexGeometry,
        nav: &Nav<'_>,
        profile: &UnitMoveProfile,
        from: PlotId,
        to: PlotId,
    ) -> bool {
        let labels = match profile.lead.domain {
            Domain::Air => return false,
            Domain::Sea => self.sea(g, nav),
            Domain::Land if profile.lead.can_embark => return !nav.tile(to).blocked(),
            Domain::Land => self.land(g, nav),
        };
        let start = labels[from.index()];
        // A unit stranded by a pillaged canal may still leave that tile.
        start == 0 || start == labels[to.index()]
    }
}

impl Navigation {
    /// The masked map without deriving occupancy. Unless a query has just
    /// prepared this mover, use only the terrain.
    pub(super) fn view<'a>(
        &'a self,
        s: &'a GameState,
        actor: PlayerId,
        view: NavView,
    ) -> Option<Nav<'a>> {
        view_of(
            self.layers
                .iter()
                .find(|l| l.key == Some((actor, view.observer())))
                .unwrap_or(&self.empty),
            s,
            actor,
            view,
        )
    }

    pub(super) fn prepare<'a>(
        &'a mut self,
        s: &'a GameState,
        actor: PlayerId,
        view: NavView,
    ) -> Option<Nav<'a>> {
        Some(self.open(s, actor, view)?.0)
    }

    pub(super) fn open<'a>(
        &'a mut self,
        s: &'a GameState,
        actor: PlayerId,
        view: NavView,
    ) -> Option<(Nav<'a>, &'a mut Regions)> {
        let key = (actor, view.observer());
        let i = self
            .layers
            .iter()
            .position(|l| l.key == Some(key))
            .unwrap_or_else(|| {
                self.layers.push(Layer {
                    key: Some(key),
                    ..Default::default()
                });
                self.layers.len() - 1
            });
        let layer = &mut self.layers[i];
        let d = s.derived();
        if layer.branch != d.branch() || layer.tick != d.tick {
            layer.refresh(s, actor, view.observer(), &mut self.affected)?;
            layer.site_count = d.map.site_count();
            layer.control_version = d.map.control_version();
            layer.branch = d.branch();
            layer.tick = d.tick;
        }
        let viewer = view.observer().unwrap_or(actor).index();
        if self.regions.len() <= viewer {
            self.regions.resize_with(viewer + 1, Regions::default);
        }
        Some((view_of(layer, s, actor, view)?, &mut self.regions[viewer]))
    }
}

fn view_of<'a>(
    layer: &'a Layer,
    s: &'a GameState,
    actor: PlayerId,
    view: NavView,
) -> Option<Nav<'a>> {
    let exits = &s
        .players()
        .get(view.observer().unwrap_or(actor))?
        .discovered;
    let mut nav = Nav {
        geometry: s.board().geometry(),
        map: s.derived().map.as_ref(),
        layer,
        mover: s.players().get(actor)?,
        explored: view.observer().map(|_| exits),
        exits,
        unexplored: view.unexplored(),
        max_span: 0,
    };
    nav.max_span = nav.links().map(|l| l.2).max().unwrap_or(0);
    Some(nav)
}

impl Layer {
    fn refresh(
        &mut self,
        s: &GameState,
        actor: PlayerId,
        observer: Option<PlayerId>,
        affected: &mut BitSet,
    ) -> Option<()> {
        let r = s.rules();
        let map = s.derived().map.as_ref();
        let d = s.derived();
        // A long gap can cover most of a turn. For these global
        // updates projecting sparse sources costs less than visiting
        // every plot changed by another player's moves.
        let mut sparse = false;
        let mut full = self.branch != d.branch();
        if full || self.tick < d.diplomacy || d.player_tick[actor.index()] > self.tick {
            let access = (self.war, self.open);
            self.open = BitMask64::EMPTY;
            self.friendly = BitMask64::EMPTY;
            self.war = BitMask64::EMPTY;
            for (id, _) in s.players().iter() {
                if super::borders::territory_of(s, actor, Some(id))
                    == super::borders::Territory::Friendly
                {
                    self.friendly.insert(id.index());
                }
                if s.is_at_war(actor, id) {
                    self.war.insert(id.index());
                }
                // An observed threat estimate must not inspect the border
                // enforcement of an unrelated, unmet third party.
                let known =
                    observer.is_none_or(|o| o == actor || o == id || s.diplomacy().has_met(o, id));
                if !known || super::borders::can_enter(s, actor, Some(id)) {
                    self.open.insert(id.index());
                }
            }
            // The general player and diplomacy revisions also advance
            // on edits unrelated to this mover. Friendly territory is
            // read from the mask directly. Only war and closed borders
            // affect the cached records. A different observer would
            // require separate discovery and sight histories.
            full |= access != (self.war, self.open);
            if !full && (d.tick - self.tick > 128 || self.control_version != map.control_version())
            {
                sparse = observer == Some(actor)
                    && map
                        .site_count()
                        .checked_sub(self.site_count)
                        .is_some_and(|n| n <= 64);
                full = !sparse;
            }
        }
        let len = map.plot_count();
        let g = s.board().geometry();
        let mover = s.players().get(actor)?;
        let player = observer.and_then(|id| s.players().get(id));
        // Detection depends on the observer, while hostility and stacking
        // depend on the moving player.
        let project = |layer: &mut Self, u: &crate::state::Unit| {
            let i = u.plot.index();
            layer.projected.insert(i);
            if sparse {
                *layer.plots[i].flags.get_mut() = 0;
            }
            let def = r.unit(u.kind);
            let enemy = layer.war.contains(u.owner.index());
            layer.plots[i].occupants.add(
                def,
                u.owner == actor,
                enemy,
                def.domain == Domain::Air && s.flight(u.id).is_some_and(|f| f.patrol.is_some()),
            );
            // PathValid sees a parked enemy aircraft as an opposing
            // unit. It can be overrun at the goal, not crossed en route.
            if enemy && def.domain == Domain::Air {
                layer.plots[i].occupants.capturable = true;
            }
            if u.owner != actor && u.embarked {
                layer.plots[i].occupants.embarked_layers |= def.layer_mask();
            }
            let religious = def.stack_bit() == c6_rules::UnitDef::RELIGIOUS;
            if u.owner == actor
                || u.hp <= 0
                || (!religious && (!enemy || !zoc::projects(s, u)))
                // An actual arrival adds first-ring detection. Observed
                // searches already filtered the roster before projection.
                || !crate::visibility::foreign_visible_with_detection(r, u)
            {
                return;
            }
            let domain = match def.domain {
                Domain::Sea => SEA,
                Domain::Land => LAND,
                Domain::Air => return,
            };
            if !religious {
                layer.plots[i].occupants.controllers |= domain;
                if !full && !sparse {
                    return;
                }
            }
            let city = map.tile(u.plot).city();
            for (dir, n) in g.neighbors_raw(u.plot).into_iter().enumerate() {
                if n.is_some() && zoc::crosses(city, map.tile(n).river((dir + 3) % 6)) {
                    if religious {
                        layer.religious_zoc.push((n, u.plot, u.religion));
                    } else {
                        layer.projected.insert(n.index());
                        layer.plots[n.index()].control |= domain;
                    }
                }
            }
        };
        if !full && !sparse {
            let mut dirty = d.changed_plots(self.tick).peekable();
            if dirty.peek().is_none() {
                return Some(());
            }

            self.religious_zoc
                .retain(|&(_, source, _)| d.tile_tick[source.index()] <= self.tick);
            let mut has_control_changes = false;
            let terrain_changed = self.control_version != map.control_version();
            // Sight and discovery edits both stamp their plot. Update only
            // those bits and invalidate exploration scores in the first ring.
            for p in dirty {
                let i = p.index();
                let revealed = mover.discovered.contains(i);
                if self.discovered.contains(i) != revealed {
                    if revealed {
                        self.discovered.insert(i);
                    } else {
                        self.discovered.remove(i);
                    }
                    for n in g.neighbors_raw(p) {
                        if n.is_some() {
                            *self.plots[n.index()].unseen_neighbors.get_mut() = 0;
                        }
                    }
                }
                let visible = mover.visible.contains(i);
                if self.last_visible.contains(i) != visible {
                    if visible {
                        self.last_visible.insert(i);
                    } else {
                        self.last_visible.remove(i);
                    }
                }
                let plot = &mut self.plots[i];
                *plot.flags.get_mut() = 0;
                let previous = std::mem::take(&mut plot.occupants);
                if s.has_any_unit(p) {
                    for u in s.units_at(p).filter_map(|id| s.units().get(id)) {
                        if player.is_none_or(|pl| crate::visibility::sees_unit(s, pl, u)) {
                            project(self, u);
                        }
                    }
                }
                // Friendly traffic and newly visible empty plots change
                // occupancy without changing anyone's control zone.
                if !terrain_changed
                    && previous.controllers == self.plots[p.index()].occupants.controllers
                {
                    continue;
                }
                if !has_control_changes {
                    affected.grow(len);
                    affected.clear();
                    has_control_changes = true;
                }
                affected.insert(p.index());
                for n in g.neighbors_raw(p) {
                    if n.is_some() {
                        affected.insert(n.index());
                    }
                }
            }
            if !has_control_changes {
                return Some(());
            }
            // All controllers are current. Rebuild each overlapping zone once,
            // including any coverage left behind when a source moves away.
            let hostile = |site: Site| site.owner.is_some_and(|o| self.war.contains(o.index()));
            for i in affected.iter_ones() {
                let target = PlotId::from_index(i);
                let here = map.site(target);
                let mut control = if here.tile && hostile(here) { SITE } else { 0 };
                for (dir, n) in g.neighbors_raw(target).into_iter().enumerate() {
                    if n.is_none() {
                        continue;
                    }
                    let near = map.site(n);
                    if near.adjacent && hostile(near) {
                        control |= SITE;
                    }
                    if zoc::crosses(map.tile(n).city(), map.tile(target).river(dir)) {
                        control |= self.plots[n.index()].occupants.controllers;
                    }
                }
                if control != 0 {
                    self.projected.insert(i);
                }
                self.plots[i].control = control;
            }
            return Some(());
        }
        // Project from current sources even when no tile change was
        // recorded. Detection can change the set of projected units.
        // A self-observed layer can retain unrelated lazy flags and
        // exploration scores if all site edits are still available.
        self.religious_zoc.clear();
        if sparse {
            for i in self.projected.iter_ones() {
                let plot = &mut self.plots[i];
                plot.occupants = Occupants::default();
                plot.control = 0;
                *plot.flags.get_mut() = 0;
            }
            for p in map.site_edits(self.site_count) {
                *self.plots[p.index()].flags.get_mut() = 0;
            }
            self.last_visible
                .replace_diff(&mover.visible, |i| *self.plots[i].flags.get_mut() = 0);
            self.discovered.replace_diff(&mover.discovered, |i| {
                *self.plots[i].flags.get_mut() = 0;
                for p in g.neighbors_raw(PlotId::from_index(i)) {
                    if p.is_some() {
                        *self.plots[p.index()].unseen_neighbors.get_mut() = 0;
                    }
                }
            });
        } else {
            self.projected.grow(len);
            self.last_visible.clone_from(&mover.visible);
            self.plots.clear();
            self.plots.resize_with(len, PlotNav::default);
            self.discovered.clone_from(&mover.discovered);
        }
        self.projected.clear();
        if let Some(id) = observer {
            let player = s.players().get(id)?;
            for u in s
                .visible_units(&player.visible)
                .filter_map(|id| s.units().get(id))
            {
                if crate::visibility::sees_unit(s, player, u) {
                    project(self, u);
                }
            }
        } else {
            for (_, u) in s.units().iter() {
                project(self, u);
            }
        }
        // IsInEnemyZOC tests districts and improvements without consulting
        // sight. A scout pays for a city or encampment it has never seen
        // (Online 57919 and 61287, Standard 45, 89000 and 200853).
        for &p in map.sources() {
            let site = map.site(p);
            if !site.owner.is_some_and(|id| self.war.contains(id.index())) {
                continue;
            }
            if site.tile {
                self.projected.insert(p.index());
                self.plots[p.index()].control |= SITE;
            }
            if site.adjacent {
                for n in g.neighbors_raw(p) {
                    if n.is_some() {
                        self.projected.insert(n.index());
                        self.plots[n.index()].control |= SITE;
                    }
                }
            }
        }
        Some(())
    }
}

impl<'a> Nav<'a> {
    #[inline]
    pub(super) fn flags(&self, p: PlotId) -> PlotFlags {
        let plot = &self.layer.plots[p.index()];
        let bits = plot.flags.load(Relaxed);
        if bits != 0 {
            return PlotFlags(bits);
        }
        self.compile_flags(p, plot)
    }

    #[inline(never)]
    fn compile_flags(&self, p: PlotId, plot: &PlotNav) -> PlotFlags {
        let i = p.index();
        let explored = self.explored(p);
        let mut bits = PlotFlags::READY
            | (u16::from(self.mover.discovered.contains(i)) * PlotFlags::REVEALED)
            | (u16::from(self.mover.visible.contains(i)) * PlotFlags::VISIBLE)
            | (u16::from(explored) * PlotFlags::EXPLORED);
        if plot.occupants != Occupants::default() {
            bits |= PlotFlags::OCCUPIED;
        }
        let site = self.map.site(p);
        if let Some(owner) = site.owner {
            if self.layer.war.contains(owner.index()) {
                bits |= PlotFlags::HOSTILE;
            }
            if explored {
                if owner == self.mover.id {
                    bits |= PlotFlags::OWNED;
                }
                if !self.layer.open.contains(owner.index()) {
                    bits |= PlotFlags::CLOSED;
                }
                if self.guarded(site).is_some() {
                    bits |= PlotFlags::GUARDED;
                }
            }
        }
        plot.flags.store(bits, Relaxed);
        PlotFlags(bits)
    }

    pub(super) fn unseen_neighbors(&self, p: PlotId) -> u32 {
        let slot = &self.layer.plots[p.index()].unseen_neighbors;
        let value = slot.load(Relaxed);
        if value != 0 {
            return u32::from(value - 1);
        }
        let count = self
            .geometry
            .neighbors_raw(p)
            .into_iter()
            .filter(|n| n.is_some() && !self.mover.discovered.contains(n.index()))
            .count() as u8;
        slot.store(count + 1, Relaxed);
        u32::from(count)
    }

    #[inline]
    pub(super) fn masked_tile(&self, p: PlotId, flags: PlotFlags) -> TileNav {
        if flags.explored() {
            self.map.tile(p)
        } else {
            self.unexplored
        }
    }
    #[inline]
    pub(super) fn occupants(&self, p: PlotId) -> Occupants {
        self.layer.plots[p.index()].occupants
    }
    #[inline]
    pub(super) fn explored(&self, p: PlotId) -> bool {
        self.explored.is_none_or(|seen| seen.contains(p.index()))
    }
    #[inline]
    pub(super) fn tile(&self, p: PlotId) -> TileNav {
        if self.explored(p) {
            self.map.tile(p)
        } else {
            self.unexplored
        }
    }
    /// The board itself. Only pricing across the frontier and ordered
    /// candidates beyond it may read a plot the player hasn't explored.
    #[inline]
    pub(super) fn beyond(&self, p: PlotId) -> TileNav {
        self.map.tile(p)
    }
    #[inline]
    fn site(&self, p: PlotId) -> Site {
        if self.explored(p) {
            self.map.site(p)
        } else {
            Site::default()
        }
    }
    fn links(&self) -> impl Iterator<Item = (PlotId, PlotId, u32)> + 'a {
        let exits = self.exits;
        self.map
            .links()
            .iter()
            .copied()
            .filter(move |(a, b, _)| exits.contains(a.index()) && exits.contains(b.index()))
    }
    pub(super) fn has_portals(&self) -> bool {
        self.max_span != 0
    }
    pub(super) fn portals(&self, p: PlotId) -> impl Iterator<Item = PlotId> + 'a {
        let exits = self.exits;
        let row = if self.max_span != 0 && exits.contains(p.index()) {
            self.map.exits(p)
        } else {
            &[]
        };
        row.iter()
            .copied()
            .filter(move |to| exits.contains(to.index()))
    }
    pub(super) fn owner(&self, p: PlotId) -> Option<PlayerId> {
        self.site(p).owner
    }
    pub(super) fn embarked(&self, p: PlotId) -> bool {
        !self.tile(p).land()
    }
    pub(super) fn hostile_fortification(&self, p: PlotId) -> bool {
        let site = self.map.site(p);
        site.fortified
            && site
                .owner
                .is_some_and(|id| self.layer.war.contains(id.index()))
    }
    pub(super) fn hostile(&self, p: PlotId) -> bool {
        self.owner(p)
            .is_some_and(|id| self.layer.war.contains(id.index()))
    }

    pub(super) fn territory(&self, p: PlotId) -> usize {
        use crate::modifiers::MovementSite::*;
        let site = self.site(p);
        let layer = self.layer;
        let row = match (site.owner, site.vegetation) {
            (None, false) => Neutral,
            (None, true) => NeutralVegetation,
            (Some(id), true) if layer.key.is_some_and(|k| k.0 == id) => OwnedVegetation,
            (Some(id), true) if layer.friendly.contains(id.index()) => FriendlyVegetation,
            (Some(id), false) if layer.friendly.contains(id.index()) => Friendly,
            (Some(id), true) if layer.war.contains(id.index()) => HostileVegetation,
            (Some(id), false) if layer.war.contains(id.index()) => Hostile,
            (_, true) => ForeignVegetation,
            (_, false) => Foreign,
        };
        row as usize
    }

    pub(super) fn defended(&self, mask: u16, p: PlotId) -> bool {
        // BreadthFirstPathValid tests IsCombat on the visible occupants.
        // Even an aircraft that can be overrun ends expansion (52, 1936707).
        let occupants = self.layer.plots[p.index()].occupants;
        occupants.defender(mask)
            || occupants.parked_combat_air && mask & c6_rules::UnitDef::PRIMARY != 0
    }
    pub(super) fn occupied(&self, mask: u16, p: PlotId) -> bool {
        self.layer.plots[p.index()].occupants.conflict(mask)
    }
    pub(super) fn conflict(&self, profile: &UnitMoveProfile, p: PlotId) -> bool {
        self.occupied(profile.formations, p)
    }

    /// Observer-wide lower bound, even before a unit profile or component
    /// labels have been prepared. Include route discounts on long jumps.
    pub(super) fn minimum_per_hex(&self) -> u32 {
        self.map.minimum() / self.max_span.max(1)
    }

    /// Only use a geometric cutoff in a portal-free view.
    pub(super) fn direct_minimum(&self) -> Option<u32> {
        Some(self.map.minimum()).filter(|&n| n > 0 && self.max_span == 0)
    }

    /// A discounted edge must enter a route or bridge tile. Until the first
    /// such destination the unit pays at least one MP per step. Grant the
    /// global best discount for every subsequent edge, even off the network.
    pub(super) fn step_bound(
        &self,
        g: &HexGeometry,
        origin: PlotId,
        budget: u32,
        minimum: u32,
    ) -> u32 {
        let ordinary = budget / Mp::ONE.q8();
        if minimum >= Mp::ONE.q8() || budget < minimum {
            return ordinary;
        }
        let mut before = ordinary + 1;
        for (p, d) in g.in_radius(origin, ordinary + 1).skip(1) {
            if d <= before && self.tile(p).minimum() < Mp::ONE {
                before = d - 1;
                if before == 0 {
                    break;
                }
            }
        }
        if before > ordinary {
            ordinary
        } else {
            before + (budget - before * Mp::ONE.q8()) / minimum
        }
    }

    #[inline]
    fn guarded(&self, site: Site) -> Option<bool> {
        site.guarded(self.layer.key?.0, |id| self.layer.war.contains(id.index()))
    }

    #[inline]
    pub(super) fn edge(&self, from: PlotId, to: PlotId, dir: usize) -> Edge {
        self.edge_tiles(from, self.tile(from), self.tile(to), to, dir, from != to)
    }

    #[inline(always)]
    pub(super) fn edge_tiles(
        &self,
        origin: PlotId,
        from: TileNav,
        destination: TileNav,
        to: PlotId,
        dir: usize,
        check_shore: bool,
    ) -> Edge {
        let site = self.site(to);
        Edge {
            from,
            offshore: check_shore && destination.offshore(self.geometry, origin, |p| self.tile(p)),
            to: destination,
            dir,
            portal_river: dir == 6 && from.portal_river(self.geometry, origin, to),
            closed: site
                .owner
                .is_some_and(|id| !self.layer.open.contains(id.index())),
            owner: site.owner,
            guarded: self.guarded(site),
            occupants: self.layer.plots[to.index()].occupants,
        }
    }

    /// Ignore the incoming direction when checking the tile itself.
    #[inline]
    pub(super) fn passable(&self, profile: &UnitMoveProfile, p: PlotId) -> bool {
        profile.can_enter(self.edge(p, p, 0), self.embarked(p))
    }

    /// A best-case approach to this plot has the same route, no river
    /// crossing, and no domain transition. It cannot cost more than any
    /// real incoming edge. Keep the shared terrain and entry rules.
    #[inline]
    pub(super) fn minimum_entry(&self, profile: &UnitMoveProfile, p: PlotId) -> Option<Mp> {
        let mut edge = self.edge(p, p, 0);
        edge.from = edge.from.without_rivers();
        profile.step(edge, self.embarked(p)).map(|s| s.cost)
    }

    /// IsInEnemyZOC checks damaging improvements first. After that,
    /// a controller on the requested destination cancels the entire
    /// slowdown even when another enemy also controls this approach.
    pub(super) fn destination_exempts(
        &self,
        geom: &HexGeometry,
        profile: &UnitMoveProfile,
        to: PlotId,
        embarked: bool,
        goal: PlotId,
    ) -> bool {
        if self.conflict(profile, to) {
            return false;
        }
        let Some(dir) = geom.direction_between(to, goal) else {
            return false;
        };
        let layer = self.layer;
        let hostile = |site: Site| site.owner.is_some_and(|id| layer.war.contains(id.index()));
        let here = self.map.site(to);
        if layer.plots[to.index()].control & SITE != 0
            && (here.tile && hostile(here)
                || geom
                    .neighbors_raw(to)
                    .into_iter()
                    .filter(|p| p.is_some())
                    .any(|p| {
                        let site = self.map.site(p);
                        site.adjacent_damage && hostile(site)
                    }))
        {
            return false;
        }
        // District control and its destination exception both use the
        // live board, even beyond the frontier (Windows 56, 1288106).
        let site = self.map.site(goal);
        if site.defensible && hostile(site) {
            return true;
        }
        if !zoc::crosses(self.tile(goal).city(), self.tile(to).river(dir as usize)) {
            return false;
        }
        let sea = embarked
            || profile.lead.domain == Domain::Sea
            || profile.partners().any(|m| m.domain == Domain::Sea);
        let source = layer.plots[goal.index()].occupants;
        if profile.lead.stack & c6_rules::UnitDef::PRIMARY != 0 {
            source.controllers & (if sea { SEA } else { LAND }) != 0
        } else {
            !sea && profile.lead.stack == c6_rules::UnitDef::RELIGIOUS
                && layer.religious_zoc.iter().any(|&(p, src, faith)| {
                    p == to && src == goal && faith != profile.lead.religion
                })
        }
    }

    #[inline]
    pub(super) fn in_control_zone(
        &self,
        profile: &UnitMoveProfile,
        to: PlotId,
        embarked: bool,
    ) -> bool {
        profile.zoc && self.control_zones(profile, embarked)(to)
    }

    // Ordered moves use the starting domain throughout the route.
    // Resolve the whole formation once, even for mixed escorts.
    #[inline]
    pub(super) fn control_zones(
        &self,
        profile: &UnitMoveProfile,
        embarked: bool,
    ) -> impl Fn(PlotId) -> bool {
        let layer = self.layer;
        let sea = embarked
            || profile.lead.domain == Domain::Sea
            || profile.partners().any(|m| m.domain == Domain::Sea);
        let primary = profile.lead.stack & c6_rules::UnitDef::PRIMARY != 0;
        let mask = if !profile.zoc {
            0
        } else if primary {
            SITE | if sea { SEA } else { LAND }
        } else {
            SITE
        };
        let religious =
            profile.zoc && !primary && !sea && profile.lead.stack == c6_rules::UnitDef::RELIGIOUS;
        let religion = profile.lead.religion;
        move |to| {
            layer.plots[to.index()].control & mask != 0
                || religious
                    && layer
                        .religious_zoc
                        .iter()
                        .any(|&(p, _, faith)| p == to && faith != religion)
        }
    }
}

/// The live plot if this player has explored it, else impassable.
pub(super) fn observed_tile(s: &GameState, viewer: &crate::state::Player, p: PlotId) -> TileNav {
    if viewer.discovered.contains(p.index()) {
        TileNav::live(s, p)
    } else {
        TileNav::unknown()
    }
}

/// An attack ignores movement blockers on the destination. Keep the
/// territory and district tests for each member of the attacking group.
pub(super) fn attack_edge(
    s: &GameState,
    viewer: &crate::state::Player,
    owner: PlayerId,
    origin: PlotId,
    target: PlotId,
    dir: usize,
) -> Edge {
    let site = if viewer.discovered.contains(target.index()) {
        Site::live(s, target)
    } else {
        Site::default()
    };
    let to = observed_tile(s, viewer, target);
    Edge {
        from: observed_tile(s, viewer, origin),
        offshore: to.offshore(s.board().geometry(), origin, |p| {
            observed_tile(s, viewer, p)
        }),
        to,
        dir,
        portal_river: false,
        owner: site.owner,
        closed: site.owner.is_some_and(|host| {
            (owner == viewer.id || host == viewer.id || s.diplomacy().has_met(viewer.id, host))
                && !super::borders::can_enter(s, owner, Some(host))
        }),
        guarded: site.guarded(owner, |host| s.is_at_war(owner, host)),
        occupants: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Board, PlayerKind};
    use crate::world::spawn_unit;
    use c6_core::{GovernmentKind, RouteTier, UnitKind};
    use c6_rules::{Feature, Terrain};

    #[test]
    fn region_labels_match_a_flood_fill_including_the_wrap_seam() {
        let mut regions = Components::default();
        for width in 1..=4 {
            for wrap in [false, true] {
                let g = HexGeometry::new(width, 3, wrap);
                let n = g.plot_count();
                for mask in 0..1u32 << n {
                    let pass = |p: PlotId| mask & (1 << p.index()) != 0;
                    regions.label(&g, pass);

                    let mut expected = vec![0; n];
                    let mut stack = Vec::new();
                    for i in 0..n {
                        let start = PlotId::from_index(i);
                        if expected[i] != 0 || !pass(start) {
                            continue;
                        }
                        let label = i as u32 + 1;
                        expected[i] = label;
                        stack.push(start);
                        while let Some(p) = stack.pop() {
                            for q in g.neighbors_raw(p) {
                                if q.is_some() && expected[q.index()] == 0 && pass(q) {
                                    expected[q.index()] = label;
                                    stack.push(q);
                                }
                            }
                        }
                    }
                    assert_eq!(
                        regions.labels, expected,
                        "width={width} wrap={wrap} mask={mask}"
                    );
                }
            }
        }
    }

    #[test]
    fn incremental_layers_match_rebuilds_after_edits() {
        assert_eq!(std::mem::size_of::<PlotNav>(), 16);
        let mut state = GameState::new(
            Board::new(12, 9, true, Terrain::Grassland),
            crate::GameSettings::default(),
        );
        let mut runtime = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut runtime);
        let mut add = || w.add_player(String::new(), PlayerKind::Major, GovernmentKind::Chiefdom);
        let actor = add();
        let other = add();
        let third = add();
        let p = PlotId::new;
        let friend = spawn_unit(&mut w, actor, UnitKind::Warrior, p(23), None);
        let enemy = spawn_unit(&mut w, other, UnitKind::Warrior, p(61), None);
        let settler = spawn_unit(&mut w, other, UnitKind::Settler, p(64), None);
        let city = crate::lifecycle::apply_found_city(&mut w, other, settler, p(64), String::new());
        let mut nav = Navigation::default();
        let mut check = |s: &GameState| {
            for view in [
                NavView::Actual,
                NavView::Observed(actor),
                NavView::Observed(other),
                NavView::Explore(actor, Domain::Land),
                NavView::Explore(actor, Domain::Sea),
            ] {
                let current = nav.prepare(s, actor, view).unwrap();
                let mut fresh = Navigation::default();
                let rebuilt = fresh.prepare(s, actor, view).unwrap();
                let mover = s.players().get(actor).unwrap();
                for i in 0..s.board().plot_count() {
                    let pos = PlotId::from_index(i);
                    let flags = current.flags(pos);
                    assert_eq!(flags, rebuilt.flags(pos), "{view:?} at {i}");
                    assert_eq!(flags.revealed(), mover.discovered.contains(i));
                    assert_eq!(flags.visible(), mover.visible.contains(i));
                    assert_eq!(flags.explored(), current.explored(pos));
                    assert_eq!(flags.owned(), current.owner(pos) == Some(actor));
                    let edge = rebuilt.edge(pos, pos, 0);
                    assert_eq!(flags.closed(), edge.closed);
                    assert_eq!(flags.guarded(), edge.guarded);
                    assert_eq!(flags.empty(), edge.occupants == Occupants::default());
                    assert_eq!(current.occupants(pos), edge.occupants);
                    assert_eq!(
                        current.layer.plots[i].control,
                        rebuilt.layer.plots[i].control
                    );
                    assert_eq!(current.unseen_neighbors(pos), rebuilt.unseen_neighbors(pos));
                }
            }
        };
        check(w.state());
        w.set_war(actor, other, true);
        check(w.state());
        for plot in [p(61), p(62), p(64), p(60), p(71)] {
            w.set_plot_discovered(actor, plot, true);
            w.set_plot_visible(actor, plot, true);
        }
        check(w.state());
        // Neither a mover update nor an unrelated war changes our
        // access. Dirty plots still need their incremental updates.
        w.set_era_score(actor, 5);
        super::super::placement::relocate(&mut w, friend, p(24));
        check(w.state());
        w.set_war(other, third, true);
        super::super::placement::relocate(&mut w, enemy, p(62));
        check(w.state());
        w.set_river(p(62), c6_core::Direction::East);
        check(w.state());
        w.set_plot_visible(actor, p(62), false);
        w.set_plot_detected(actor, p(62), true);
        w.set_plot_discovered(actor, p(60), false);
        check(w.state());
        w.set_route(p(62), RouteTier::Railroad);
        w.set_feature(p(60), Feature::Woods);
        check(w.state());
        // Revisit a layer after many unrelated updates. Check a hidden
        // ownership change, renewed sight, and both ends of enemy motion.
        w.set_plot_discovered(actor, p(8), true);
        check(w.state());
        w.claim_plot_for_city(city, p(8));
        w.set_plot_visible(actor, p(62), true);
        for score in 0..140 {
            w.set_era_score(actor, score);
        }
        check(w.state());
        super::super::placement::relocate(&mut w, enemy, p(61));
        for score in 0..140 {
            w.set_era_score(actor, score);
        }
        check(w.state());
        // A short update can hide an empty plot, then a later sparse
        // rebuild can restore its original sight. The intervening cached
        // flags must still be evicted when the snapshots agree.
        w.set_plot_visible(actor, p(60), true);
        for score in 0..140 {
            w.set_era_score(actor, score);
        }
        check(w.state());
        w.set_plot_visible(actor, p(60), false);
        check(w.state());
        w.set_plot_visible(actor, p(60), true);
        for score in 0..140 {
            w.set_era_score(actor, score);
        }
        check(w.state());
        // If the site history overflows, all records must be rebuilt.
        for i in 9..90 {
            if w.state().board().owner(p(i)).is_none() {
                w.claim_plot_for_city(city, p(i));
            }
        }
        for score in 0..140 {
            w.set_era_score(actor, score);
        }
        check(w.state());
        w.set_war(actor, other, false);
        check(w.state());
        check(&w.state().clone());

        // Units that ignore control do not need an on-map position.
        let state = w.state();
        let mut profile = UnitMoveProfile::new(state, state.units().get(friend).unwrap()).unwrap();
        profile.zoc = false;
        let current = nav.prepare(state, actor, NavView::Actual).unwrap();
        assert!(!current.in_control_zone(&profile, PlotId::NONE, false));
    }
}
