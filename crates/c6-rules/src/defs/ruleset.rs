use super::*;

/// Rules differences between installed Gathering Storm content packs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Content {
    /// The Monopolies and Corporations game mode is opt-in even with every pack installed.
    pub monopolies: bool,
    pub vikings: bool,
    pub australia: bool,
    pub khmer_indonesia: bool,
    pub rise_and_fall: bool,
    pub ethiopia: bool,
    pub maya_gran_colombia: bool,
    /// Enables the additional Great People in the Babylon pack.
    pub babylon: bool,
    /// Enables the Preserve, Grove and Sanctuary from the Vietnam and Kublai Khan pack.
    pub vietnam_kublai_khan: bool,
    pub teddy_personas: bool,
    pub leader_pass: bool,
}

impl Default for Content {
    fn default() -> Self {
        Self::INSTALLED
    }
}

impl Content {
    pub fn natural_wonder_enabled(self, kind: c6_core::NaturalWonderKind) -> bool {
        use c6_core::NaturalWonderKind::*;
        match kind {
            Eyjafjallajokull | Lysefjord | GiantsCauseway => self.vikings,
            Uluru => self.australia,
            HaLongBay => self.khmer_indonesia,
            Matterhorn | DelicateArch | EyeOfTheSahara | LakeRetba | MountRoraima
            | UbsunurHollow | ZhangyeDanxia => self.rise_and_fall,
            BermudaTriangle | FountainOfYouth | Paititi => self.maya_gran_colombia,
            _ => kind.is_some(),
        }
    }

    pub fn district_enabled(self, kind: DistrictKind) -> bool {
        match kind {
            DistrictKind::DiplomaticQuarter => self.ethiopia,
            DistrictKind::Preserve => self.vietnam_kublai_khan,
            DistrictKind::Observatory => self.maya_gran_colombia,
            _ => kind.is_some(),
        }
    }

    pub fn building_enabled(self, kind: BuildingKind) -> bool {
        match kind {
            BuildingKind::Consulate | BuildingKind::Chancery => self.ethiopia,
            BuildingKind::Grove | BuildingKind::Sanctuary => self.vietnam_kublai_khan,
            _ => kind.is_some(),
        }
    }

    pub fn improvement_enabled(self, kind: ImprovementKind) -> bool {
        match kind {
            ImprovementKind::RockHewnChurch => self.ethiopia,
            ImprovementKind::Industry | ImprovementKind::Corporation => self.monopolies,
            _ => kind.is_some(),
        }
    }

    pub fn project_enabled(self, kind: ProjectKind) -> bool {
        match kind {
            ProjectKind::CreateCorporationProductHoney => {
                self.monopolies && self.maya_gran_colombia
            }
            ProjectKind::NONE => false,
            _ if (ProjectKind::CreateCorporationProductCitrus
                ..=ProjectKind::CreateCorporationProductTurtles)
                .contains(&kind) =>
            {
                self.monopolies
            }
            _ => true,
        }
    }

    /// All supported expansions and packs, with optional game modes off.
    pub const INSTALLED: Self = Self {
        vikings: true,
        australia: true,
        khmer_indonesia: true,
        rise_and_fall: true,
        ethiopia: true,
        monopolies: false,
        maya_gran_colombia: true,
        babylon: true,
        vietnam_kublai_khan: true,
        teddy_personas: true,
        leader_pass: true,
    };

    /// Disable all optional pack flags. Gathering Storm rules still apply.
    pub const NO_EXTRA_PACKS: Self = Self {
        vikings: false,
        australia: false,
        khmer_indonesia: false,
        rise_and_fall: false,
        ethiopia: false,
        monopolies: false,
        maya_gran_colombia: false,
        babylon: false,
        vietnam_kublai_khan: false,
        teddy_personas: false,
        leader_pass: false,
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
    pub fn available_improvements(&self) -> impl DoubleEndedIterator<Item = &ImprovementDef> {
        self.improvements
            .iter()
            .filter(|row| self.content.improvement_enabled(row.kind))
    }

    pub fn available_projects(&self) -> impl DoubleEndedIterator<Item = &ProjectDef> {
        self.projects
            .iter()
            .filter(|row| self.content.project_enabled(row.kind))
    }

    pub fn available_buildings(&self) -> impl DoubleEndedIterator<Item = &BuildingDef> {
        self.buildings
            .iter()
            .filter(|row| self.content.building_enabled(row.kind))
    }

    pub fn available_districts(&self) -> impl DoubleEndedIterator<Item = &DistrictDef> {
        self.districts
            .iter()
            .filter(|row| self.content.district_enabled(row.kind))
    }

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

impl Ruleset {
    /// Resolve a Gathering Storm historic moment's belief index. The stock
    /// keys here are independent of simulator IDs, including in custom rules.
    pub fn belief_by_collection_index(&self, index: u16) -> Option<c6_core::BeliefId> {
        const KEYS: [&str; 59] = [
            "dance_of_the_aurora",
            "desert_folklore",
            "sacred_path",
            "river_goddess",
            "monument_to_the_gods",
            "divine_spark",
            "lady_of_the_reeds_and_marshes",
            "god_of_the_sea",
            "god_of_the_open_sky",
            "goddess_of_the_hunt",
            "stone_circles",
            "religious_idols",
            "god_of_craftsmen",
            "goddess_of_festivals",
            "god_of_the_forge",
            "initiation_rites",
            "god_of_healing",
            "god_of_war",
            "fertility_rites",
            "religious_settlements",
            "city_patron_goddess",
            "earth_goddess",
            "divine_inspiration",
            "feed_the_world",
            "jesuit_education",
            "reliquaries",
            "religious_community",
            "work_ethic",
            "zen_meditation",
            "choral_music",
            "warrior_monks",
            "cathedral",
            "gurdwara",
            "meeting_house",
            "mosque",
            "pagoda",
            "synagogue",
            "wat",
            "stupa",
            "dar_e_mehr",
            "lay_ministry",
            "papal_primacy",
            "pilgrimage",
            "stewardship",
            "tithe",
            "world_church",
            "cross_cultural_dialogue",
            "religious_unity",
            "defender_of_faith",
            "holy_order",
            "itinerant_preachers",
            "just_war",
            "missionary_zeal",
            "monastic_isolation",
            "scripture",
            "religious_colonization",
            "goddess_of_fire",
            "sacred_places",
            "holy_waters",
        ];
        let key = *KEYS.get(usize::from(index))?;
        self.beliefs.iter().find(|b| b.key == key).map(|b| b.id)
    }
}
