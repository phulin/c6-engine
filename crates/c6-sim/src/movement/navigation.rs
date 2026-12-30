//! Movement queries read one live map through a player's own masks. Explored
//! plots are always current, exactly as Civ 6 prices them. Current sight
//! decides only which units are known. Occupancy and zones of control are
//! relative to the moving player and updated from changed plots.
use super::zoc::{self, Site};
use super::{
    StepCost,
    profile::{Edge, Occupants, TileNav, UnitMoveProfile},
};
use crate::SimRuntime;
use crate::state::GameState;
use c6_core::{BitMask64, BitSet, EntityId, HexGeometry, MovementPoints as Mp, PlayerId, PlotId};
use c6_rules::{CompiledRules, Domain};

mod live;
pub(super) use live::Costs;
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

#[derive(Default, Debug, PartialEq)]
struct Layer {
    // The mover and the player whose sight reveals the other units.
    key: Option<(PlayerId, Option<PlayerId>)>,
    branch: u64,
    tick: u64,
    occupants: Vec<Occupants>,
    land_zoc: BitSet,
    sea_zoc: BitSet,
    site_zoc: BitSet,
    // A religious source controls units of another faith even at peace.
    religious_zoc: Vec<(PlotId, PlotId, Option<c6_core::ReligionId>)>,
    friendly: BitMask64,
    war: BitMask64,
    open: BitMask64,
}

/// The live map as one player may use it, with one mover's occupancy.
#[derive(Clone, Copy)]
pub(crate) struct Nav<'a> {
    pub(super) map: &'a LiveMap,
    layer: &'a Layer,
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
            && self.occupants == layer.occupants
        {
            return true;
        }
        self.version = nav.map.version();
        self.actor = actor;
        self.occupants.clone_from(&layer.occupants);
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
        stack: &mut Vec<PlotId>,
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
        let labels = &mut self.labels;
        let n = nav.map.plot_count();
        labels.clear();
        labels.resize(n, 0);
        for i in 0..n {
            let start = PlotId::from_index(i);
            if labels[i] != 0 || !pass(nav.tile(start)) {
                continue;
            }
            let label = i as u32 + 1;
            labels[i] = label;
            stack.push(start);
            while let Some(p) = stack.pop() {
                for n in geom.neighbors_raw(p) {
                    if n.is_some() && labels[n.index()] == 0 && pass(nav.tile(n)) {
                        labels[n.index()] = label;
                        stack.push(n);
                    }
                }
            }
        }
        self.span.clear();
        if portals && nav.max_span != 0 {
            self.merge(nav);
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
    pending: Vec<PlotId>,
}

impl Regions {
    /// Label the map again before the next check, if it has changed.
    pub fn distrust(&mut self) {
        self.land.distrusted = true;
        self.sea.distrusted = true;
    }

    fn land(&mut self, g: &HexGeometry, nav: &Nav<'_>) -> &[u32] {
        self.land
            .prepare(g, nav, &mut self.pending, true, TileNav::land);
        &self.land.labels
    }
    fn sea(&mut self, g: &HexGeometry, nav: &Nav<'_>) -> &[u32] {
        self.sea
            .prepare(g, nav, &mut self.pending, false, TileNav::sea);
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
        r: &CompiledRules,
        s: &'a GameState,
        rt: &'a SimRuntime,
        actor: PlayerId,
        view: NavView,
    ) -> Option<Nav<'a>> {
        view_of(
            self.layers
                .iter()
                .find(|l| l.key == Some((actor, view.observer())))
                .unwrap_or(&self.empty),
            r,
            s,
            rt,
            actor,
            view,
        )
    }

    pub(super) fn prepare<'a>(
        &'a mut self,
        r: &CompiledRules,
        s: &'a GameState,
        rt: &'a SimRuntime,
        actor: PlayerId,
        view: NavView,
    ) -> Option<Nav<'a>> {
        Some(self.open(r, s, rt, actor, view)?.0)
    }

    pub(super) fn open<'a>(
        &'a mut self,
        r: &CompiledRules,
        s: &'a GameState,
        rt: &'a SimRuntime,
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
            layer.refresh(r, s, rt, actor, view.observer())?;
            layer.branch = d.branch();
            layer.tick = d.tick;
        }
        let viewer = view.observer().unwrap_or(actor).index();
        if self.regions.len() <= viewer {
            self.regions.resize_with(viewer + 1, Regions::default);
        }
        Some((
            view_of(layer, r, s, rt, actor, view)?,
            &mut self.regions[viewer],
        ))
    }
}

