use super::*;

/// Rules differences between installed Gathering Storm content packs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    /// The Monopolies and Corporations game mode is opt-in even with every pack installed.
    #[serde(default)]
    pub monopolies: bool,
    pub ethiopia: bool,
    pub maya_gran_colombia: bool,
}

impl Content {
    pub const INSTALLED: Self = Self {
        ethiopia: true,
        monopolies: false,
        maya_gran_colombia: true,
    };
}

/// The complete immutable ruleset. All tables are dense `Vec`s indexed by `*Kind::index()`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ruleset {
    #[serde(default)]
    pub starts: Vec<crate::opening::StartRows>,
    #[serde(default)]
    pub content: Content,
    #[serde(default)]
    pub suzerainty_wonder: Option<WonderKind>,
    #[serde(default)]
    pub boosts: Option<crate::boosts::Boosts>,
    #[serde(default)]
    pub villages: Option<crate::villages::Villages>,
    #[serde(default)]
    pub archaeology: Option<crate::archaeology::Archaeology>,
    #[serde(default)]
    pub camp_inspiration: Option<CivicKind>,
    #[serde(default)]
    pub leaders: Vec<crate::LeaderDef>,
    #[serde(default)]
    pub natural_wonders: Vec<NaturalWonderDef>,
    #[serde(default)]
    pub global_modifiers: Vec<ModifierDef>,
    pub feature_removal: Vec<(Feature, HarvestDef)>,
    #[serde(default)]
    pub forest_planting: Option<c6_core::CivicKind>,
    pub name: String,
    pub boost_percent: i32,
    pub units: Vec<UnitDef>,
    pub districts: Vec<DistrictDef>,
    pub buildings: Vec<BuildingDef>,
    #[serde(default)]
    pub industry: Option<IndustryRules>,
    pub improvements: Vec<ImprovementDef>,
    pub resources: Vec<ResourceDef>,
    #[serde(default)]
    pub distribution: Vec<crate::resources::Distribution>,
    pub techs: Vec<TechDef>,
    pub civics: Vec<CivicDef>,
    pub policies: Vec<PolicyDef>,
    pub governments: Vec<GovernmentDef>,
    pub wonders: Vec<WonderDef>,
    pub promotions: Vec<PromotionDef>,
    pub projects: Vec<ProjectDef>,
    pub beliefs: Vec<BeliefDef>,
}

impl Ruleset {
    #[inline]
    pub fn unit(&self, kind: UnitKind) -> &UnitDef {
        &self.units[kind.index()]
    }

    #[inline]
    pub fn district(&self, kind: DistrictKind) -> &DistrictDef {
        &self.districts[kind.index()]
    }

    #[inline]
    pub fn building(&self, kind: BuildingKind) -> &BuildingDef {
        &self.buildings[kind.index()]
    }

    #[inline]
    pub fn improvement(&self, kind: ImprovementKind) -> &ImprovementDef {
        &self.improvements[kind.index()]
    }

    #[inline]
    pub fn resource(&self, kind: ResourceKind) -> &ResourceDef {
        &self.resources[kind.index()]
    }

    #[inline]
    pub fn tech(&self, kind: TechKind) -> &TechDef {
        &self.techs[kind.index()]
    }

    #[inline]
    pub fn civic(&self, kind: CivicKind) -> &CivicDef {
        &self.civics[kind.index()]
    }

    #[inline]
    pub fn policy(&self, kind: PolicyKind) -> &PolicyDef {
        &self.policies[kind.index()]
    }

    #[inline]
    pub fn government(&self, kind: GovernmentKind) -> &GovernmentDef {
        &self.governments[kind.index()]
    }

    #[inline]
    pub fn wonder(&self, kind: WonderKind) -> &WonderDef {
        &self.wonders[kind.index()]
    }

    #[inline]
    pub fn promotion(&self, kind: PromotionKind) -> &PromotionDef {
        &self.promotions[kind.index()]
    }

    #[inline]
    pub fn project(&self, kind: ProjectKind) -> &ProjectDef {
        &self.projects[kind.index()]
    }

    #[inline]
    pub fn belief(&self, id: c6_core::BeliefId) -> &BeliefDef {
        &self.beliefs[id.index()]
    }
}
