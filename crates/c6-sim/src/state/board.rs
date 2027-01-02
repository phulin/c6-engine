//! Structure-of-Arrays (SoA) hex board for L1/L2 cache locality and O(1) lookups.

use c6_core::{
    BitSet, CityId, Direction, DistrictId, DistrictKind, EntityId, HexGeometry, ImprovementKind,
    NaturalWonderKind, PlayerId, PlotId, ResourceKind, RouteTier, WonderKind,
};
use c6_rules::{Feature, Terrain};
use serde::{Deserialize, Serialize};

/// Only active or suspended wonders reserve land. Panama can also reserve
/// real canal districts in neighboring cities until the wonder race ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WonderSite {
    pub kind: WonderKind,
    pub city: CityId,
    pub plot: PlotId,
    pub connections: [Option<DistrictId>; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) struct WonderDamage {
    pub kind: WonderKind,
    pub credited: bool,
    pub construction_plot: Option<PlotId>,
}

/// Compact remembered plot snapshot per player (flat array indexed by `PlotId`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RememberedPlot {
    /// Last seen river and cliff masks (six bits each), then district and camp status.
    #[serde(default)]
    pub navigation: u16,
    pub terrain: Terrain,
    pub feature: Feature,
    pub hills: bool,
    pub improvement_pillaged: bool,
    /// Currently usable tier. A pillaged road contributes no movement discount.
    pub route: RouteTier,
    /// Last seen disabled tier, used only by trade path cost.
    pub pillaged_route: RouteTier,
    pub owner_slot: u8, // u8::MAX == NONE
    pub resource: ResourceKind,
    pub improvement: ImprovementKind,
    pub district_kind: DistrictKind,
    pub district_complete: bool,
    /// Last surveyed district affiliation. A Harbor refuels routes for its
    /// city even if neither the Harbor nor the center is currently visible.
    pub district_city: Option<CityId>,
    pub wonder: WonderKind,
    pub wonder_pillaged: bool,
}

// Also the implicit value for omitted entries in sparse player snapshots.
// Slot and kind zero refer to real players and definitions.
impl Default for RememberedPlot {
    fn default() -> Self {
        Self {
            navigation: 0,
            terrain: Terrain::default(),
            feature: Feature::None,
            hills: false,
            improvement_pillaged: false,
            route: RouteTier::None,
            pillaged_route: RouteTier::None,
            owner_slot: Self::NONE_OWNER,
            resource: ResourceKind::NONE,
            improvement: ImprovementKind::NONE,
            district_kind: DistrictKind::NONE,
            district_complete: false,
            district_city: None,
            wonder: WonderKind::NONE,
            wonder_pillaged: false,
        }
    }
}

impl RememberedPlot {
    pub fn route_tier(self) -> RouteTier {
        if self.route == RouteTier::None {
            self.pillaged_route
        } else {
            self.route
        }
    }

    pub const DISTRICT_ACTIVE: u16 = 1 << 12;
    pub const NO_GARRISON: u16 = 1 << 13;

    pub const BARBARIAN_CAMP: u16 = 1 << 14;

    pub fn has_camp(self) -> bool {
        self.navigation & Self::BARBARIAN_CAMP != 0
    }

    pub fn edge_masks(self) -> (u8, u8) {
        (
            (self.navigation & 63) as u8,
            ((self.navigation >> 6) & 63) as u8,
        )
    }

    pub const NONE_OWNER: u8 = u8::MAX;

    #[inline]
    pub fn owner(&self) -> Option<PlayerId> {
        if self.owner_slot == Self::NONE_OWNER {
            None
        } else {
            Some(PlayerId::new(self.owner_slot as u32))
        }
    }
}