fn view_of<'a>(
    layer: &'a Layer,
    r: &CompiledRules,
    s: &'a GameState,
    rt: &'a SimRuntime,
    actor: PlayerId,
    view: NavView,
) -> Option<Nav<'a>> {
    let exits = &s
        .players()
        .get(view.observer().unwrap_or(actor))?
        .discovered;
    let mut nav = Nav {
        map: rt.live_map(r, s),
        layer,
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
        r: &CompiledRules,
        s: &GameState,
        rt: &SimRuntime,
        actor: PlayerId,
        observer: Option<PlayerId>,
    ) -> Option<()> {
        let map = rt.live_map(r, s);
        let d = s.derived();
        let full = self.branch != d.branch()
            || self.tick < d.diplomacy
            || d.player_tick[actor.index()] > self.tick;
        if full {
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
                let known = observer.is_none_or(|o| o == id || s.diplomacy().has_met(o, id));
                if !known || super::borders::can_enter(r, s, actor, Some(id)) {
                    self.open.insert(id.index());
                }
            }
        }
        let len = map.plot_count();
        let g = s.board().geometry();
        let mut dirty = Vec::new();
        if full {
            for z in [&mut self.land_zoc, &mut self.sea_zoc, &mut self.site_zoc] {
                if z.len() != len {
                    *z = BitSet::new(len)
                } else {
                    z.clear()
                }
            }
            self.religious_zoc.clear();
            self.occupants.clear();
            self.occupants.resize(len, Occupants::default());
        } else {
            dirty.extend(d.changed_plots(self.tick));
            if dirty.is_empty() {
                return Some(());
            }
            self.religious_zoc
                .retain(|&(_, source, _)| !dirty.contains(&source));
            for &p in &dirty {
                self.occupants[p.index()] = Occupants::default();
            }
        }
        // Detection depends on the observer, while hostility and stacking
        // depend on the moving player.
        let mut project = |u: &crate::state::Unit| {
            let i = u.plot.index();
            let def = r.unit(u.kind);
            let enemy = self.war.contains(u.owner.index());
            self.occupants[i].add(
                def,
                u.owner == actor,
                enemy,
                def.domain == Domain::Air && s.flight(u.id).is_some_and(|f| f.patrol.is_some()),
            );
            self.occupants[i].embarked_defender |= enemy && u.embarked && def.is_combat();
            let religious = def.stack_bit() == c6_rules::UnitDef::RELIGIOUS;
            if u.owner == actor
                || u.hp <= 0
                || (!religious && (!enemy || !zoc::projects(r, s, u)))
                // An actual arrival adds first-ring detection. Observed
                // searches already filtered the roster before projection.
                || !crate::visibility::foreign_visible_with_detection(r, u)
            {
                return;
            }
            if !religious {
                self.occupants[i].land_controller |= def.domain == Domain::Land;
                self.occupants[i].sea_controller |= def.domain == Domain::Sea;
            }
            let z = match def.domain {
                Domain::Sea => &mut self.sea_zoc,
                Domain::Land => &mut self.land_zoc,
                Domain::Air => return,
            };
            let city = map.tile(u.plot).city();
            for (dir, n) in g.neighbors_raw(u.plot).into_iter().enumerate() {
                if n.is_some() && zoc::crosses(city, map.tile(n).river((dir + 3) % 6)) {
                    if religious {
                        self.religious_zoc.push((n, u.plot, u.religion));
                    } else {
                        z.insert(n.index());
                    }
                }
            }
        };
        if !full {
            let player = observer.and_then(|id| s.players().get(id));
            for &p in &dirty {
                for u in s.units_at(p).filter_map(|id| s.units().get(id)) {
                    if player.is_none_or(|pl| {
                        pl.visible.contains(p.index()) && crate::visibility::sees_unit(r, s, pl, u)
                    }) {
                        project(u);
                    }
                }
            }
            // Several sources can cover the same target. Recompute the union
            // from the six adjacent controllers when a source leaves.
            for &p in &dirty {
                for target in
                    std::iter::once(p).chain(g.neighbors_raw(p).into_iter().filter(|x| x.is_some()))
                {
                    let i = target.index();
                    let here = map.site(target);
                    let hostile =
                        |site: Site| site.owner.is_some_and(|o| self.war.contains(o.index()));
                    let mut site = here.tile && hostile(here);
                    let (mut land, mut sea) = (false, false);
                    for (dir, n) in g.neighbors_raw(target).into_iter().enumerate() {
                        if n.is_none() {
                            continue;
                        }
                        let near = map.site(n);
                        site |= near.adjacent && hostile(near);
                        if zoc::crosses(map.tile(n).city(), map.tile(target).river(dir)) {
                            land |= self.occupants[n.index()].land_controller;
                            sea |= self.occupants[n.index()].sea_controller;
                        }
                    }
                    for (set, on) in [
                        (&mut self.land_zoc, site || land),
                        (&mut self.sea_zoc, site || sea),
                        (&mut self.site_zoc, site),
                    ] {
                        if on {
                            set.insert(i);
                        } else {
                            set.remove(i);
                        }
                    }
                }
            }
            return Some(());
        } else if let Some(id) = observer {
            let player = s.players().get(id)?;
            for u in s
                .visible_units(&player.visible)
                .filter_map(|id| s.units().get(id))
            {
                if crate::visibility::sees_unit(r, s, player, u) {
                    project(u);
                }
            }
        } else {
            for (_, u) in s.units().iter() {
                project(u);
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
            for z in [&mut self.land_zoc, &mut self.sea_zoc, &mut self.site_zoc] {
                if site.tile {
                    z.insert(p.index());
                }
                if site.adjacent {
                    for n in g.neighbors_raw(p) {
                        if n.is_some() {
                            z.insert(n.index());
                        }
                    }
                }
            }
        }
        Some(())
    }
}

