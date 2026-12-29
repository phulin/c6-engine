use super::*;

impl Navigation {
    pub(in crate::movement) fn hostile(&self, p: PlotId) -> bool {
        self.owner(p)
            .is_some_and(|id| self.war.contains(id.index()))
    }

    pub(in crate::movement) fn territory(&self, p: PlotId) -> usize {
        use crate::modifiers::MovementSite::*;
        let site = self.sites[p.index()];
        let row = match (site.owner, site.vegetation) {
            (None, false) => Neutral,
            (None, true) => NeutralVegetation,
            (Some(id), true) if Some(id) == self.actor => OwnedVegetation,
            (Some(id), true) if self.friendly.contains(id.index()) => FriendlyVegetation,
            (Some(id), false) if self.friendly.contains(id.index()) => Friendly,
            (Some(id), true) if self.war.contains(id.index()) => HostileVegetation,
            (Some(id), false) if self.war.contains(id.index()) => Hostile,
            (_, true) => ForeignVegetation,
            (_, false) => Foreign,
        };
        row as usize
    }

    /// A simulator observation has already reconciled terrain. Plain
    /// batches have no journal and rebuild from the supplied observer.
    pub(in crate::movement) fn prepare_memory(
        &mut self,
        r: &CompiledRules,
        s: &GameState,
        actor: PlayerId,
    ) -> Option<()> {
        let view = NavView::Observed(actor);
        if self.view != Some(view) {
            let player = s.players().get(actor)?;
            self.prepare_tiles(r, s, view, Some(player), false)?;
            self.view = Some(view);
            self.actor = None;
        }
        Some(())
    }

    /// Only simulator-backed batches can follow the journal. Arbitrary state,
    /// rules and runtime triples always reconcile their entire observed map.
    pub(in crate::movement) fn observe(
        &mut self,
        r: &CompiledRules,
        s: &GameState,
        rt: &crate::SimRuntime,
        actor: PlayerId,
    ) {
        let view = NavView::Observed(actor);
        if self.view == Some(view) {
            return;
        }
        let Some(player) = s.players().get(actor) else {
            return;
        };
        let batch = self.batch.as_mut().expect("tactical observation batch");
        batch.visible.clear();
        batch
            .visible
            .extend(rt.visible_units(&player.visible).filter(|&id| {
                s.units()
                    .get(id)
                    .is_some_and(|u| crate::visibility::sees_unit(r, s, player, u))
            }));
        if rt
            .terrain
            .since(&mut batch.cursor, actor, &mut batch.changes)
        {
            // A tile can change between live and remembered representations
            // without its terrain changing. Include both edges of visibility.
            batch.live.replace_diff(&player.visible, |i| {
                batch.changes.push(PlotId::from_index(i))
            });
            batch.known.replace_diff(&player.discovered, |i| {
                batch.changes.push(PlotId::from_index(i))
            });
            let mut raised = false;
            for j in 0..batch.changes.len() {
                let p = batch.changes[j];
                let i = p.index();
                let (tile, site) = project(r, s, view, Some(player), p);
                if site.tunnel != self.sites[i].tunnel {
                    if site.tunnel {
                        batch.tunnels += 1;
                    } else {
                        batch.tunnels -= 1;
                    }
                }
                let old = self.tiles[i];
                batch.terrain_changed |= old != tile || site != self.sites[i];
                if old.land() != tile.land() {
                    self.land.invalidate();
                    self.land_span.clear();
                }
                if old.sea() != tile.sea() {
                    self.sea.invalidate();
                }
                let source = |s: Site| s.tile || s.adjacent || s.tunnel;
                if source(site) != source(self.sites[i]) {
                    match self.sources.binary_search(&p) {
                        Ok(j) => {
                            self.sources.remove(j);
                        }
                        Err(j) => self.sources.insert(j, p),
                    }
                }
                if old != tile {
                    raised |=
                        old.minimum().q8() == self.terrain_min && tile.minimum() > old.minimum();
                    self.terrain_min = self.terrain_min.min(tile.minimum().q8());
                }
                self.tiles[i] = tile;
                self.sites[i] = site;
            }
            if raised {
                self.terrain_min = self
                    .tiles
                    .iter()
                    .map(|t| t.minimum().q8())
                    .min()
                    .unwrap_or(Mp::ONE.q8());
            }
        } else {
            batch.live.clone_from(&player.visible);
            self.prepare_tiles(r, s, view, Some(player), true)
                .expect("observed player");
        }
        self.view = Some(view);
    }