/// The named river assigned to a floodplain, and only its own bordering edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Floodplain {
    pub plot: PlotId,
    pub river: u32,
    pub edges: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Territory {
    pub class: c6_rules::TerritoryClass,
    pub nameable: bool,
    pub plots: u32,
    pub coastal: u32,
    pub coastal_hills: u32,
    pub rivers: u32,
    pub wonders: u32,
    pub features: Vec<(Feature, u32)>,
    pub coordinate_sum: [u32; 2],
    /// West, east, south, north in offset coordinates.
    pub bounds: [u16; 4],
    /// Index in the corresponding named collection and first discoverer.
    pub name: Option<(u16, PlayerId)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Board {
    pub(in crate::state) territories: Vec<Territory>,
    pub(in crate::state) territory_ids: Vec<u16>,
    pub(in crate::state) geometry: HexGeometry,
    #[serde(with = "crate::state::sparse::terrain")]
    pub(in crate::state) terrain: Vec<Terrain>,
    pub(in crate::state) hills: BitSet,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) feature: Vec<Feature>,
    /// XP2 keeps the planting bit even after the forest is cleared.
    pub(in crate::state) feature_added: BitSet,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) resource: Vec<ResourceKind>,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) natural_wonder: Vec<NaturalWonderKind>,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) owner: Vec<PlayerId>,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) city_owner: Vec<CityId>,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) district: Vec<DistrictId>,
    pub(crate) retained_adjacency: Vec<(PlotId, DistrictKind, bool)>,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) improvement: Vec<ImprovementKind>,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) improvement_owner: Vec<PlayerId>,
    /// Each player's acquisition order includes intervening sites within
    /// city borders. Removing one shifts that player's remaining sites.
    improvement_order: Vec<Vec<PlotId>>,
    // Order of mountain improvement activation/removal is significant for
    // equal-cost paths. Rules determine which kinds supply portal links.
    mountain_changes: Vec<(PlotId, ImprovementKind, bool)>,
    /// Independent sight sources beyond the builder's borders.
    outside_improvements: Vec<PlotId>,
    pub(in crate::state) improvement_pillaged: BitSet,
    /// Extra free-power attachment from annexing a damaged improvement.
    /// A repair adds the ordinary attachment without retracting this one.
    pub(in crate::state) annexed_power: Vec<PlotId>,
    pub(crate) retained_artemis: Vec<PlotId>,
    /// CityPlots sets the center's domains when it acquires the plot.
    /// A canal can grant sea access later. Flooding a neighbor cannot.
    pub(in crate::state) sea_centers: BitSet,
    /// Owned plots read the native appeal field, initially zero even on
    /// mountains. Annexation alone does not evaluate a distant plot.
    pub(crate) appeal_initialized: BitSet,
    /// Plot appeal held until a tile update or citizen reassignment.
    pub(in crate::state) recorded_appeal: Vec<(PlotId, i32)>,
    pub(in crate::state) wonder_sites: Vec<WonderSite>,
    /// Blasts erase the initial repair credit. A transfer restores it.
    pub(in crate::state) damaged_wonders: Vec<WonderDamage>,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) wonder: Vec<WonderKind>,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) route: Vec<RouteTier>,
    pub(in crate::state) route_pillaged: BitSet,
    #[serde(with = "crate::state::sparse")]
    pub(in crate::state) lowlands: Vec<Option<crate::state::climate::Lowland>>,
    /// Designation order determines the sequence of evacuations on a rising coast.
    pub(in crate::state) lowland_order: Vec<PlotId>,
    pub(in crate::state) flooded: BitSet,
    pub(in crate::state) submerged: BitSet,
    /// CoastalLowlandDataHandler sets the city plot's valid domain before
    /// converting land to coast. Annexation recomputes it on the new terrain.
    pub(crate) submerged_land_domain: BitSet,
    /// Districts that were inland when Nan Madol attached, now next to a sunken tile.
    pub(crate) inland_districts: Vec<(PlayerId, PlotId)>,
    pub(crate) retained_tundra: Vec<PlotId>,
    /// Land when Auckland attached, now submerged.
    pub(crate) inland_auckland: Vec<(PlayerId, PlotId)>,
    /// PlotTerrainTypeMatches returns NeverMet on land. Existing coast
    /// bonuses stay ineligible until the source or plot is reattached.
    pub(crate) excluded_coast_bonuses: Vec<(PlotId, c6_rules::ModifierSource)>,
    /// 6-bit edge mask: bit `dir as u8` is 1 iff a river lies along that hex edge.
    pub(in crate::state) river_mask: Vec<u8>,
    #[serde(default)]
    pub(in crate::state) floodplains: Vec<Floodplain>,
    /// 6-bit edge mask: bit `dir as u8` is 1 iff a cliff lies along that hex edge.
    pub(in crate::state) cliff_mask: Vec<u8>,
    /// Regions in map scan order. Zero denotes an unassigned plot.
    /// A small island still has regions, but cannot host a camp evaluator.
    #[serde(default)]
    pub(in crate::state) camp_regions: Vec<u16>,
    pub(in crate::state) choke_links: Vec<[u16; 2]>,
    pub(in crate::state) camp_eligible: Vec<bool>,
    pub(in crate::state) continent: Vec<u8>,
    pub(in crate::state) fresh_water: BitSet,
    pub(in crate::state) camps: BitSet,
    pub(in crate::state) villages: BitSet,
    pub(in crate::state) meteor_sites: Vec<PlotId>,
}

