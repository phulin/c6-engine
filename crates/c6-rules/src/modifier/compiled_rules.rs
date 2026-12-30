//! Immutable ruleset and indexes shared by simulation and read-only views.
use super::*;
use c6_core::{BitMask64, ImprovementKind, ResourceKind};

/// Only exclude impossible sites. Civic gates, visibility, adjacency and
/// ownership are checked for the actual order, including projected clearing.
#[derive(Clone, Debug, Default)]
struct ImprovementMasks {
    clear: [[BitMask64; Terrain::COUNT]; 2],
    features: [BitMask64; Feature::COUNT],
    enterprises: BitMask64,
    builders: BitMask64,
}

impl ImprovementMasks {
    fn compile(r: &Ruleset) -> Self {
        const { assert!(ImprovementKind::ALL.len() <= 64) }
        let mut masks = Self::default();
        for d in r.available_improvements() {
            let i = d.kind.index();
            if !d.engineer_only
                && !d.adjacent_build
                && d.exclusive_builder.is_none_or(|u| u == UnitKind::Builder)
            {
                masks.builders.insert(i);
            }
            if r.industry
                .as_ref()
                .is_some_and(|mode| mode.enterprise(d.kind))
            {
                masks.enterprises.insert(i);
            }
            if d.requires_resource {
                continue;
            }
            for &(feature, _) in &d.valid_features {
                masks.features[feature as usize].insert(i);
            }
            for t in 0..Terrain::COUNT {
                if d.allowed_terrains & (1 << t) == 0 {
                    continue;
                }
                if !d.requires_hills {
                    masks.clear[0][t].insert(i);
                }
                if d.clear_site_hills.is_none_or(|h| h & (1 << t) != 0) {
                    masks.clear[1][t].insert(i);
                }
            }
        }
        masks
    }
}

#[derive(Clone, Debug)]
pub struct CompiledRules {
    improvement_masks: ImprovementMasks,
    pub unlocks: crate::UnlockIndex,
    pub rules: Ruleset,
    pub clans: crate::barbarians::ClanRules,
    pub tribe_roster: crate::barbarians::TribeRoster,
    pub barbarian_research: crate::barbarians::ResearchSharing,
    pub modifiers: CompiledModifiers,
    /// Generic production candidates in catalog order. Unique units come from player unlocks.
    pub trainable_units: Vec<UnitKind>,
    /// XP2 resource definition order, including non-map luxury grants.
    pub resource_order: Vec<c6_core::ResourceKind>,
    /// Travel routes in definition order for the weighted police draw.
    pub spy_routes: Vec<DistrictKind>,
    pub embark_tech: Option<TechKind>,
    pub trader_embark_tech: Option<TechKind>,
    pub ocean_tech: Option<TechKind>,
    pub great_people_units: [Option<UnitKind>; crate::GreatPersonClass::COUNT],
    pub urban_defenses: Option<(TechKind, i16)>,
    pub border_civic: Option<CivicKind>,
    pub flanking_civic: Option<CivicKind>,
}

impl CompiledRules {
    pub fn builder_improvements(&self) -> BitMask64 {
        self.improvement_masks.builders
    }

    pub fn improvement_candidates(
        &self,
        terrain: Terrain,
        hills: bool,
        feature: Feature,
        visible_resource: Option<ResourceKind>,
    ) -> BitMask64 {
        let m = &self.improvement_masks;
        // A revealed resource overrides ordinary terrain and feature rules.
        // Industries and Corporations have their own deposit checks.
        let mut candidates = m.enterprises;
        if let Some(resource) = visible_resource {
            let kind = self.resource(resource).improvement_on(terrain);
            if self.content.improvement_enabled(kind) {
                candidates.insert(kind.index());
            }
        } else if matches!(feature, Feature::None | Feature::Lake) {
            candidates.0 |= m.clear[hills as usize][terrain as usize].0;
        } else {
            candidates.0 |= m.features[feature as usize].0;
        }
        candidates
    }

    pub fn new(rules: Ruleset) -> Self {
        Self::try_new(rules).expect("invalid modifier in ruleset")
    }

    pub fn try_new(rules: Ruleset) -> Result<Self, (ModifierSource, Channel, ModifierOp)> {
        let modifiers = CompiledModifiers::try_compile(&rules)?;
        let embark_tech = rules.techs.iter().find(|t| t.allows_embark).map(|t| t.kind);
        let ocean_tech = rules.techs.iter().find(|t| t.allows_ocean).map(|t| t.kind);
        let flanking_civic = rules
            .civics
            .iter()
            .find(|c| c.unlocks_flanking)
            .map(|c| c.kind);
        let trainable_units = rules
            .units
            .iter()
            .filter(|d| d.trainable() && !d.flags.unique)
            .map(|d| d.kind)
            .collect();
        let mut spy_routes: Vec<_> = rules
            .available_districts()
            .filter(|d| d.spy_travel_turns.is_some_and(|n| n > 0))
            .map(|d| d.kind)
            .collect();
        spy_routes.sort_by_key(|k| {
            use crate::DistrictRole::*;
            let d = rules.district(*k);
            (
                d.replaces.is_some(),
                match d.role {
                    Center => 0,
                    Harbor => 1,
                    Aerodrome => 2,
                    CommercialHub => 3,
                    _ => 4,
                },
            )
        });
        Ok(Self {
            improvement_masks: ImprovementMasks::compile(&rules),
            unlocks: crate::UnlockIndex::compile(&rules, &modifiers.entries),
            urban_defenses: rules
                .techs
                .iter()
                .find(|t| t.urban_defenses > 0)
                .map(|t| (t.kind, t.urban_defenses)),
            border_civic: rules
                .civics
                .iter()
                .find(|c| c.enforces_borders)
                .map(|c| c.kind),
            great_people_units: crate::GreatPersonClass::ALL.map(|c| c.unit(&rules)),
            resource_order: crate::resources::definition_order(&rules),
            spy_routes,
            trainable_units,
            trader_embark_tech: rules
                .units
                .iter()
                .find(|u| u.flags.is_trader)
                .and_then(|u| u.early_embark),
            clans: crate::barbarians::ClanRules::compile(&rules),
            tribe_roster: crate::barbarians::TribeRoster::compile(&rules),
            barbarian_research: crate::barbarians::ResearchSharing::compile(&rules),
            rules,
            modifiers,
            embark_tech,
            ocean_tech,
            flanking_civic,
        })
    }
}

impl std::ops::Deref for CompiledRules {
    type Target = Ruleset;
    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.rules
    }
}
