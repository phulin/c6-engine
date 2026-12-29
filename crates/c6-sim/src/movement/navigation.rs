//! Lazily derived plot data, connectivity and actor-relative occupancy/ZoC.
//! The live board never supplies hidden terrain or units to an observed search.
use super::zoc::{self, Site};
use super::{
    StepCost,
    profile::{Edge, Occupants, TileNav, UnitMoveProfile},
};
use c6_core::{BitMask64, BitSet, EntityId, HexGeometry, MovementPoints as Mp, PlayerId, PlotId};
use c6_rules::{CompiledRules, DistrictRole, Domain};
use c6_state::{Delta, GameState, RememberedPlot};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavView {
    #[default]
    Actual,
    /// Only discovered terrain, last seen infrastructure and currently visible units.
    Observed(PlayerId),
    /// Issue an order beyond the frontier. Undiscovered plots are assumed
    /// flat land or coast until a live step can validate them.
    Explore(PlayerId, Domain),
}

impl NavView {
    pub(super) fn observer(self) -> Option<PlayerId> {
        match self {
            Self::Actual => None,
            Self::Observed(p) | Self::Explore(p, _) => Some(p),
        }
    }
}

#[derive(Clone, Default, Debug)]
pub(crate) struct Navigation {
    view: Option<NavView>,
    actor: Option<PlayerId>,
    tiles: Vec<TileNav>,
    batch: Option<ObservedBatch>,
    sites: Vec<Site>,
    sources: Vec<PlotId>,
    occupants: Vec<Occupants>,
    land_zoc: BitSet,
    sea_zoc: BitSet,
    site_zoc: BitSet,
    // A religious source controls units of another faith even at peace.
    religious_zoc: Vec<(PlotId, PlotId, Option<c6_core::ReligionId>)>,
    land: Components,
    sea: Components,
    pending: Vec<PlotId>,
    friendly: BitMask64,
    war: BitMask64,
    open: BitMask64,
    portals: super::portal_area::Links,
    terrain_min: u32,
    max_span: u32,
    land_span: Vec<u32>,
}

/// All observed inputs used by minimum_entry and frontier seed occupancy.
/// This key also works on arbitrary snapshots without a terrain journal.
#[derive(Default)]
pub(super) struct ReverseInputs {
    actor: Option<PlayerId>,
    occupants: Vec<Occupants>,
    war: BitMask64,
    open: BitMask64,
}

impl ReverseInputs {
    pub fn sync(&mut self, nav: &mut Navigation) -> bool {
        // Each SpatialScratch owns exactly one observation batch and one
        // reverse search. Consume changes since the previous reverse search,
        // even across intervening batches that did not query a frontier.
        let changed = nav
            .batch
            .as_mut()
            .is_none_or(|b| std::mem::take(&mut b.terrain_changed));
        if !changed
            && self.actor == nav.actor
            && self.war == nav.war
            && self.open == nav.open
            && self.occupants == nav.occupants
        {
            return true;
        }
        self.actor = nav.actor;
        self.occupants.clone_from(&nav.occupants);
        self.war = nav.war;
        self.open = nav.open;
        false
    }
}

/// Recycled tactical queries can come from different games, observers, rules
/// or turns. Never use a turn number or player ID as a cache identity.
#[derive(Clone, Default, Debug)]
struct ObservedBatch {
    known: BitSet,
    tunnels: usize,
    terrain_changed: bool,
    // Exact projection inputs for plain remembered plots in arbitrary
    // snapshot batches. Simulator-backed queries use the journal instead.
    plain: Vec<u64>,
    visible: Vec<c6_core::UnitId>,
    cursor: Option<journal::Cursor>,
    live: BitSet,
    changes: Vec<PlotId>,
}

/// Zero labels identify exactly the impassable tiles. Validate those bits
/// against the new observer's terrain before reusing a previous flood fill.
#[derive(Clone, Debug, Default)]
struct Components {
    labels: Vec<u32>,
    shape: Option<(u16, u16, bool)>,
    valid: bool,
}

impl Components {
    fn invalidate(&mut self) {
        self.valid = false;
    }

    fn current(&self) -> &[u32] {
        if self.valid { &self.labels } else { &[] }
    }