    pub(super) fn prepare_tiles(
        &mut self,
        r: &CompiledRules,
        s: &GameState,
        view: NavView,
        observer: Option<&c6_state::Player>,
        published: bool,
    ) -> Option<()> {
        let len = s.board().plot_count();
        self.sources.clear();
        let mut topology = self.tiles.len() != len;
        let mut changed = topology;
        let sparse = observer.filter(|_| {
            matches!(view, NavView::Observed(_)) && (self.tiles.is_empty() || self.batch.is_some())
        });
        self.tiles.resize(len, TileNav::unknown());
        self.sites.resize(len, Site::default());
        if let Some(batch) = &mut self.batch {
            let player = sparse?;
            if published {
                batch.plain.clear();
            } else {
                if batch.known.len() != len {
                    batch.plain.clear();
                }
                batch.plain.resize(len, 0);
            }
            if batch.known.len() != len {
                changed = true;
                self.tiles.fill(TileNav::unknown());
                self.sites.fill(Site::default());
                batch.known = player.discovered.clone();
            } else {
                batch.known.replace_diff(&player.discovered, |i| {
                    if !player.discovered.contains(i) {
                        if !published {
                            batch.plain[i] = 0;
                        }
                        changed = true;
                        self.tiles[i] = TileNav::unknown();
                        self.sites[i] = Site::default();
                    }
                });
            }
            self.land.invalidate();
            self.sea.invalidate();
            self.land_span.clear();
            if !published {
                batch.cursor = None;
                batch.visible.clear();
                batch.visible.extend(s.units().iter().filter_map(|(id, u)| {
                    crate::visibility::sees_unit(r, s, player, u).then_some(id)
                }));
            }
        }
        self.terrain_min = Mp::ONE.q8();
        let all = 0..if sparse.is_some() { 0 } else { len };
        for i in all.chain(sparse.into_iter().flat_map(|p| p.discovered.iter_ones())) {
            if !published && let (Some(batch), Some(player)) = (&mut self.batch, sparse) {
                let keys = &mut batch.plain;
                let m = player.remembered[i];
                if m.district_kind.is_none()
                    && m.improvement.is_none()
                    && m.wonder.is_none()
                    && !player.visible.contains(i)
                    && s.board().natural_wonder(PlotId::from_index(i)).is_none()
                {
                    // No rule definitions or sight sources contribute here.
                    let key = u64::from_le_bytes([
                        m.navigation as u8,
                        (m.navigation >> 8) as u8,
                        m.terrain as u8,
                        m.feature as u8,
                        m.hills as u8,
                        m.route as u8,
                        m.owner_slot,
                        1,
                    ]);
                    if keys[i] == key {
                        self.terrain_min = self.terrain_min.min(self.tiles[i].minimum().q8());
                        continue;
                    }
                    keys[i] = key;
                } else {
                    keys[i] = 0;
                }
            }
            let p = PlotId::from_index(i);
            let (tile, site) = project(r, s, view, observer, p);
            let old = self.tiles[i];
            changed |= old != tile || site != self.sites[i];
            topology |= tile.land() != old.land() || tile.sea() != old.sea();
            self.terrain_min = self.terrain_min.min(tile.minimum().q8());
            self.tiles[i] = tile;
            self.sites[i] = site;
            if site.tile || site.adjacent || site.tunnel {
                self.sources.push(p);
            }
        }
        if let Some(batch) = &mut self.batch {
            batch.tunnels = self
                .sources
                .iter()
                .filter(|p| self.sites[p.index()].tunnel)
                .count();
            batch.terrain_changed |= changed;
        }
        if topology {
            self.land.invalidate();
            self.land_span.clear();
            self.sea.invalidate();
        }
        Some(())
    }
}

