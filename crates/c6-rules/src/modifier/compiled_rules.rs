//! Immutable ruleset and indexes shared by simulation and read-only views.
use super::*;

/// Immutable compiled ruleset shared via `Arc<CompiledRules>` across simulation instances.
#[derive(Clone, Debug)]
pub struct CompiledRules {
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
    pub embark_speed_techs: c6_core::BitMask128,
    pub ocean_tech: Option<TechKind>,
    pub great_people_units: [Option<UnitKind>; crate::GreatPersonClass::COUNT],
    pub urban_defenses: Option<(TechKind, i16)>,
    pub border_civic: Option<CivicKind>,
    pub flanking_civic: Option<CivicKind>,
}

impl CompiledRules {
    pub fn new(rules: Ruleset) -> Self {
        Self::try_new(rules).expect("invalid modifier in ruleset")
    }

    pub fn try_new(rules: Ruleset) -> Result<Self, (ModifierSource, Channel, ModifierOp)> {
        let modifiers = CompiledModifiers::try_compile(&rules)?;
        let mut embark_speed_techs = c6_core::BitMask128::EMPTY;
        for t in &rules.techs {
            if t.boosts_embarked_movement {
                embark_speed_techs.insert(t.kind.index());
            }
        }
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
            .districts
            .iter()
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
            unlocks: crate::UnlockIndex::compile(&rules),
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
            embark_speed_techs,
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