    fn prepare(
        &mut self,
        geom: &HexGeometry,
        tiles: &[TileNav],
        stack: &mut Vec<PlotId>,
        pass: impl Fn(TileNav) -> bool,
    ) {
        let shape = (geom.width(), geom.height(), geom.wrap_x());
        self.valid = true;
        let labels = &mut self.labels;
        if self.shape == Some(shape)
            && labels.len() == tiles.len()
            && labels.iter().zip(tiles).all(|(&l, &t)| (l != 0) == pass(t))
        {
            return;
        }
        self.shape = Some(shape);
        labels.clear();
        labels.resize(tiles.len(), 0);
        for (i, &t) in tiles.iter().enumerate() {
            if labels[i] != 0 || !pass(t) {
                continue;
            }
            let label = i as u32 + 1;
            labels[i] = label;
            stack.push(PlotId::from_index(i));
            while let Some(p) = stack.pop() {
                for n in geom.neighbors_raw(p) {
                    if n.is_some() && labels[n.index()] == 0 && pass(tiles[n.index()]) {
                        labels[n.index()] = label;
                        stack.push(n);
                    }
                }
            }
        }
    }
}

impl Navigation {
    /// Compare only materialized layers. Invalidated layers are rebuilt
    /// before their next read and may still contain old storage.
    pub(crate) fn verify(&self, r: &CompiledRules, s: &GameState) -> Result<(), String> {
        let Some(view) = self.view else {
            return Ok(());
        };
        let Some(actor) = self
            .actor
            .or_else(|| s.players().iter().next().map(|(id, _)| id))
        else {
            return Ok(());
        };
        let mut fresh = Self::default();
        fresh
            .prepare(r, s, actor, view)
            .ok_or("missing navigation observer")?;
        if self.land.valid {
            fresh.label_land(s.board().geometry());
        }
        if self.sea.valid {
            fresh.label_sea(s.board().geometry());
        }
        if self.tiles != fresh.tiles
            || self.sites != fresh.sites
            || self.sources != fresh.sources
            || (self.actor.is_some()
                && (self.land.current() != fresh.land.current()
                    || self.land_span != fresh.land_span))
            || self.sea.current() != fresh.sea.current()
            || self.terrain_min != fresh.terrain_min
        {
            for i in 0..self.tiles.len() {
                if self.tiles[i] != fresh.tiles[i] || self.sites[i] != fresh.sites[i] {
                    return Err(format!(
                        "turn {} {view:?} #{i} {:?} {:?} vs {:?} {:?}",
                        s.turn(),
                        self.tiles[i],
                        self.sites[i],
                        fresh.tiles[i],
                        fresh.sites[i]
                    ));
                }
            }
            return Err(format!(
                "terrain or connected components drifted, minimum {} vs {}, sources match {}",
                self.terrain_min,
                fresh.terrain_min,
                self.sources == fresh.sources
            ));
        }
        if self.actor.is_some()
            && (self.occupants != fresh.occupants
                || self.land_zoc != fresh.land_zoc
                || self.sea_zoc != fresh.sea_zoc
                || self.site_zoc != fresh.site_zoc
                || self.religious_zoc != fresh.religious_zoc
                || self.portals.rows != fresh.portals.rows
                || self.open != fresh.open
                || self.friendly != fresh.friendly
                || self.war != fresh.war
                || self.max_span != fresh.max_span)
        {
            return Err("actor navigation indexes drifted".into());
        }
        Ok(())
    }

