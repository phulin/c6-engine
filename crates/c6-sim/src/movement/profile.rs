//! Inputs to the directed edge evaluator. Live steps and searches use the same
//! terrain, border, stacking, escort and cost rules.
use super::{MoveError, infrastructure};
use crate::modifiers::{self, MovementSite};
use crate::state::{GameState, Unit};
use c6_core::{MovementPoints as Mp, PlotId, RouteTier};
use c6_rules::{Domain, Feature, RuleFlag, Terrain, UnitDef};

const WATER: u8 = 1;
const OCEAN: u8 = 2;
const MOUNTAIN: u8 = 4;
const ICE: u8 = 8;
const HILLS: u8 = 16;
// Two-bit feature cost class. All nonzero classes add one MP, but
// only ordinary woods and rainforest admit the woods exemption.
const BURNING: u8 = 32;
const ROUGH: u8 = 64;
const WOODS: u8 = 96;
const FEATURE: u8 = BURNING | ROUGH;
const CITY: u8 = 128;
// Edges only use bits 0..6 of the two masks.
const BRIDGE: u8 = 64;
const CANAL: u8 = 128;
// A teleporting landmark cannot host a district. Encode these mutually
// exclusive sites in the two spare bits of the cliff mask.
const FREE_EMBARK: u8 = 64;
const PAID_EMBARK: u8 = 128;
const NO_TRANSIT: u8 = FREE_EMBARK | PAID_EMBARK;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TileNav {
    bits: u8,
    route: RouteTier,
    rivers: u8,
    cliffs: u8,
    unfinished_shores: Option<bool>,
    shore_domain: Option<Domain>,
    pub(super) polder: bool,
}

#[derive(Clone, Copy)]
pub(super) enum StartTerrain {
    Ordinary,
    Clear,
    Coast { clear: bool },
}

impl TileNav {
    pub fn unexplored(domain: Domain) -> Self {
        Self {
            bits: if domain == Domain::Sea { WATER } else { 0 },
            ..Self::default()
        }
    }
    pub fn unknown() -> Self {
        Self {
            bits: ICE,
            ..Self::default()
        }
    }
    fn roughness(f: Feature, hills: bool) -> u8 {
        let feature = match f {
            Feature::Woods | Feature::Rainforest => WOODS,
            f if f.danger() != 0 => BURNING,
            f if f.movement_surcharge() != 0 => ROUGH,
            _ => 0,
        };
        (hills as u8) * HILLS | feature
    }
    pub fn without_cliffs(mut self) -> Self {
        self.cliffs &= NO_TRANSIT;
        self
    }
    /// Price the first step beyond the frontier. The path pays for the real
    /// ground and road, but PathValid only rejects terrain it has explored.
    pub fn across_frontier(self, domain: Domain) -> Self {
        // Shore pricing sees the city's domain even on the first unseen
        // water tile. A formation starting at sea can re-enter claimed
        // water at ordinary cost (Windows 61, 1439844).
        if self.water() {
            return Self {
                shore_domain: self.shore_domain,
                ..Self::unexplored(Domain::Sea)
            };
        }
        Self {
            // The first unknown land tile is legal even for a ship. Keep
            // land pricing and its refill domain (Windows 54, 1135525).
            bits: self.bits & (HILLS | FEATURE | CITY),
            rivers: if domain == Domain::Sea { CANAL } else { 0 },
            route: self.route,
            polder: self.polder,
            ..Self::default()
        }
    }
    pub fn new(
        t: Terrain,
        f: Feature,
        hills: bool,
        city: bool,
        route: RouteTier,
        (rivers, cliffs): (u8, u8),
        bridge: bool,
        canal: bool,
        district_shores: Option<bool>,
    ) -> Self {
        let bits = (t.is_water() as u8) * WATER
            | ((t == Terrain::Ocean) as u8) * OCEAN
            | ((t == Terrain::Mountain) as u8) * MOUNTAIN
            | ((f == Feature::Ice) as u8) * ICE
            | Self::roughness(f, hills)
            | (city as u8) * CITY;
        Self {
            bits,
            route,
            polder: false,
            unfinished_shores: None,
            shore_domain: None,
            rivers: rivers | (bridge as u8) * BRIDGE | (canal as u8) * CANAL,
            cliffs: cliffs
                | match district_shores {
                    Some(true) => FREE_EMBARK,
                    Some(false) => PAID_EMBARK,
                    None => 0,
                },
        }
    }
    pub fn live(s: &GameState, p: PlotId) -> Self {
        let r = s.rules();
        let b = s.board();
        let district = b.district(p).and_then(|id| s.districts().get(id));
        let mut tile = Self::new(
            b.terrain(p),
            b.feature(p),
            b.is_hills(p),
            s.city_at_plot(p).is_some(),
            b.route(p),
            b.edge_masks(p),
            infrastructure::bridge(s, p),
            infrastructure::dual_domain(s, p),
            district
                .filter(|d| d.completed)
                .map(|d| r.district(d.kind).free_embark)
                // The internal Wonder district is complete even while
                // building. Its false flag overrides a source city center.
                .or_else(|| {
                    (b.city_owner(p).is_some()
                        && (b.wonder(p).is_some() || b.wonder_site(p).is_some()))
                    .then_some(false)
                }),
        )
        .with_landmark(b.landmark(p));
        if tile.water() {
            tile.shore_domain = if b.submerged_land_domain.contains(p.index()) {
                Some(Domain::Land)
            } else {
                b.city_owner(p).map(|_| Domain::Sea)
            };
        }
        tile.unfinished_shores = district
            .filter(|d| !d.completed)
            .map(|d| r.district(d.kind).free_embark);
        tile.polder = b.improvement(p) == Some(c6_core::ImprovementKind::Polder);
        tile
    }
    fn with_landmark(mut self, landmark: Option<&c6_rules::natural::Landmark>) -> Self {
        if let Some(s) = landmark {
            if s.teleport {
                self.cliffs |= NO_TRANSIT;
            }
            if s.impassable {
                self.bits |= ICE;
            }
            if s.surcharge > 0 && self.bits & FEATURE == 0 {
                self.bits |= ROUGH;
            }
        }
        self
    }
    /// Plot::GetMovementCost is intrinsic. Routes and a unit's terrain
    /// exemptions affect entry costs only. City centers always cost one.
    pub fn start_terrain(self, allow_clear: bool) -> StartTerrain {
        if self.bits & (WATER | OCEAN) == WATER {
            StartTerrain::Coast { clear: allow_clear }
        } else if allow_clear
            && (self.city() || self.bits & (HILLS | FEATURE | MOUNTAIN | ICE) == 0)
        {
            StartTerrain::Clear
        } else {
            StartTerrain::Ordinary
        }
    }
    #[cfg(test)]
    pub fn mountain(self) -> bool {
        self.bits & MOUNTAIN != 0
    }
    pub fn hills(self) -> bool {
        self.bits & HILLS != 0
    }
    pub fn hazardous(self) -> bool {
        self.bits & FEATURE == BURNING
    }
    pub fn no_transit(self) -> bool {
        self.cliffs & NO_TRANSIT == NO_TRANSIT
    }
    fn district_shores(self) -> Option<bool> {
        match self.cliffs & NO_TRANSIT {
            FREE_EMBARK => Some(true),
            PAID_EMBARK => Some(false),
            _ => self.city().then_some(true),
        }
    }
    pub fn city(self) -> bool {
        self.bits & CITY != 0
    }
    pub(super) fn shallow_water(self) -> bool {
        self.bits & (WATER | OCEAN) == WATER
    }