impl Board {
    pub(in crate::state) fn initialize_appeal(&mut self, center: PlotId, radius: u16) {
        for plot in self.geometry.neighborhood(center, radius) {
            self.appeal_initialized.insert(plot.index());
        }
    }

    pub fn new(width: u16, height: u16, wrap_x: bool, default_terrain: Terrain) -> Self {
        let geometry = HexGeometry::new(width, height, wrap_x);
        let n = geometry.plot_count();
        Self {
            geometry,
            territories: Vec::new(),
            territory_ids: Vec::new(),
            camp_regions: Vec::new(),
            choke_links: Vec::new(),
            camp_eligible: Vec::new(),
            terrain: vec![default_terrain; n],
            hills: BitSet::new(n),
            feature: vec![Feature::None; n],
            feature_added: BitSet::new(n),
            resource: vec![ResourceKind::NONE; n],
            natural_wonder: vec![NaturalWonderKind::NONE; n],
            owner: vec![PlayerId::NONE; n],
            city_owner: vec![CityId::NONE; n],
            district: vec![DistrictId::NONE; n],
            retained_adjacency: Vec::new(),
            improvement: vec![ImprovementKind::NONE; n],
            improvement_owner: vec![PlayerId::NONE; n],
            mountain_changes: Vec::new(),
            improvement_order: Vec::new(),
            outside_improvements: Vec::new(),
            improvement_pillaged: BitSet::new(n),
            annexed_power: Vec::new(),
            retained_artemis: Vec::new(),
            sea_centers: BitSet::new(n),
            appeal_initialized: BitSet::new(n),
            recorded_appeal: Vec::new(),
            wonder_sites: Vec::new(),
            damaged_wonders: Vec::new(),
            wonder: vec![WonderKind::NONE; n],
            route: vec![RouteTier::None; n],
            route_pillaged: BitSet::new(n),
            lowlands: vec![None; n],
            lowland_order: Vec::new(),
            flooded: BitSet::new(n),
            submerged: BitSet::new(n),
            submerged_land_domain: BitSet::new(n),
            inland_districts: Vec::new(),
            retained_tundra: Vec::new(),
            inland_auckland: Vec::new(),
            excluded_coast_bonuses: Vec::new(),
            river_mask: vec![0u8; n],
            floodplains: Vec::new(),
            cliff_mask: vec![0u8; n],
            continent: vec![0u8; n],
            fresh_water: BitSet::new(n),
            camps: BitSet::new(n),
            villages: BitSet::new(n),
            meteor_sites: Vec::new(),
        }
    }

    #[inline]
    pub fn geometry(&self) -> &HexGeometry {
        &self.geometry
    }

    #[inline]
    pub fn plot_count(&self) -> usize {
        self.terrain.len()
    }

    #[inline]
    pub fn terrain(&self, plot: PlotId) -> Terrain {
        self.terrain[plot.index()]
    }