    pub(crate) fn invalidate(&mut self, d: &Delta) {
        if self.view.is_none() {
            return;
        }
        match *d {
            Delta::PlotChanged { .. }
            | Delta::DistrictChanged { .. }
            | Delta::CityOwnerChanged { .. }
            | Delta::CityFounded { .. }
            | Delta::CityRemoved { .. }
            | Delta::FullRebuild => self.view = None,
            Delta::FogUpdated { player } | Delta::PlayerChanged { player }
                if self.view.and_then(NavView::observer) == Some(player) =>
            {
                self.view = None
            }
            Delta::UnitChanged { .. }
            | Delta::UnitMoved { .. }
            | Delta::UnitRemoved { .. }
            | Delta::UnitSpawned { .. }
            | Delta::DiplomacyChanged { .. }
            | Delta::PlayerAdded { .. }
            | Delta::PlayerChanged { .. }
            | Delta::PlayerPoliciesChanged { .. }
            | Delta::PlayerResearchChanged { .. }
            | Delta::FogUpdated { .. }
            | Delta::AgeChanged { .. }
            | Delta::ReligionChanged { .. }
            | Delta::CityBuildingsChanged { .. } => self.actor = None,
            _ => {}
        }
    }
    /// The next observed query must reconcile its terrain before use.
    pub(super) fn clear_observations(&mut self) {
        self.view = None;
        self.actor = None;
        self.batch.get_or_insert_with(ObservedBatch::default);
    }

    /// Bounds use the observed cost floor and portal span only. Resolve
    /// borders for tunnels, but don't project an army just to rule out
    /// destinations too far away on an ordinary map.
    pub(super) fn prepare_bound(
        &mut self,
        r: &CompiledRules,
        s: &GameState,
        actor: PlayerId,
    ) -> Option<()> {
        self.prepare_memory(r, s, actor)?;
        if self.actor != Some(actor) {
            if self.batch.as_ref()?.tunnels != 0 {
                self.prepare(r, s, actor, NavView::Observed(actor))?;
            } else {
                self.max_span = 0;
            }
        }
        Some(())
    }

    pub(super) fn prepare(
        &mut self,
        r: &CompiledRules,
        s: &GameState,
        actor: PlayerId,
        view: NavView,
    ) -> Option<()> {
        let observer = match view {
            NavView::Actual => None,
            NavView::Observed(id) | NavView::Explore(id, _) => Some(s.players().get(id)?),
        };
        if self.view != Some(view) {
            self.prepare_tiles(r, s, view, observer, false)?;
            self.view = Some(view);
            self.actor = None;
        }
        if self.actor == Some(actor) {
            return Some(());
        }
        // Portal destinations depend on the observer and border access.
        if !self.portals.rows.is_empty() {
            self.land.invalidate();
            self.land_span.clear();
        }
        self.max_span = 0;
        self.actor = Some(actor);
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
            let known = view
                .observer()
                .is_none_or(|o| o == id || s.diplomacy().has_met(o, id));
            if !known || super::borders::can_enter(r, s, actor, Some(id)) {
                self.open.insert(id.index());
            }
        }
        let len = self.tiles.len();
        for z in [&mut self.land_zoc, &mut self.sea_zoc, &mut self.site_zoc] {
            if z.len() != len {
                *z = BitSet::new(len);
            } else {
                z.clear();
            }
        }
        self.religious_zoc.clear();
        self.occupants.clear();
        self.occupants.resize(len, Occupants::default());
        let g = s.board().geometry();
        // Detection depends on the observer, while hostility and stacking
        // depend on the moving player. Reuse detection across threat owners.
        let mut project = |u: &c6_state::Unit| {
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
                || !crate::visibility::foreign_visible_with_detection(r,u)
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
            for (dir, n) in g.neighbors_raw(u.plot).into_iter().enumerate() {
                if n.is_some()
                    && zoc::crosses(
                        self.tiles[i].city(),
                        self.tiles[n.index()].river((dir + 3) % 6),
                    )
                {
                    if religious {
                        self.religious_zoc.push((n, u.plot, u.religion));
                    } else {
                        z.insert(n.index());
                    }
                }
            }
        };
        if let Some(batch) = &self.batch {
            for &id in &batch.visible {
                if let Some(u) = s.units().get(id) {
                    project(u);
                }
            }
        } else {
            for (_, u) in s.units().iter() {
                if observer.is_none_or(|p| crate::visibility::sees_unit(r, s, p, u)) {
                    project(u);
                }
            }
        }
        // Barbarian exploration pays for the control exerted by a city
        // on explored ground even before the scout sees it. Japan settled
        // (51,9) on Online 57919. On 61287, approaching (52,8) consumed
        // the whole turn. This does not reveal the city or its occupants.
        if matches!(view, NavView::Explore(id, _) if id==actor)
            && let Some(p) = observer
            && p.kind == c6_state::PlayerKind::Barbarian
        {
            self.add_district_control(r, s, Some(&p.discovered));
        }
        let mut tunnels = false;
        for &p in &self.sources {
            let site = self.sites[p.index()];
            tunnels |= site.tunnel;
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
        if tunnels {
            self.land.invalidate();
            self.connect_tunnels(
                r,
                s,
                &observer.unwrap_or(s.players().get(actor)?).discovered,
                observer.map(|p| &p.visible),
            );
        } else {
            self.portals.rows.clear();
        }
        Some(())
    }