    /// A move into shallow water satisfies the shore test by itself.
    /// Ocean entry needs some other shallow neighbor of the source.
    pub(super) fn offshore(
        self,
        g: &c6_core::HexGeometry,
        origin: PlotId,
        tile: impl Fn(PlotId) -> Self,
    ) -> bool {
        self.bits & OCEAN != 0
            && !g
                .neighbors_raw(origin)
                .into_iter()
                .any(|n| n.is_some() && tile(n).shallow_water())
    }

    pub(super) fn water(self) -> bool {
        self.bits & WATER != 0
    }
    fn bridge(self) -> bool {
        self.water() && self.rivers & BRIDGE != 0
    }
    pub fn blocked(self) -> bool {
        self.bits & (MOUNTAIN | ICE) != 0
    }
    pub fn land(self) -> bool {
        !self.blocked()
            && (!self.water() || self.bridge() || self.shore_domain == Some(Domain::Land))
    }
    pub fn sea(self) -> bool {
        !self.blocked() && (self.water() || self.rivers & CANAL != 0)
    }
    pub fn tunnel_exit(self) -> bool {
        self.land() && !self.water()
    }
    // CrossingRiver looks up the direction to the destination even on a
    // nonadjacent portal link. CrossingPortal then adds its own cost.
    pub fn portal_river(self, g: &c6_core::HexGeometry, origin: PlotId, to: PlotId) -> bool {
        g.direction_to(origin, to)
            .is_some_and(|dir| self.river(dir as usize))
    }
    pub fn without_rivers(mut self) -> Self {
        self.rivers &= !0x3f;
        self
    }
    pub fn river(self, dir: usize) -> bool {
        self.rivers & (1 << dir) != 0
    }
    pub fn minimum(self) -> Mp {
        self.route
            .edge_cost(self.route, false)
            .unwrap_or(Mp::ONE)
            .min(if self.bridge() { Mp::HALF } else { Mp::ONE })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Occupants {
    friendly: u16,
    neutral: u16,
    hostile: u16,
    pub capturable: bool,
    pub parked_combat_air: bool,
    pub embarked_layers: u16,
    pub controllers: u8,
}
impl Occupants {
    pub fn add(&mut self, def: &UnitDef, friendly: bool, war: bool, intercepting: bool) {
        let bit = def.stack_bit();
        if friendly {
            self.friendly |= bit;
        } else if !war && def.on_primary_layer() {
            // GetFriendlyUnitsOfTypeCount counts any peaceful foreign
            // primary-layer occupant, regardless of its formation class.
            // Transit is possible, but neither stopping nor staging is.
            self.friendly |= def.layer_mask();
        } else if !war {
            self.neutral |= bit;
        } else if def.domain == Domain::Air && !intercepting {
            // Stationed aircraft permit an overrun. An intercepting
            // fighter blocks hostile entry on the primary layer.
            self.parked_combat_air |= def.is_combat();
        } else if def.on_primary_layer() && !def.is_combat() {
            self.capturable = true;
        } else {
            self.hostile |= def.layer_mask();
        }
    }
    pub fn foreign_religious(self) -> bool {
        (self.neutral | self.hostile) & UnitDef::RELIGIOUS != 0
    }
    pub fn allow_religious_transit(&mut self) {
        // MoveTo ignores stacking on intermediate placements. A neutral
        // religious unit can be crossed, including at a tunnel exit.
        self.friendly |= self.neutral & UnitDef::RELIGIOUS;
        self.clear_religious();
    }
    pub fn clear_religious(&mut self) {
        self.neutral &= !UnitDef::RELIGIOUS;
    }
    pub fn defender(self, mask: u16) -> bool {
        self.hostile & mask != 0
    }
    pub fn enemy(self, mask: u16) -> bool {
        self.defender(mask) || self.capturable && mask & UnitDef::PRIMARY != 0
    }
    pub fn without_enemy(&mut self) {
        self.hostile = 0;
        self.capturable = false;
    }
    pub fn conflict(self, mask: u16) -> bool {
        self.friendly & mask != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Member {
    pub domain: Domain,
    pub can_embark: bool,
    pub ignores_zoc: bool,
    pub stack: u16,
    pub religion: Option<c6_core::ReligionId>,
    combat: bool,
    pub projects_attack: bool,
    pub ranged_dominant: bool,
    pub started_embarked: bool,
    formation_domain: Domain,
    captures: bool,
    pub(super) ocean: bool,
    exemptions: Exemptions,
    shares: bool,
    open: bool,
    pub(super) district_access: bool,
    pub(super) blocked_by: c6_core::BitMask64,
}

/// The formation tests each cost component independently. An exemption
/// applies when every member has it or an Escort Mobility source grants it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Exemptions(u8);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MoveClass(Domain, bool, bool, bool, Exemptions);
impl Member {
    pub fn movement_class(self) -> MoveClass {
        MoveClass(
            self.domain,
            self.can_embark,
            self.formation_domain == Domain::Sea,
            self.ocean,
            self.exemptions,
        )
    }
    pub fn denied(self, e: Edge) -> bool {
        self.denied_by(e.closed, e.owner)
    }

    #[inline]
    pub fn denied_by(&self, closed: bool, owner: Option<c6_core::PlayerId>) -> bool {
        closed && !self.open || owner.is_some_and(|id| self.blocked_by.contains(id.index()))
    }
}
impl Exemptions {
    const CLIFFS: u8 = 1;
    const RIVERS: u8 = 2;
    const HILLS: u8 = 4;
    const WOODS: u8 = 8;
    const SHORES: u8 = 16;
    const TERRAIN: u8 = 32;
    const CROSS_SHORE: u8 = 64;

    fn has(self, property: u8) -> bool {
        self.0 & property != 0
    }

    fn for_group(members: impl Iterator<Item = Member>) -> Self {
        let mut all = u8::MAX;
        let mut shared = 0;
        for m in members {
            all &= m.exemptions.0;
            // Formation::UpdateAttributes ORs embarkation for crossing a
            // shore. Placement still checks each member on open water.
            if m.can_embark {
                shared |= Self::CROSS_SHORE;
            }
            if m.shares {
                shared |= m.exemptions.0;
            }
        }
        Self(all | shared)
    }
}

/// TestAttackInto validates the whole formation before combat. Ships can
/// stay behind on an earlier movement step, never on the attack itself.
pub(super) struct Melee {
    lead: Member,
    partners: Escorts,
}
impl Melee {
    pub fn new(s: &GameState, u: &Unit) -> Option<Self> {
        Self::in_view(s, u, super::NavView::Actual)
    }
    pub fn in_view(s: &GameState, u: &Unit, view: super::NavView) -> Option<Self> {
        let lead = Member::resolve(s, u).ok()?;
        let mut partners = [None; CAPACITY - 1];
        if u.escort.is_some() {
            for (slot, id) in partners
                .iter_mut()
                .zip(super::escorts::members(s, u, view).filter(|&id| id != u.id))
            {
                *slot = Some(Member::resolve(s, s.units().get(id)?).ok()?);
            }
        }
        Some(Self { lead, partners })
    }

    pub fn can_enter_with(&self, edge: Edge, embarked: bool, mp: Mp) -> bool {
        self.lead
            .step(edge, embarked, false)
            .is_ok_and(|step| step.cost <= mp)
    }

    pub fn can_attack(&self, mut edge: Edge, embarked: bool, parked: bool) -> bool {
        // VALIDATE_ALLOW_ATTACK admits a hostile defender and its
        // district, but never opens a neutral defensible district.
        edge.occupants = Occupants::default();
        if edge.guarded == Some(true) {
            if std::iter::once(self.lead)
                .chain(self.partners.iter().flatten().copied())
                .any(|m| (!parked || m.domain != Domain::Sea) && m.ranged_dominant)
            {
                return false;
            }
            edge.guarded = None;
        }
        if self.partners[0].is_none() {
            return self
                .lead
                .entry(edge, embarked, true)
                .is_ok_and(|next| !next);
        }
        let partners = self
            .partners
            .iter()
            .copied()
            .map_while(|m| m)
            .filter(|m| !parked || m.domain != Domain::Sea);
        let exemptions = Exemptions::for_group(std::iter::once(self.lead).chain(partners.clone()));
        let lead = Member {
            exemptions,
            ..self.lead
        };
        lead.entry(edge, embarked, true).is_ok_and(|next| !next)
            && partners.into_iter().all(|m| {
                Member { exemptions, ..m }
                    .entry(edge, m.embarked_at(edge.from), true)
                    .is_ok()
            })
    }
}

impl Member {
    #[inline]
    pub fn blocked_district(&self, guarded: Option<bool>) -> bool {
        !self.district_access && guarded.is_some_and(|hostile| !hostile || self.combat)
    }
    #[inline]
    pub fn resolve(s: &GameState, u: &Unit) -> Result<Self, MoveError> {
        Self::resolve_from(s, u, None)
    }
    pub(super) fn resolve_from(
        s: &GameState,
        u: &Unit,
        original: Option<c6_core::PlayerId>,
    ) -> Result<Self, MoveError> {
        let r = s.rules();
        let def = r.unit(u.kind);
        let f = &def.flags;
        let p = s.players().get(u.owner).ok_or(MoveError::UnknownUnit)?;
        // Embarkation alone consults both owners. Ocean access and embarked
        // movement bonuses still belong to the current controller.
        let embark = |p: &crate::state::Player| {
            p.kind != crate::state::PlayerKind::Barbarian
                && (r.embark_tech.is_some_and(|t| p.has_tech(t))
                    || def.early_embark.is_some_and(|t| p.has_tech(t))
                    || (f.is_trader
                        && modifiers::Evaluation::for_player(s, p.id)
                            .has_flag(RuleFlag::TraderEmbark)))
        };

        let ability = modifiers::unit_abilities(s, u);
        let zeal = def.religious_strength > 0 && ability(RuleFlag::MissionaryTerrain);
        Ok(Self {
            domain: def.domain,
            stack: def.stack_bit(),
            religion: u.religion,
            combat: def.is_combat(),
            projects_attack: def.is_combat() || def.flags.theological_attack,
            // IsValidLocation compares against GetCombat(false), including
            // the era-based defense of the actual embarked unit.
            ranged_dominant: if u.embarked && def.ranged.max(def.bombard) > 0 {
                use crate::combat::weapon_strength;
                use c6_rules::AttackMode::*;
                weapon_strength(s, u, Ranged).max(weapon_strength(s, u, Bombard))
                    > weapon_strength(s, u, Melee)
            } else {
                def.ranged.max(def.bombard) > def.melee
            },
            started_embarked: u.embarked,
            formation_domain: if u.embarked && !s.unit_grants(u.id).pending_sea_domain {
                Domain::Sea
            } else {
                def.domain
            },
            captures: def.can_capture_on_entry(),
            can_embark: def.domain != Domain::Sea
                && (embark(p)
                    || original
                        .or_else(|| s.captured_from(u.id))
                        .and_then(|id| s.players().get(id))
                        .is_some_and(embark)),
            ocean: ability(RuleFlag::OceanAccess)
                || (def.domain == Domain::Sea
                    && p.gp_bonuses.contains(
                        c6_rules::great_people::actions::Legacy::OceanNavigation as usize,
                    ))
                || r.ocean_tech.is_some_and(|t| p.has_tech(t)),
            exemptions: Exemptions(
                u8::from(ability(RuleFlag::ScaleCliffs)) * Exemptions::CLIFFS
                    | u8::from(f.ignores_rivers || zeal || ability(RuleFlag::IgnoresRiverPenalty))
                        * Exemptions::RIVERS
                    | u8::from(f.ignores_hills || ability(RuleFlag::IgnoreHills))
                        * Exemptions::HILLS
                    | u8::from(f.ignores_woods || ability(RuleFlag::IgnoreWoods))
                        * Exemptions::WOODS
                    | u8::from(ability(RuleFlag::IgnoreShores)) * Exemptions::SHORES
                    | u8::from(zeal || ability(RuleFlag::IgnoresTerrainCost)) * Exemptions::TERRAIN,
            ),
            shares: u.escort.is_some() && super::shares_mobility(s, u),
            open: super::borders::exempt(def, s, u.id),
            district_access: f.is_trader || f.spy,
            blocked_by: {
                let mut mask = c6_core::BitMask64::EMPTY;
                if let Some(t) = u.tribe.and_then(|id| s.tribes().get(id.index())) {
                    for &(owner, _) in &t.bribes {
                        mask.insert(owner.index());
                    }
                }
                if def.promotion_class == c6_rules::UnitClass::RockBand {
                    for (id, _) in s.players().iter() {
                        if id != u.owner
                            && modifiers::Evaluation::for_player(s, id)
                                .has_flag(RuleFlag::BlockRockBands)
                        {
                            mask.insert(id.index());
                        }
                    }
                }
                mask
            },
            ignores_zoc: f.ignores_zoc,
        })
    }

    #[inline(always)]
    fn entry(&self, edge: Edge, embarked: bool, pass: bool) -> Result<bool, MoveError> {
        let Edge {
            from,
            to,
            dir,

            guarded,
            occupants,
            ..
        } = edge;
        if dir == 6
            && (self.domain != Domain::Land || embarked || !from.tunnel_exit() || !to.tunnel_exit())
        {
            return Err(MoveError::Impassable);
        }
        if to.blocked() {
            return Err(MoveError::Impassable);
        }
        if self.denied(edge) {
            return Err(MoveError::ClosedBorders);
        }
        let next_embarked = self.embarked_at(to);
        let water = self.domain == Domain::Sea && to.water() || next_embarked;
        let transition = self.domain == Domain::Land && next_embarked != embarked;
        match self.domain {
            Domain::Air => return Err(MoveError::Impassable),
            Domain::Sea if !to.sea() => return Err(MoveError::Impassable),
            // PathValid checks both physical shore crossings. Between two
            // flooded tiles only the destination domain matters, so a Scout
            // can cross sunken land but cannot leave it (55, 1698966/1699080).
            Domain::Land
                if !self.can_embark
                    && (next_embarked
                        || from.water() != to.water()
                            && !self.exemptions.has(Exemptions::CROSS_SHORE))
                    || transition && next_embarked && edge.offshore =>
            {
                return Err(MoveError::CannotEmbark);
            }
            _ => {}
        }
        if water && to.bits & OCEAN != 0 && !self.ocean {
            return Err(MoveError::CannotEnterOcean);
        }
        if self.domain == Domain::Land
            && from.water() != to.water()
            && !from.city()
            && !to.city()
            && from.cliffs & (1 << dir) != 0
            && !self.exemptions.has(Exemptions::CLIFFS)
        {
            return Err(MoveError::CliffBlocked);
        }
        let mask = self.stack;
        if self.blocked_district(guarded)
            || occupants.hostile & mask != 0
            || occupants.capturable && !self.captures && mask & UnitDef::PRIMARY != 0
            || occupants.neutral & mask != 0
        {
            return Err(MoveError::BlockedByEnemy);
        }
        if (!pass || to.no_transit()) && occupants.conflict(mask) {
            return Err(MoveError::BlockedByFriendlyStack);
        }
        Ok(next_embarked)
    }

    #[inline(always)]
    pub fn embarked_at(&self, tile: TileNav) -> bool {
        self.domain == Domain::Land && !tile.land()
    }
    // Both shore rules check the water plot against the formation's
    // starting domain. An embarked formation can leave and re-enter
    // claimed water along the same path (Windows 53, 708767).
    #[inline]
    pub(in crate::movement) fn prices_shore(&self, edge: Edge) -> bool {
        self.prices_shore_tiles(edge.from, edge.to)
    }

    #[inline]
    pub(in crate::movement) fn prices_shore_tiles(&self, from: TileNav, to: TileNav) -> bool {
        if from.water() == to.water() {
            return false;
        }
        let water = if from.water() { from } else { to };
        !water.bridge() && water.shore_domain != Some(self.formation_domain)
    }

    #[inline(always)]
    pub fn step(&self, edge: Edge, embarked: bool, pass: bool) -> Result<TerrainStep, MoveError> {
        let next_embarked = self.entry(edge, embarked, pass)?;
        let Edge { from, to, dir, .. } = edge;
        let bridge = self.domain == Domain::Land && to.bridge();
        let water = to.water() && !bridge;
        // A unit exemption waives CrossingRiver, but cannot turn an
        // unbridged route into a discount. City edges never cross a river.
        let river = !from.water()
            && !to.water()
            && !from.city()
            && !to.city()
            && if dir == 6 {
                edge.portal_river
            } else {
                from.river(dir)
            };
        let cost = {
            let mut whole = 1 + 2 * u32::from(to.polder);
            if !water && !self.exemptions.has(Exemptions::TERRAIN) {
                whole += (to.bits & HILLS != 0 && !self.exemptions.has(Exemptions::HILLS)) as u32;
                whole += (to.bits & FEATURE != 0
                    && !(self.exemptions.has(Exemptions::WOODS) && to.bits & FEATURE == WOODS))
                    as u32;
            }
            whole += 2 * u32::from(dir == 6);
            if river && !self.exemptions.has(Exemptions::RIVERS) {
                whole += 2;
            }
            // Embarking and Disembarking both inspect physical water.
            // Neither charges between two water plots at a bridge.
            // Windows XP2 gates both district flags on source completion
            // in both directions. An unfinished Industrial Zone overrides
            // the Harbor it is reached from (64, 2129947).
            if self.domain == Domain::Land
                && self.prices_shore(edge)
                && !self.exemptions.has(Exemptions::SHORES)
                && !from.district_shores().is_some_and(|free| {
                    to.unfinished_shores
                        .or_else(|| to.district_shores())
                        .unwrap_or(free)
                })
            {
                whole += 2;
            }
            let regular = if to.city() {
                Mp::ONE
            } else {
                Mp::from_whole(whole)
            };
            from.route
                .edge_cost(to.route, river)
                .unwrap_or(regular)
                .min(regular)
        };
        Ok(TerrainStep {
            cost,
            next_embarked,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TerrainStep {
    pub cost: Mp,
    pub next_embarked: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Edge {
    pub from: TileNav,
    pub offshore: bool,
    pub to: TileNav,
    pub dir: usize,
    pub portal_river: bool,
    pub closed: bool,
    pub owner: Option<c6_core::PlayerId>,
    /// Foreign district with a defense strength, carrying its current war status.
    pub guarded: Option<bool>,
    pub occupants: Occupants,
}

pub(super) use crate::state::world_mut::escorts::CAPACITY;
pub(super) type Escorts = [Option<Member>; CAPACITY - 1];

/// The same movement rows serve live placement, activation and path refills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Allowance {
    base: [Mp; 2],
    bonus: [i32; MovementSite::COUNT],
    embarked_bonus: i32,
    clear: i32,
    longship: bool,
}

impl Allowance {
    pub fn new(s: &GameState, u: &Unit) -> Self {
        Self::with_bonuses(s, u, modifiers::movement_bonuses(s, u))
    }

    pub fn placement(s: &GameState, u: &Unit, from: PlotId, embarked: bool) -> Mp {
        // SetLocation precedes SetEmbarked. The Berserker’s war bonus,
        // vegetation and auras still apply from the origin when the new
        // domain clamps movement. Border access uses the arrival plot.
        if u.kind == c6_core::UnitKind::NorwegianBerserker {
            return Self::new(s, u).live_with_auras(
                s,
                u,
                u.plot,
                from,
                embarked,
                super::NavView::Actual,
            );
        }
        let mut ctx = modifiers::Evaluation::for_projected_unit(s, u, u.plot);
        let owner = s.board().owner(u.plot);
        ctx.movement = Some(MovementSite::new(
            super::borders::territory_of(s, u.owner, owner),
            owner.is_some_and(|id| s.is_at_war(u.owner, id)),
            false,
            false,
        ));
        ctx.ground = Some((
            s.board().feature(from).vegetation(),
            s.board().owner(from) == Some(u.owner),
        ));
        let bonus = ctx.sum_i32(
            c6_rules::TargetKind::Unit,
            c6_rules::Channel::MovementAllowance,
        );
        Self::with_bonuses(s, u, [bonus; MovementSite::COUNT]).live_with_auras(
            s,
            u,
            u.plot,
            from,
            embarked,
            super::NavView::Actual,
        )
    }

    fn with_bonuses(s: &GameState, u: &Unit, bonus: [i32; MovementSite::COUNT]) -> Self {
        let r = s.rules();
        let def = r.unit(u.kind);
        let base = Mp::from_whole(def.base_movement as u32);
        let water = if def.domain == Domain::Land && !def.flags.fights_embarked {
            Mp::from_whole(super::embarked_base(s, u))
        } else {
            base
        };
        Self {
            base: [base, water],
            bonus,
            embarked_bonus: modifiers::unit_bonus(s, u, c6_rules::Channel::EmbarkedMovement),
            longship: u.kind == c6_core::UnitKind::NorwegianLongship,
            clear: modifiers::unit_bonus(s, u, c6_rules::Channel::ClearTerrainStartMovement),
        }
    }

    #[inline]
    fn at(
        &self,
        site: usize,
        water: bool,
        start: StartTerrain,
        extra: i32,
        bonus_active: bool,
    ) -> Mp {
        // XP2 uses the new domain's base during placement. Unit abilities
        // (Mana and Mediterranean Colonies) update after the movement cap.
        let extra = extra + i32::from(bonus_active) * self.embarked_bonus;
        let start = match start {
            // GetMaxMoves tests IsEmbarked, not IsWater. A tank on
            // submerged coast still gets its clear start (52/55).
            StartTerrain::Coast { .. } if self.longship => 1,
            StartTerrain::Clear | StartTerrain::Coast { clear: true } if !water => self.clear,
            _ => 0,
        };
        self.base[water as usize].add_signed_whole(self.bonus[site] + start + extra)
    }

    pub fn live(
        &self,
        state: &GameState,
        u: &Unit,
        plot: PlotId,
        embarked: bool,
        view: super::NavView,
    ) -> Mp {
        self.live_with_auras(state, u, plot, plot, embarked, view)
    }

    fn live_with_auras(
        &self,
        state: &GameState,
        u: &Unit,
        plot: PlotId,
        aura_origin: PlotId,
        embarked: bool,
        view: super::NavView,
    ) -> Mp {
        // Failed placement leaves a live roster entry. TurnManager still
        // restores its moves, without any terrain or adjacent units.
        if plot.is_none() {
            let site = MovementSite::new(
                super::borders::territory_of(state, u.owner, None),
                false,
                false,
                false,
            );
            return self.at(
                site as usize,
                embarked,
                StartTerrain::Ordinary,
                0,
                u.embarked,
            );
        }
        let known = view
            .observer()
            .and_then(|id| state.players().get(id))
            .is_none_or(|p| p.discovered.contains(plot.index()));
        let owner = if known {
            state.board().owner(plot)
        } else {
            None
        };
        let site = MovementSite::new(
            super::borders::territory_of(state, u.owner, owner),
            owner.is_some_and(|id| state.is_at_war(u.owner, id)),
            known && state.board().feature(plot).vegetation(),
            owner == Some(u.owner),
        );
        let start = if known && (self.longship || self.clear != 0) {
            TileNav::live(state, plot).start_terrain(true)
        } else {
            StartTerrain::Ordinary
        };
        let (commander, comandante) = crate::progression::great_people::military::commanded_from(
            state,
            u,
            aura_origin,
            view.observer(),
            crate::progression::great_people::military::Bonus::Movement,
        );
        // A departed Guru can leave a stationary neighbor's movement
        // grant in place. Combat proposals test adjacency afresh.
        let commander = commander
            || (aura_origin == u.plot && state.unit_grants(u.id).retained_guidance)
            || crate::progression::religion::guru::guided_in(
                state,
                u,
                aura_origin,
                view.observer(),
            );
        // The emergency movement modifier is attached by a plot
        // requirement. Like auras, it updates after the placement cap.
        let territory = if aura_origin == plot {
            owner
        } else {
            state.board().owner(aura_origin)
        };
        // UnitInEnemyTerritory refreshes on movement, not border changes.
        // At the embark clamp SetLocation may already have moved the unit.
        let retained = if u.kind == c6_core::UnitKind::NorwegianBerserker {
            let grants = state.unit_grants(u.id);
            let live = state.units().get(u.id).map(|u| u.plot);
            let attached = if live == Some(aura_origin) {
                grants.hostile_entry
            } else if live == Some(plot) {
                grants.previous_hostile_entry
            } else {
                state
                    .board()
                    .owner(aura_origin)
                    .is_some_and(|p| state.is_at_war(u.owner, p))
            };
            let projected = matches!(
                site,
                MovementSite::Hostile | MovementSite::HostileVegetation
            );
            (i32::from(attached) - i32::from(projected))
                * (self.bonus[MovementSite::Hostile as usize]
                    - self.bonus[MovementSite::Foreign as usize])
        } else {
            0
        };
        self.at(
            site as usize,
            embarked,
            start,
            state
                .congress()
                .unit_emergency_movement(u.id, u.owner, territory)
                + retained
                + i32::from(commander)
                + i32::from(comandante)
                + i32::from(super::search::supplied(state, u, aura_origin, view)),
            u.embarked,
        )
    }
}

/// Resolve rule lookups once for every member of a formation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct UnitMoveProfile {
    pub lead: Member,
    pub escort: Escorts,
    pub formations: u16,
    pub zoc: bool,
    allowances: [Allowance; CAPACITY],
    path_base: [Mp; 2],
    exemptions: Exemptions,
}

impl UnitMoveProfile {
    pub fn new(s: &GameState, u: &Unit) -> Option<Self> {
        Self::in_view(s, u, super::NavView::Actual)
    }
    pub fn in_view(s: &GameState, u: &Unit, view: super::NavView) -> Option<Self> {
        let r = s.rules();
        let mut lead = Member::resolve(s, u).ok()?;
        let mut formations = lead.stack;
        let mut zoc = !lead.ignores_zoc;
        let mut path_base = [Mp::MAX; 2];
        let mut allowances = [Allowance::default(); CAPACITY];
        let mut escort = [None; CAPACITY - 1];

        for (index, id) in std::iter::once(u.id)
            .chain(super::escorts::members(s, u, view).filter(|&id| id != u.id))
            .enumerate()
        {
            let member = s.units().get(id)?;
            if id != u.id {
                let other = Member::resolve(s, member).ok()?;
                // Formation::UpdateAttributes takes the lowest domain (sea first).
                if other.formation_domain == Domain::Sea {
                    lead.formation_domain = Domain::Sea;
                }
                formations |= other.stack;
                zoc &= !other.ignores_zoc;
                escort[index - 1] = Some(other);
            }
            let allowance = Allowance::new(s, member);
            allowances[index] = allowance;
            // A ship has no land budget when pricing a crossing into a city.
            let land = if r.unit(member.kind).domain == Domain::Sea {
                Mp::ZERO
            } else {
                allowance.base[0]
            };
            path_base[0] = path_base[0].min(land);
            path_base[1] = path_base[1].min(allowance.base[1]);
        }
        Some(Self {
            lead,
            escort,
            formations,
            zoc,
            allowances,
            path_base,
            exemptions: Exemptions::for_group(
                std::iter::once(lead).chain(escort.iter().flatten().copied()),
            ),
        })
    }
    /// Compact the surviving land members and keep the original indices
    /// for per-unit commander effects. A ship may also escort an admiral.
    pub fn without_ships(&self) -> Option<(Self, [usize; CAPACITY])> {
        self.escort[0]?;
        let mut land = *self;
        land.escort.fill(None);
        land.zoc = true;
        land.path_base = [Mp::MAX; 2];
        let mut indices = [0; CAPACITY];
        let mut n = 0;
        for (i, m) in std::iter::once(self.lead)
            .chain(self.partners())
            .enumerate()
        {
            if m.domain == Domain::Sea {
                land.formations &= !m.stack;
                continue;
            }
            if n == 0 {
                land.lead = m;
                if !m.started_embarked {
                    land.lead.formation_domain = m.domain;
                }
            } else {
                land.escort[n - 1] = Some(m);
            }
            land.zoc &= !m.ignores_zoc;
            indices[n] = i;
            land.allowances[n] = self.allowances[i];
            for (moves, base) in land.path_base.iter_mut().zip(land.allowances[n].base) {
                *moves = (*moves).min(base);
            }

            n += 1;
        }
        if n == 0 || land.formations == self.formations {
            return None;
        }
        let exemptions = Exemptions::for_group(std::iter::once(land.lead).chain(land.partners()));
        land.exemptions = exemptions;
        Some((land, indices))
    }

    /// An activation starts on the actual surface. On landing only the
    /// remaining land members contribute to the formation budget.
    pub fn initial(
        &self,
        s: &GameState,
        u: &Unit,
        view: super::NavView,
        water: bool,
        parked: bool,
    ) -> Mp {
        if u.escort.is_none() {
            return self.allowances[0].live(s, u, u.plot, water, view);
        }
        let mut budget = super::escorts::Budget::new();
        let ids = std::iter::once(u.id)
            .chain(super::escorts::members(s, u, view).filter(|&id| id != u.id));
        for ((member, id), allowance) in self.moving_members().zip(ids).zip(&self.allowances) {
            if !parked || member.domain != Domain::Sea {
                let m = s.units().get(id).unwrap();
                let moves =
                    allowance.live(s, m, u.plot, water && member.domain == Domain::Land, view);
                budget.add(moves, member.shares);
            }
        }
        budget.get()
    }

    #[inline]
    pub fn lead_allowance(
        &self,
        territory: usize,
        water: bool,
        start: StartTerrain,
        bonus_active: bool,
    ) -> Mp {
        self.allowances[0].at(territory, water, start, 0, bonus_active)
    }
    pub fn allowance(&self, territory: usize, water: bool) -> Mp {
        self.commanded(territory, water, StartTerrain::Ordinary, [0; CAPACITY])
    }
    pub fn commanded(
        &self,
        territory: usize,
        water: bool,
        start: StartTerrain,
        led: [u8; CAPACITY],
    ) -> Mp {
        let mp = |index: usize| {
            self.allowances[index].at(territory, water, start, i32::from(led[index]), water)
        };
        let a = mp(0);
        if self.escort[0].is_none() {
            return a;
        }
        let mut budget = super::escorts::Budget::new();
        budget.add(a, self.lead.shares);
        for (i, member) in self.partners().enumerate() {
            budget.add(mp(i + 1), member.shares);
        }
        budget.get()
    }
    #[inline]
    pub fn partners(&self) -> impl Iterator<Item = Member> {
        self.escort.iter().copied().map_while(|x| x)
    }
    pub fn maximum(&self) -> Mp {
        let best = if self.naval_lead() {
            StartTerrain::Coast { clear: true }
        } else {
            StartTerrain::Clear
        };
        let clear = |territory| self.commanded(territory, false, best, [0; CAPACITY]);
        let land = (0..MovementSite::COUNT).map(clear).max().unwrap();
        if (self.lead.domain == Domain::Land && self.lead.can_embark) || self.naval_lead() {
            land.max(self.allowance(0, true))
                .max(self.allowance(1, true).max(self.allowance(2, true)))
        } else {
            land
        }
    }
    #[inline]
    fn group_edge(&self, mut edge: Edge) -> Edge {
        if edge.occupants.capturable && (self.lead.captures || self.partners().any(|m| m.captures))
        {
            edge.occupants.capturable = false;
        }
        edge
    }

    pub fn moving_members(&self) -> impl Iterator<Item = Member> {
        std::iter::once(self.lead)
            .chain(self.partners())
            .map(move |m| Member {
                exemptions: self.exemptions,
                formation_domain: self.lead.formation_domain,
                ..m
            })
    }
    pub fn can_land_from_frontier(&self, to: TileNav, dir: usize) -> bool {
        self.exemptions.has(Exemptions::CROSS_SHORE)
            && (to.city()
                || to.cliffs & (1 << ((dir + 3) % 6)) == 0
                || self.exemptions.has(Exemptions::CLIFFS))
    }

    /// Terrain and borders for the connectivity precheck. Both ends
    /// represent the same plot, so no crossing exemption can apply.
    #[inline]
    pub fn can_enter_tile(&self, mut edge: Edge) -> bool {
        edge.guarded = None;
        edge.occupants = Occupants::default();
        let embarked = !edge.to.land();
        if self.escort[0].is_none() {
            self.lead.entry(edge, embarked, true).is_ok()
        } else {
            self.can_enter(edge, embarked)
        }
    }

    pub fn can_enter(&self, edge: Edge, embarked: bool) -> bool {
        let edge = self.group_edge(edge);
        self.moving_members().enumerate().all(|(i, m)| {
            m.entry(
                edge,
                if i == 0 {
                    embarked
                } else {
                    m.embarked_at(edge.from)
                },
                true,
            )
            .is_ok()
        })
    }

    /// A new activation always brings movement, wherever it starts. A ship
    /// has none for the approach to a city from the sea.
    pub fn never_stalls(&self) -> bool {
        self.path_base.iter().all(|mp| !mp.is_zero())
            && self.allowances[0].base.iter().all(|&base| {
                self.allowances[0].bonus.iter().all(|&bonus| {
                    let mp = base.add_signed_whole(bonus);
                    !mp.is_zero() && !mp.add_signed_whole(self.allowances[0].clear).is_zero()
                })
            })
    }

    pub fn path_base(&self, water: bool) -> Mp {
        self.path_base[water as usize]
    }

    pub fn naval_lead(&self) -> bool {
        self.lead.domain == Domain::Sea && self.escort[0].is_some()
    }

    #[inline]
    pub fn step(&self, edge: Edge, embarked: bool) -> Option<TerrainStep> {
        self.checked_step(edge, embarked, true).ok()
    }

    pub fn checked_step(
        &self,
        edge: Edge,
        embarked: bool,
        pass: bool,
    ) -> Result<TerrainStep, MoveError> {
        let edge = self.group_edge(edge);
        let mut members = self.moving_members();
        let mut step = members.next().unwrap().step(edge, embarked, pass)?;
        for m in members {
            let other = m.step(edge, m.embarked_at(edge.from), pass)?;
            step.cost = step.cost.max(other.cost);
        }
        Ok(step)
    }
}