fn project(
    r: &CompiledRules,
    s: &GameState,
    view: NavView,
    observer: Option<&c6_state::Player>,
    p: PlotId,
) -> (TileNav, Site) {
    let i = p.index();
    if let Some(player) = observer
        && !player.visible.contains(i)
    {
        if !player.discovered.contains(i) {
            (
                match view {
                    NavView::Explore(_, domain) => TileNav::unexplored(domain),
                    _ => TileNav::unknown(),
                },
                Site::default(),
            )
        } else {
            let m = player.remembered[i];
            let (tile, active) = remembered(r, &m);
            let tile = tile.with_landmark(s.board().landmark(p));
            let imp = m
                .improvement
                .is_some()
                .then_some(m.improvement)
                .filter(|_| !m.improvement_pillaged)
                .map(|k| r.improvement(k));
            (
                tile,
                Site::new(
                    m.owner(),
                    m.feature,
                    imp,
                    m.district_kind
                        .is_some()
                        .then(|| r.district(m.district_kind)),
                    active.is_some(),
                    m.navigation & RememberedPlot::NO_GARRISON == 0,
                ),
            )
        }
    } else {
        (TileNav::live(r, s, p), Site::live(r, s, p))
    }
}

fn remembered<'a>(
    r: &'a CompiledRules,
    m: &RememberedPlot,
) -> (TileNav, Option<&'a c6_rules::DistrictDef>) {
    let district = m
        .district_kind
        .is_some()
        .then_some(m.district_kind)
        .map(|k| r.district(k));
    let city = district.is_some_and(|d| d.role == DistrictRole::Center);
    let active = district.filter(|_| m.navigation & RememberedPlot::DISTRICT_ACTIVE != 0);
    let wonder = m.wonder.is_some().then_some(m.wonder).map(|k| r.wonder(k));
    let canal = m.navigation & RememberedPlot::NAVIGABLE_CENTER != 0
        || active.is_some_and(|d| d.role == DistrictRole::Canal)
        || wonder.is_some_and(|w| w.canal);
    let tile = TileNav::new(
        m.terrain,
        m.feature,
        m.hills,
        city,
        m.route,
        m.edge_masks(),
        wonder.is_some_and(|w| w.bridge && !m.wonder_pillaged),
        canal,
        district
            .filter(|_| m.district_complete)
            .map(|d| d.free_embark),
    );
    (tile, active)
}

/// An attack ignores movement blockers on the destination. Keep the
/// territory and district tests for each member of the attacking group.
pub(in crate::movement) fn attack_edge(
    r: &CompiledRules,
    s: &GameState,
    viewer: &c6_state::Player,
    owner: PlayerId,
    from: TileNav,
    target: PlotId,
    dir: usize,
) -> Edge {
    let (to, site) = project(r, s, NavView::Observed(viewer.id), Some(viewer), target);
    Edge {
        from,
        // Attack legality calls entry only, without charging movement.
        source_claimed: false,
        to,
        dir,
        owner: site.owner,
        closed: site.owner.is_some_and(|host| {
            (owner == viewer.id || host == viewer.id || s.diplomacy().has_met(viewer.id, host))
                && !super::super::borders::can_enter(r, s, owner, Some(host))
        }),
        guarded: site.guarded(owner, |host| s.is_at_war(owner, host)),
        occupants: Default::default(),
    }
}

pub(in crate::movement) fn observed_tile(
    r: &CompiledRules,
    s: &GameState,
    viewer: &c6_state::Player,
    p: PlotId,
) -> TileNav {
    if viewer.visible.contains(p.index()) {
        TileNav::live(r, s, p)
    } else if viewer.discovered.contains(p.index()) {
        remembered(r, &viewer.remembered[p.index()])
            .0
            .with_landmark(s.board().landmark(p))
    } else {
        TileNav::unknown()
    }
}