    #[inline]
    pub fn is_hills(&self, plot: PlotId) -> bool {
        self.hills.contains(plot.index())
    }

    #[inline]
    pub fn has_feature_been_added(&self, plot: PlotId) -> bool {
        self.feature_added.contains(plot.index())
    }

    #[inline]
    pub fn feature(&self, plot: PlotId) -> Feature {
        self.feature[plot.index()]
    }

    #[inline]
    pub fn resource(&self, plot: PlotId) -> Option<ResourceKind> {
        let k = self.resource[plot.index()];
        k.is_some().then_some(k)
    }

    #[inline]
    pub fn natural_wonder(&self, plot: PlotId) -> Option<NaturalWonderKind> {
        let k = self.natural_wonder[plot.index()];
        k.is_some().then_some(k)
    }

    #[inline]
    pub fn owner(&self, plot: PlotId) -> Option<PlayerId> {
        self.owner[plot.index()].into_option()
    }

    #[inline]
    pub fn city_owner(&self, plot: PlotId) -> Option<CityId> {
        self.city_owner[plot.index()].into_option()
    }

    #[inline]
    pub fn district(&self, plot: PlotId) -> Option<DistrictId> {
        self.district[plot.index()].into_option()
    }

    #[inline]
    pub fn improvement(&self, plot: PlotId) -> Option<ImprovementKind> {
        let k = self.improvement[plot.index()];
        k.is_some().then_some(k)
    }

    #[inline]
    pub fn improvement_owner(&self, plot: PlotId) -> Option<PlayerId> {
        self.improvement_owner[plot.index()].into_option()
    }

    /// SetOwner and SetImprovementOwner each supply a ring, even for the same player.
    pub(in crate::state) fn sight_owners(&self, p: PlotId) -> [PlayerId; 2] {
        [self.owner[p.index()], self.improvement_owner[p.index()]]
    }

    pub fn improvement_order(&self, owner: PlayerId) -> &[PlotId] {
        self.improvement_order
            .get(owner.index())
            .map_or(&[], Vec::as_slice)
    }

    /// Called for a new or reconstructed site, including restoration
    /// after a city transfer. Repair alone preserves its position.
    pub(in crate::state) fn assign_improvement(&mut self, p: PlotId, owner: PlayerId) {
        if let Some(previous) = self.improvement_owner(p) {
            self.improvement_order[previous.index()].retain(|&id| id != p);
            self.outside_improvements.retain(|&id| id != p);
        }
        self.improvement_owner[p.index()] = owner;
        if owner.is_some() {
            if owner.index() >= self.improvement_order.len() {
                self.improvement_order
                    .resize_with(owner.index() + 1, Vec::new);
            }
            self.improvement_order[owner.index()].push(p);
            if self.owner(p) != Some(owner) {
                self.outside_improvements.push(p);
            }
        }
    }

    pub fn outside_improvements(&self) -> &[PlotId] {
        &self.outside_improvements
    }