impl<'a> Nav<'a> {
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

    pub(super) fn occupied(&self, mask: u8, p: PlotId) -> bool {
        self.layer.occupants[p.index()].conflict(mask)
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
    fn guarded(&self, p: PlotId) -> Option<bool> {
        self.site(p)
            .guarded(self.layer.key?.0, |id| self.layer.war.contains(id.index()))
    }

    #[inline]
    pub(super) fn edge(&self, from: PlotId, to: PlotId, dir: usize) -> Edge {
        self.edge_tiles(from, self.tile(from), self.tile(to), to, dir)
    }

    #[inline(always)]
    pub(super) fn edge_tiles(
        &self,
        origin: PlotId,
        from: TileNav,
        destination: TileNav,
        to: PlotId,
        dir: usize,
    ) -> Edge {
        let site = self.site(to);
        Edge {
            from,
            source_claimed: self.owner(origin).is_some(),
            to: destination,
            dir,
            closed: site
                .owner
                .is_some_and(|id| !self.layer.open.contains(id.index())),
            owner: site.owner,
            guarded: self.guarded(to),
            occupants: self.layer.occupants[to.index()],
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

    #[inline(always)]
    pub(super) fn step<const SOLO: bool>(
        &self,
        profile: &UnitMoveProfile,
        from: PlotId,
        to: PlotId,
        dir: usize,
        embarked: bool,
    ) -> Option<StepCost> {
        self.step_edge::<SOLO>(profile, self.edge(from, to, dir), to, embarked)
    }

    #[inline(always)]
    pub(super) fn step_edge<const SOLO: bool>(
        &self,
        profile: &UnitMoveProfile,
        edge: Edge,
        to: PlotId,
        embarked: bool,
    ) -> Option<StepCost> {
        let mut step = if SOLO {
            profile.lead.step(edge, embarked, true).ok()?
        } else {
            profile.step(edge, embarked)?
        };
        step.triggers_zoc = self.in_control_zone(profile, to, step.next_embarked);
        Some(step)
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
        if layer.site_zoc.contains(to.index())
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
        if self.guarded(goal) == Some(true) {
            return true;
        }
        if !zoc::crosses(self.tile(goal).city(), self.tile(to).river(dir as usize)) {
            return false;
        }
        let sea = embarked
            || profile.lead.domain == Domain::Sea
            || profile.partners().any(|m| m.domain == Domain::Sea);
        let source = layer.occupants[goal.index()];
        if profile.lead.stack & c6_rules::UnitDef::PRIMARY != 0 {
            if sea {
                source.sea_controller
            } else {
                source.land_controller
            }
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
        let i = to.index();
        let layer = self.layer;
        let sea = embarked
            || profile.lead.domain == Domain::Sea
            || profile.partners().any(|m| m.domain == Domain::Sea);
        profile.zoc
            && if profile.lead.stack & c6_rules::UnitDef::PRIMARY == 0 {
                layer.site_zoc.contains(i)
                    || (!sea
                        && profile.lead.stack == c6_rules::UnitDef::RELIGIOUS
                        && layer
                            .religious_zoc
                            .iter()
                            .any(|&(p, _, faith)| p == to && faith != profile.lead.religion))
            } else if sea {
                layer.sea_zoc.contains(i)
            } else {
                layer.land_zoc.contains(i)
            }
    }
}

/// The live plot if this player has explored it, else impassable.
pub(super) fn observed_tile(
    r: &CompiledRules,
    s: &GameState,
    viewer: &crate::state::Player,
    p: PlotId,
) -> TileNav {
    if viewer.discovered.contains(p.index()) {
        TileNav::live(r, s, p)
    } else {
        TileNav::unknown()
    }
}

/// An attack ignores movement blockers on the destination. Keep the
/// territory and district tests for each member of the attacking group.
pub(super) fn attack_edge(
    r: &CompiledRules,
    s: &GameState,
    viewer: &crate::state::Player,
    owner: PlayerId,
    from: TileNav,
    target: PlotId,
    dir: usize,
) -> Edge {
    let site = if viewer.discovered.contains(target.index()) {
        Site::live(r, s, target)
    } else {
        Site::default()
    };
    Edge {
        from,
        // Attack legality calls entry only, without charging movement.
        source_claimed: false,
        to: observed_tile(r, s, viewer, target),
        dir,
        owner: site.owner,
        closed: site.owner.is_some_and(|host| {
            (owner == viewer.id || host == viewer.id || s.diplomacy().has_met(viewer.id, host))
                && !super::borders::can_enter(r, s, owner, Some(host))
        }),
        guarded: site.guarded(owner, |host| s.is_at_war(owner, host)),
        occupants: Default::default(),
    }
}