    // A preview uses cities on discovered ground. An issued barbarian
    // exploration order also pays for defenses built in fog. Standard 45,
    // 200853, spends the scout's turn at (31,18) beside a new encampment.
    pub(super) fn add_district_control(
        &mut self,
        r: &CompiledRules,
        s: &GameState,
        discovered: Option<&BitSet>,
    ) {
        for (_, district) in s.districts().iter() {
            if discovered.is_some_and(|seen| {
                r.district(district.kind).role != DistrictRole::Center
                    || !seen.contains(district.plot.index())
            }) {
                continue;
            }
            let site = Site::live(r, s, district.plot);
            if !site.defensible || !site.owner.is_some_and(|id| self.war.contains(id.index())) {
                continue;
            }
            for n in s.board().geometry().neighbors_raw(district.plot) {
                if n.is_some() && discovered.is_none_or(|seen| seen.contains(n.index())) {
                    self.land_zoc.insert(n.index());
                    self.sea_zoc.insert(n.index());
                    self.site_zoc.insert(n.index());
                }
            }
        }
    }

    fn connect_tunnels(
        &mut self,
        r: &CompiledRules,
        s: &GameState,
        discovered: &BitSet,
        visible: Option<&BitSet>,
    ) {
        use super::portal_area::Terrain as Part;
        self.max_span = self.portals.build(
            r,
            s.board(),
            self.sources
                .iter()
                .copied()
                .filter(|p| self.sites[p.index()].tunnel),
            visible,
            |p| {
                let tile = self.tiles[p.index()];
                if tile.water() || visible.is_some() && !discovered.contains(p.index()) {
                    Part::Other
                } else if tile.blocked() {
                    Part::Barrier {
                        mountain: tile.mountain(),
                        tunnel: self.sites[p.index()].tunnel,
                    }
                } else {
                    Part::Entrance
                }
            },
            |p| discovered.contains(p.index()),
        );
    }
    fn allowed(&self, p: PlotId) -> bool {
        self.allows_owner(self.sites[p.index()].owner)
    }
    pub(super) fn allows_owner(&self, owner: Option<PlayerId>) -> bool {
        owner.is_none_or(|id| self.open.contains(id.index()))
    }
    pub(super) fn embarked(&self, p: PlotId) -> bool {
        !self.tiles[p.index()].land()
    }
    // Reach and frontier queries never need a full-map flood fill.
    fn label_land(&mut self, g: &HexGeometry) {
        self.land
            .prepare(g, &self.tiles, &mut self.pending, TileNav::land);
        if self.max_span == 0 {
            return;
        }
        // Portal merges are actor-specific. Never reuse merged labels as
        // the ordinary terrain partition, even with identical passability.
        self.land.shape = None;
        // Weak connectivity is conservative for directed exits. A one-way
        // link may permit a search but must never reject a legal route.
        fn root(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                let p = parent[x as usize];
                parent[x as usize] = parent[p as usize];
                x = parent[x as usize];
            }
            x
        }
        let mut parent: Vec<u32> = (0..=self.tiles.len() as u32).collect();
        for (i, exits) in self.portals.rows.iter().enumerate() {
            if self.land.labels[i] == 0 {
                continue;
            }
            for p in exits {
                let a = root(&mut parent, self.land.labels[i]);
                let b = root(&mut parent, self.land.labels[p.index()]);
                parent[a.max(b) as usize] = a.min(b);
            }
        }
        for label in &mut self.land.labels {
            *label = root(&mut parent, *label);
        }
        self.land_span.resize(parent.len(), 0);
        for (i, exits) in self.portals.rows.iter().enumerate() {
            let span = &mut self.land_span[self.land.labels[i] as usize];
            for &p in exits {
                *span = (*span).max(g.distance(PlotId::from_index(i), p));
            }
        }
    }

    /// A portal can connect discounted route tiles. Its minimum cost
    /// per hex is bounded by the terrain floor divided by its span.
    pub(super) fn minimum(&self, profile: &UnitMoveProfile, start: PlotId) -> u32 {
        if self.max_span == 0 || profile.lead.domain != Domain::Land {
            return self.terrain_min;
        }
        let span = if profile.lead.can_embark
            || !self.land.valid
            || self.land.labels[start.index()] == 0
        {
            self.max_span
        } else {
            self.land_span[self.land.labels[start.index()] as usize]
        };
        if span == 0 {
            self.terrain_min
        } else {
            self.terrain_min / span
        }
    }
    fn label_sea(&mut self, g: &HexGeometry) {
        self.sea
            .prepare(g, &self.tiles, &mut self.pending, TileNav::sea);
    }
    /// Reuse labels prepared by an earlier route in this batch. Never
    /// spend a full flood fill just to narrow the frontier seeds.
    pub(super) fn labeled_components(&self, profile: &UnitMoveProfile) -> &[u32] {
        match profile.lead.domain {
            Domain::Land if !profile.lead.can_embark => self.land.current(),
            Domain::Sea => self.sea.current(),
            _ => &[],
        }
    }
    pub(super) fn connected(
        &mut self,
        g: &HexGeometry,
        profile: &UnitMoveProfile,
        from: PlotId,
        to: PlotId,
    ) -> bool {
        // Terrain components include city centers and ignore occupancy.
        // An isolated lake may connect to the sea only through a hostile
        // city. Check for a possible last edge before opening the search.
        // A stranded unit can leave an invalid origin, and a tunnel can
        // supply a non-neighbor predecessor. Friendly transit is legal.
        if !self.has_portals() || profile.lead.domain == Domain::Sea {
            if !self.passable(profile, to)
                || !g
                    .neighbors_raw(to)
                    .into_iter()
                    .any(|p| p == from || (p.is_some() && self.passable(profile, p)))
            {
                return false;
            }
        }
        self.connected_terrain(g, profile, from, to)
    }

    /// Component-only precheck when occupancy may change before arrival.
    pub(super) fn connected_terrain(
        &mut self,
        g: &HexGeometry,
        profile: &UnitMoveProfile,
        from: PlotId,
        to: PlotId,
    ) -> bool {
        let components = match profile.lead.domain {
            Domain::Air => return false,
            Domain::Sea => {
                if !self.sea.valid {
                    self.label_sea(g);
                }
                self.sea.current()
            }
            Domain::Land if profile.lead.can_embark => {
                return !self.tiles[to.index()].blocked();
            }
            Domain::Land => {
                if !self.land.valid {
                    self.label_land(g);
                }
                self.land.current()
            }
        };
        let start = components[from.index()];
        // A unit stranded by a pillaged canal may still leave that tile.
        start == 0 || start == components[to.index()]
    }
    pub(super) fn occupied(&self, mask: u8, p: PlotId) -> bool {
        self.occupants[p.index()].conflict(mask)
    }
    pub(super) fn conflict(&self, profile: &UnitMoveProfile, p: PlotId) -> bool {
        self.occupants[p.index()].conflict(profile.formations)
    }
    /// Observer-wide lower bound, even before a unit profile or component
    /// labels have been prepared. Include route discounts on long jumps.
    pub(super) fn minimum_per_hex(&self) -> u32 {
        if self.max_span == 0 {
            self.terrain_min
        } else {
            self.terrain_min / self.max_span
        }
    }

    /// Before switching threat owners a tunnel may have different access
    /// for each side. Only use a geometric cutoff in a portal-free view.
    pub(super) fn direct_minimum(&self, observer: PlayerId) -> Option<u32> {
        (self.view == Some(NavView::Observed(observer))
            && self.terrain_min > 0
            && self.sources.iter().all(|p| !self.sites[p.index()].tunnel))
        .then_some(self.terrain_min)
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

    pub(super) fn has_portals(&self) -> bool {
        self.max_span != 0
    }
    pub(super) fn portals(&self, p: PlotId) -> &[PlotId] {
        self.portals.exits(p)
    }
    #[inline]
    pub(super) fn tile(&self, p: PlotId) -> TileNav {
        self.tiles[p.index()]
    }

    #[inline]
    fn guarded(&self, i: usize) -> Option<bool> {
        self.sites[i].guarded(self.actor?, |id| self.war.contains(id.index()))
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
        let i = to.index();
        Edge {
            from,
            source_claimed: self.sites[origin.index()].owner.is_some(),
            to: destination,
            dir,
            closed: !self.allowed(to),
            owner: self.sites[i].owner,
            guarded: self.guarded(i),
            occupants: self.occupants[i],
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

    pub(super) fn owner(&self, p: PlotId) -> Option<PlayerId> {
        self.sites[p.index()].owner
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
        let hostile = |site: Site| site.owner.is_some_and(|id| self.war.contains(id.index()));
        let here = self.sites[to.index()];
        if self.site_zoc.contains(to.index())
            && (here.tile && hostile(here)
                || geom
                    .neighbors_raw(to)
                    .into_iter()
                    .filter(|p| p.is_some())
                    .any(|p| {
                        let site = self.sites[p.index()];
                        site.adjacent_damage && hostile(site)
                    }))
        {
            return false;
        }
        if self.guarded(goal.index()) == Some(true) {
            return true;
        }
        if !zoc::crosses(self.tile(goal).city(), self.tile(to).river(dir as usize)) {
            return false;
        }
        let sea = embarked
            || profile.lead.domain == Domain::Sea
            || profile.partners().any(|m| m.domain == Domain::Sea);
        let source = self.occupants[goal.index()];
        if profile.lead.stack & c6_rules::UnitDef::PRIMARY != 0 {
            if sea {
                source.sea_controller
            } else {
                source.land_controller
            }
        } else {
            !sea && profile.lead.stack == c6_rules::UnitDef::RELIGIOUS
                && self.religious_zoc.iter().any(|&(p, src, faith)| {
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
        let sea = embarked
            || profile.lead.domain == Domain::Sea
            || profile.partners().any(|m| m.domain == Domain::Sea);
        profile.zoc
            && if profile.lead.stack & c6_rules::UnitDef::PRIMARY == 0 {
                self.site_zoc.contains(i)
                    || (!sea
                        && profile.lead.stack == c6_rules::UnitDef::RELIGIOUS
                        && self
                            .religious_zoc
                            .iter()
                            .any(|&(p, _, faith)| p == to && faith != profile.lead.religion))
            } else if sea {
                self.sea_zoc.contains(i)
            } else {
                self.land_zoc.contains(i)
            }
    }
}

mod journal;
pub(crate) use journal::TerrainJournal;
mod projection;
pub(super) use projection::{attack_edge, observed_tile};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recycled_observations_match_rebuild_across_fog_changes_actors_and_rollbacks() {
        use crate::{MapProfile, MatchConfig, Simulator};
        use c6_core::RouteTier;
        use c6_rules::{Feature, Terrain, stock_rules};
        use c6_state::DeltaLog;

        let rules = stock_rules().0;
        let mut nav = Navigation::default();
        let a = PlayerId::new(0);
        let b = PlayerId::new(1);
        for (width, height, wrap_x) in [(24, 16, false), (16, 24, true), (24, 17, true)] {
            let sim = Simulator::new_stock(MatchConfig {
                profile: MapProfile::Custom {
                    width,
                    height,
                    wrap_x,
                },
                ..Default::default()
            });
            let mut state = sim.snapshot();
            let mut log = DeltaLog::new();
            // Reuse the same cell with a different cost, owner and sight state.
            let plot = PlotId::new(12);
            let mut m = crate::visibility::snapshot_plot_for_player(rules, &state, a, plot);
            m.terrain = Terrain::Grassland;
            m.improvement = c6_core::ImprovementKind::NONE;
            for step in 0..10 {
                if step == 9 {
                    state = sim.snapshot();
                }
                let mut w = state.world_mut(&mut log);
                match step {
                    2 => m.route = RouteTier::Railroad,
                    3 => {
                        m.owner_slot = b.raw() as u8;
                        m.navigation ^= 0x81;
                    }
                    4 => {
                        m.feature = Feature::Woods;
                        m.hills = true;
                    }
                    5 => m.terrain = Terrain::Ocean,
                    _ => {}
                }
                if step < 9 {
                    w.remember_plot(a, plot, m);
                    w.update_player_sight(a, |p, _, _| {
                        if step == 6 {
                            p.visible.insert(plot.index());
                        } else {
                            p.visible.remove(plot.index());
                        }
                        if step == 7 {
                            p.discovered.remove(plot.index());
                        }
                    });
                }
                nav.clear_observations();
                let observer = if step == 8 { b } else { a };
                for actor in [a, b, a] {
                    nav.prepare(rules, &state, actor, NavView::Observed(observer))
                        .unwrap();
                    nav.label_land(state.board().geometry());
                    nav.label_sea(state.board().geometry());
                    nav.verify(rules, &state).unwrap();
                }
            }
        }
    }

    #[test]
    fn frontier_invalidates_across_remembered_landmark_and_actor_changes() {
        use crate::{MatchConfig, Simulator};
        let rules = c6_rules::stock_rules().0;
        let mut state = Simulator::new_stock(MatchConfig::default()).snapshot();
        let a = PlayerId::new(0);
        let mut log = c6_state::DeltaLog::new();
        let mut nav = Navigation::default();
        let mut inputs = ReverseInputs::default();
        let plot = PlotId::new(12);
        let mut m = crate::visibility::snapshot_plot_for_player(rules, &state, a, plot);
        m.terrain = c6_rules::Terrain::Grassland;
        m.feature = c6_rules::Feature::None;
        m.district_kind = c6_core::DistrictKind::NONE;
        m.improvement = c6_core::ImprovementKind::NONE;
        m.wonder = c6_core::WonderKind::NONE;
        let index = c6_rules::natural::SITES
            .iter()
            .position(|(_, s)| s.impassable)
            .unwrap();
        let wonder = c6_core::NaturalWonderKind::new(index as u16);
        let none = c6_core::NaturalWonderKind::NONE;
        for (kind, unchanged) in [
            (none, false),
            (none, true),
            (wonder, false),
            (wonder, true),
            (none, false),
        ] {
            let mut w = state.world_mut(&mut log);
            w.set_natural_wonder(plot, kind);
            w.remember_plot(a, plot, m);
            w.update_player_sight(a, |p, _, _| {
                p.visible.remove(plot.index());
            });
            nav.clear_observations();
            nav.prepare(rules, &state, a, NavView::Observed(a)).unwrap();
            assert_eq!(nav.tile(plot).blocked(), kind == wonder);
            assert_eq!(inputs.sync(&mut nav), unchanged);
            nav.verify(rules, &state).unwrap();
        }
        nav.prepare(rules, &state, PlayerId::new(1), NavView::Observed(a))
            .unwrap();
        assert!(!inputs.sync(&mut nav));
    }

    #[test]
    fn reuse_requires_the_same_shape_wrapping_and_passable_tiles() {
        let mut c = Components::default();
        let floor = TileNav::unexplored(Domain::Land);
        let mut tiles = [TileNav::unknown(); 12];
        tiles[0] = floor;
        tiles[3] = floor;
        let mut pending = Vec::new();
        let mut connected = |width, height, wrap, tiles: &[TileNav]| {
            let g = HexGeometry::new(width, height, wrap);
            c.invalidate();
            assert!(c.current().is_empty());
            c.prepare(&g, tiles, &mut pending, TileNav::land);
            c.current()[0] == c.current()[3]
        };
        assert!(!connected(4, 3, false, &tiles));
        assert!(connected(4, 3, true, &tiles));
        assert!(connected(4, 3, true, &tiles));
        assert!(!connected(6, 2, true, &tiles));
        tiles[1] = floor;
        tiles[2] = floor;
        assert!(connected(6, 2, true, &tiles));
        tiles[1] = TileNav::unknown();
        assert!(!connected(6, 2, true, &tiles));
    }
}