    /// Chronology for rebuilding portal links. Never part of an observer's view.
    pub fn mountain_changes(&self) -> impl Iterator<Item = (PlotId, ImprovementKind, bool)> + '_ {
        self.mountain_changes.iter().copied()
    }

    pub(in crate::state) fn record_mountain_transition(
        &mut self,
        p: PlotId,
        active: Option<ImprovementKind>,
    ) {
        if self.terrain(p) != Terrain::Mountain {
            return;
        }
        let previous = self
            .improvement(p)
            .filter(|_| !self.is_improvement_pillaged(p));
        if previous != active {
            if let Some(kind) = previous {
                self.mountain_changes.push((p, kind, false));
            }
            if let Some(kind) = active {
                self.mountain_changes.push((p, kind, true));
            }
        }
    }

    /// Annexation rebuilds capturable improvements for the new owner,
    /// clearing pillage only when the builder changes.
    pub(in crate::state) fn annex(&mut self, p: PlotId, owner: PlayerId) {
        let i = p.index();
        self.submerged_land_domain.remove(i);
        self.excluded_coast_bonuses.retain(|&(plot, _)| plot != p);
        self.outside_improvements.retain(|&id| id != p);
        if self.owner[i] != owner {
            self.retained_tundra.retain(|&plot| plot != p);
            self.inland_auckland.retain(|&(_, plot)| plot != p);
            self.inland_districts.retain(|&(_, plot)| plot != p);
            self.retained_adjacency.retain(|&(plot, _, _)| plot != p);
        }
        self.owner[i] = owner;
        if self.improvement_owner[i] != owner
            && (self.improvement[i].is_some() || self.has_camp(p) || self.has_goody(p))
        {
            // AnnexPlot removes and reconstructs a foreign improvement.
            // Even an intact tunnel loses and regains its portal links.

            let kind = self.improvement(p);
            self.clear_improvement(p);
            self.record_mountain_transition(p, kind);
            self.improvement[i] = kind.unwrap_or(ImprovementKind::NONE);
            self.assign_improvement(p, owner);
        }
    }

    pub(in crate::state) fn clear_improvement(&mut self, p: PlotId) {
        self.assign_improvement(p, PlayerId::NONE);
        self.record_mountain_transition(p, None);
        self.improvement[p.index()] = ImprovementKind::NONE;
        self.improvement_pillaged.remove(p.index());
        self.annexed_power.retain(|&q| q != p);
        self.retained_artemis.retain(|&q| q != p);
    }

    pub fn improvement_power_sources(&self, p: PlotId) -> i32 {
        i32::from(!self.is_improvement_pillaged(p)) + i32::from(self.annexed_power.contains(&p))
    }

    #[inline]
    pub fn is_improvement_pillaged(&self, plot: PlotId) -> bool {
        self.improvement_pillaged.contains(plot.index())
    }

    #[inline]
    pub fn wonder_sites(&self) -> &[WonderSite] {
        &self.wonder_sites
    }

    pub fn wonder_site(&self, plot: PlotId) -> Option<&WonderSite> {
        self.wonder_sites.iter().find(|s| s.plot == plot)
    }

    pub fn has_structure(&self, plot: PlotId) -> bool {
        self.district(plot).is_some()
            || self.wonder(plot).is_some()
            || self.wonder_site(plot).is_some()
    }

    pub fn wonder_pillaged(&self, kind: WonderKind) -> bool {
        self.damaged_wonders.iter().any(|d| d.kind == kind)
    }

    pub fn wonder_repair_plot(&self, kind: WonderKind) -> Option<PlotId> {
        self.damaged_wonders
            .iter()
            .find(|d| d.kind == kind)?
            .construction_plot
    }

    pub fn wonder_repair_credit(&self, kind: WonderKind) -> bool {
        self.damaged_wonders
            .iter()
            .any(|d| d.kind == kind && d.credited)
    }

    pub fn operating_wonder(&self, plot: PlotId) -> Option<WonderKind> {
        self.wonder(plot).filter(|&k| !self.wonder_pillaged(k))
    }

    pub(in crate::state) fn clear_wonder_damage(&mut self, kind: WonderKind) {
        self.damaged_wonders.retain(|d| d.kind != kind);
    }

    pub fn wonder(&self, plot: PlotId) -> Option<WonderKind> {
        let k = self.wonder[plot.index()];
        k.is_some().then_some(k)
    }

    #[inline]
    pub fn route(&self, plot: PlotId) -> RouteTier {
        if self.is_route_pillaged(plot) {
            RouteTier::None
        } else {
            self.route_tier(plot)
        }
    }

    /// Installed tier, including a pillaged route awaiting repair.
    pub fn route_tier(&self, plot: PlotId) -> RouteTier {
        self.route[plot.index()]
    }
    pub fn is_route_pillaged(&self, plot: PlotId) -> bool {
        self.route_pillaged.contains(plot.index())
    }
    pub fn lowland(&self, plot: PlotId) -> Option<crate::state::climate::Lowland> {
        self.lowlands[plot.index()]
    }
    pub fn lowland_order(&self) -> &[PlotId] {
        &self.lowland_order
    }
    pub fn is_flooded(&self, plot: PlotId) -> bool {
        self.flooded.contains(plot.index())
    }
    pub fn is_submerged(&self, plot: PlotId) -> bool {
        self.submerged.contains(plot.index())
    }
    pub fn flooded_count(&self) -> usize {
        self.flooded.iter_ones().count()
    }
    pub fn submerged_count(&self) -> usize {
        self.submerged.iter_ones().count()
    }

    #[inline]
    pub fn edge_masks(&self, plot: PlotId) -> (u8, u8) {
        (self.river_mask[plot.index()], self.cliff_mask[plot.index()])
    }

    #[inline]
    pub fn floodplain(&self, plot: PlotId) -> Option<Floodplain> {
        self.floodplain_rivers(plot).first().copied()
    }

    /// First record is the river assigned for Dam placement and flooding.
    /// Remaining records are other rivers bordering the same floodplain.
    pub fn floodplain_rivers(&self, plot: PlotId) -> &[Floodplain] {
        let i = self
            .floodplains
            .partition_point(|f| f.plot.index() < plot.index());
        let rest = &self.floodplains[i..];
        &rest[..rest.partition_point(|f| f.plot == plot)]
    }

    pub fn floodplains(&self) -> impl Iterator<Item = Floodplain> + '_ {
        self.floodplains
            .chunk_by(|a, b| a.plot == b.plot)
            .map(|group| group[0])
    }

    #[inline]
    pub fn has_river_edge(&self, plot: PlotId, dir: Direction) -> bool {
        (self.river_mask[plot.index()] & dir.bit()) != 0
    }

    #[inline]
    pub fn has_any_river(&self, plot: PlotId) -> bool {
        self.river_mask[plot.index()] != 0
    }

    #[inline]
    pub fn crosses_river(&self, from: PlotId, to: PlotId) -> bool {
        self.geometry
            .direction_between(from, to)
            .is_some_and(|dir| self.has_river_edge(from, dir))
    }

    #[inline]
    pub fn has_cliff_edge(&self, plot: PlotId, dir: Direction) -> bool {
        (self.cliff_mask[plot.index()] & dir.bit()) != 0
    }

    #[inline]
    pub fn crosses_cliff(&self, from: PlotId, to: PlotId) -> bool {
        self.geometry
            .direction_between(from, to)
            .is_some_and(|dir| self.has_cliff_edge(from, dir))
    }

    #[inline]
    pub fn camp_region_eligible(&self, region: u16) -> bool {
        region != 0
            && self
                .camp_eligible
                .get(usize::from(region) - 1)
                .copied()
                .unwrap_or(false)
    }

    pub fn territories(&self) -> &[Territory] {
        &self.territories
    }

    pub fn territory(&self, plot: PlotId) -> Option<&Territory> {
        let id = *self.territory_ids.get(plot.index())?;
        self.territories.get(usize::from(id.checked_sub(1)?))
    }

    pub fn camp_regions(&self) -> &[u16] {
        &self.camp_regions
    }

    #[inline]
    pub fn continent(&self, plot: PlotId) -> u8 {
        self.continent[plot.index()]
    }

    #[inline]
    pub fn has_fresh_water(&self, plot: PlotId) -> bool {
        self.fresh_water.contains(plot.index())
    }

    #[inline]
    pub fn has_camp(&self, plot: PlotId) -> bool {
        self.camps.contains(plot.index())
    }

    #[inline]
    pub fn has_goody(&self, plot: PlotId) -> bool {
        self.villages.contains(plot.index())
    }
    pub fn has_meteor(&self, plot: PlotId) -> bool {
        self.has_goody(plot) && self.meteor_sites.contains(&plot)
    }
    pub fn has_village(&self, plot: PlotId) -> bool {
        self.has_goody(plot) && !self.has_meteor(plot)
    }

    #[inline]
    pub fn center_sea_access(&self, center: PlotId) -> bool {
        self.sea_centers.contains(center.index())
    }

    pub(super) fn set_center_domains(&mut self, center: PlotId) {
        let coastal = self
            .geometry
            .neighbors_raw(center)
            .into_iter()
            .filter_map(PlotId::into_option)
            .any(|n| self.terrain(n).is_water());
        if coastal {
            self.sea_centers.insert(center.index());
        } else {
            self.sea_centers.remove(center.index());
        }
    }

    #[inline]
    pub fn is_coastal_land(&self, plot: PlotId) -> bool {
        if self.terrain(plot).is_water() {
            return false;
        }
        self.geometry
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .any(|n| self.is_navigable_water(n) && self.feature(n) != Feature::Lake)
    }

    #[inline]
    pub fn landmark(&self, plot: PlotId) -> Option<&'static c6_rules::natural::Landmark> {
        self.natural_wonder(plot)
            .and_then(c6_rules::natural::landmark)
    }
    #[inline]
    /// Supply the feature from the same observation as the rest of the
    /// terrain. Natural wonders are static once discovered.
    pub fn feature_danger(&self, plot: PlotId, feature: Feature) -> u8 {
        self.landmark(plot)
            .map_or_else(|| feature.danger(), |site| site.danger)
    }
    #[inline]
    pub fn has_feature(&self, plot: PlotId) -> bool {
        !matches!(self.feature(plot), Feature::None | Feature::Lake)
            || self.natural_wonder(plot).is_some()
    }
    #[inline]
    pub fn blocked_feature(&self, plot: PlotId) -> bool {
        self.feature(plot) == Feature::Ice || self.landmark(plot).is_some_and(|s| s.impassable)
    }
    #[inline]
    pub fn is_impassable(&self, plot: PlotId) -> bool {
        self.terrain(plot) == Terrain::Mountain || self.blocked_feature(plot)
    }
    #[inline]
    pub fn is_passable_land(&self, plot: PlotId) -> bool {
        self.terrain(plot).is_passable_land() && !self.blocked_feature(plot)
    }

    #[inline]
    pub fn is_navigable_water(&self, plot: PlotId) -> bool {
        self.terrain(plot).is_water() && !self.blocked_feature(plot)
    }

    /// Connected map area. Water and impassability both split components.
    pub fn area(&self, origin: PlotId) -> BitSet {
        let kind = |p| {
            (
                // Sea level changes terrain without rebuilding map areas.
                // FindAlternateLocation still prefers the old landmass.
                self.terrain(p).is_water() && !self.is_submerged(p),
                self.is_passable_land(p) || self.is_navigable_water(p),
            )
        };
        let target = kind(origin);
        let mut seen = BitSet::new(self.plot_count());
        seen.insert(origin.index());
        let mut open = vec![origin];
        while let Some(p) = open.pop() {
            for n in self.geometry().neighbors_raw(p) {
                if n.is_some() && !seen.contains(n.index()) && kind(n) == target {
                    seen.insert(n.index());
                    open.push(n);
                }
            }
        }
        seen
    }

    pub(in crate::state) fn supplies_fresh_water(&self, p: PlotId) -> bool {
        matches!(self.feature(p), Feature::Oasis | Feature::Lake)
            || self.landmark(p).is_some_and(|site| site.fresh)
    }

    // Plot::IsFreshWater checks the plot itself and all six neighbors.
    // Water, impassable features and mountains cannot receive fresh water.
    pub(in crate::state) fn refresh_fresh_water(&mut self, p: PlotId) -> bool {
        if self.is_passable_land(p)
            && (self.has_any_river(p)
                || self.supplies_fresh_water(p)
                || self
                    .geometry
                    .neighbors_raw(p)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .any(|n| self.supplies_fresh_water(n)))
        {
            self.fresh_water.insert(p.index())
        } else {
            self.fresh_water.remove(p.index())
        }
    }

    pub fn recompute_fresh_water(&mut self) {
        for i in 0..self.plot_count() {
            self.refresh_fresh_water(PlotId::from_index(i));
        }
    }
}
