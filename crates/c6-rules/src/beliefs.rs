//! Pantheons, religious tenets and their one-time and recurring effects.
use crate::*;
use c6_core::{BeliefId, Yields};

pub(super) fn populate(r: &mut Ruleset) {
    use BeliefKind::*;
    let mut add = |key: &str, name: &str, kind| {
        let id = BeliefId::new(r.beliefs.len() as u32);
        let free = match key {
            "religious_settlements" => Some("settler"),
            "fertility_rites" => Some("builder"),
            _ => None,
        };
        let free_unit = free.map(|k| r.units.iter().find(|u| u.key == k).unwrap().kind);
        let worship_building = (kind == Worship).then(|| {
            r.buildings
                .iter()
                .find(|b| b.worship && b.key == key)
                .expect("worship building")
                .kind
        });
        let modifiers = effects(r, key);
        r.beliefs.push(BeliefDef {
            id,
            key: key.into(),
            name: name.into(),
            kind,
            free_unit,
            worship_building,
            modifiers,
        });
    };
    add("religious_settlements", "Religious Settlements", Pantheon);
    add("fertility_rites", "Fertility Rites", Pantheon);
    add("god_of_craftsmen", "God of Craftsmen", Pantheon);
    add("tithe", "Tithe", Founder);
    add("choral_music", "Choral Music", Follower);
    add("work_ethic", "Work Ethic", Follower);
    add("dance_of_the_aurora", "Dance of the Aurora", Pantheon);
    add("desert_folklore", "Desert Folklore", Pantheon);
    add("sacred_path", "Sacred Path", Pantheon);
    add("river_goddess", "River Goddess", Pantheon);
    add("monument_to_the_gods", "Monument To the Gods", Pantheon);
    add("divine_spark", "Divine Spark", Pantheon);
    add(
        "lady_of_the_reeds_and_marshes",
        "Lady of the Reeds And Marshes",
        Pantheon,
    );
    add("god_of_the_sea", "God of the Sea", Pantheon);
    add("god_of_the_open_sky", "God of the Open Sky", Pantheon);
    add("goddess_of_the_hunt", "Goddess of the Hunt", Pantheon);
    add("stone_circles", "Stone Circles", Pantheon);
    add("religious_idols", "Religious Idols", Pantheon);
    add("goddess_of_festivals", "Goddess of Festivals", Pantheon);
    add("oral_tradition", "Oral Tradition", Pantheon);
    add("god_of_the_forge", "God of the Forge", Pantheon);
    add("initiation_rites", "Initiation Rites", Pantheon);
    add("god_of_healing", "God of Healing", Pantheon);
    add("god_of_war", "God of War", Pantheon);
    add("goddess_of_the_harvest", "Goddess of the Harvest", Pantheon);
    add("city_patron_goddess", "City Patron Goddess", Pantheon);
    add("earth_goddess", "Earth Goddess", Pantheon);
    add("divine_inspiration", "Divine Inspiration", Follower);
    add("feed_the_world", "Feed the World", Follower);
    add("jesuit_education", "Jesuit Education", Follower);
    add("reliquaries", "Reliquaries", Follower);
    add("religious_community", "Religious Community", Follower);
    add("zen_meditation", "Zen Meditation", Follower);
    add("warrior_monks", "Warrior Monks", Follower);
    add("cathedral", "Cathedral", Worship);
    add("gurdwara", "Gurdwara", Worship);
    add("meeting_house", "Meeting House", Worship);
    add("mosque", "Mosque", Worship);
    add("pagoda", "Pagoda", Worship);
    add("synagogue", "Synagogue", Worship);
    add("wat", "Wat", Worship);
    add("stupa", "Stupa", Worship);
    add("dar_e_mehr", "Dar E Mehr", Worship);
    add("church_property", "Church Property", Founder);
    add("lay_ministry", "Lay Ministry", Founder);
    add("papal_primacy", "Papal Primacy", Founder);
    add("pilgrimage", "Pilgrimage", Founder);
    add("stewardship", "Stewardship", Founder);
    add("world_church", "World Church", Founder);
    add(
        "cross_cultural_dialogue",
        "Cross Cultural Dialogue",
        Founder,
    );
    add("religious_unity", "Religious Unity", Founder);
    add("defender_of_faith", "Defender of Faith", Enhancer);
    add("holy_order", "Holy Order", Enhancer);
    add("itinerant_preachers", "Itinerant Preachers", Enhancer);
    add("just_war", "Crusade", Enhancer);
    add("missionary_zeal", "Missionary Zeal", Enhancer);
    add("monastic_isolation", "Monastic Isolation", Enhancer);
    add("scripture", "Scripture", Enhancer);
    add("burial_grounds", "Burial Grounds", Enhancer);
    add("religious_colonization", "Religious Colonization", Enhancer);
    add("goddess_of_fire", "Goddess of Fire", Pantheon);
    add("sacred_places", "Sacred Places", Founder);
    add("holy_waters", "Holy Waters", Enhancer);
}

fn effects(r: &Ruleset, key: &str) -> Vec<ModifierDef> {
    use Channel::*;
    use ModifierOp::*;
    use Predicate::*;
    use TargetKind::*;
    let effect = |target, channel, predicate, op| ModifierDef {
        target,
        channel,
        predicate,
        op,
    };
    let city = |ch, pred, n| effect(City, ch, pred, crate::Channel::scalar(ch, n));
    let building = |key: &str| HasBuilding(r.buildings.iter().find(|b| b.key == key).unwrap().kind);
    let improvement =
        |key: &str| Improvement(r.improvements.iter().find(|i| i.key == key).unwrap().kind);
    let plot = |pred, y| effect(Plot, YieldFlat, pred, AddYields(y));
    let year = |op| effect(Player, YieldFlat, Always, op);
    let faith = |n| Yields::whole(0, 0, 0, 0, 0, n);
    match key {
        "oral_tradition" => vec![plot(
            improvement("plantation"),
            Yields::whole(0, 0, 0, 0, 1, 0),
        )],
        "earth_goddess" => vec![plot(AppealAtLeast(4), faith(1))],
        "initiation_rites" => vec![
            ModifierDef::grant(crate::Grant::CampFaith(50), Always),
            ModifierDef::grant(crate::Grant::Heal(crate::CombatTrigger::Camp, 100), Always),
        ],
        "god_of_healing" => vec![effect(Unit, Healing, NearHolySite(1), Add(30))],
        "god_of_war" => vec![ModifierDef::grant(
            crate::Grant::KillYield {
                yield_kind: crate::RewardYield::Faith,
                percent: 50,
                earlier_era_only: false,
            },
            NearHolySite(8),
        )],
        "goddess_of_the_harvest" => vec![effect(Player, HarvestFaith, Always, AddPercent(100))],
        "divine_spark" => vec![effect(
            Player,
            GreatPersonPointsFlat,
            Any(vec![
                GpClass(GreatPersonClass::Prophet),
                All(vec![
                    GpClass(GreatPersonClass::Scientist),
                    building("library"),
                ]),
                All(vec![
                    GpClass(GreatPersonClass::Writer),
                    building("amphitheater"),
                ]),
            ]),
            Add(1),
        )],
        "missionary_zeal" => vec![crate::ModifierDef::flag(
            crate::RuleFlag::MissionaryTerrain,
            ReligiousUnit,
        )],
        "monastic_isolation" => vec![crate::ModifierDef::flag(
            crate::RuleFlag::MonasticIsolation,
            Always,
        )],
        // The source is the Holy Site's majority religion, not the patient's.
        "holy_waters" => vec![city(Healing, Always, 10)],
        "religious_community" => [
            None,
            Some(building("shrine")),
            Some(building("temple")),
            Some(HasWorshipBuilding),
        ]
        .into_iter()
        .map(|p| {
            effect(
                City,
                TradeSent,
                All(vec![
                    InternationalRoute,
                    p.unwrap_or_else(|| {
                        HasDistrict(
                            r.districts
                                .iter()
                                .find(|d| d.role == crate::DistrictRole::HolySite)
                                .unwrap()
                                .kind,
                        )
                    }),
                ]),
                AddYields(Yields::whole(0, 0, 2, 0, 0, 0)),
            )
        })
        .collect(),
        "jesuit_education" => vec![crate::ModifierDef::flag(
            crate::RuleFlag::JesuitEducation,
            Always,
        )],
        "warrior_monks" => vec![
            crate::ModifierDef::flag(
                crate::RuleFlag::FaithUnit,
                All(vec![
                    UnitType(
                        r.units
                            .iter()
                            .find(|u| u.key == "warrior_monk")
                            .unwrap()
                            .kind,
                    ),
                    building("temple"),
                ]),
            ),
            crate::ModifierDef::flag(crate::RuleFlag::HolySiteBomb, Always),
        ],
        "burial_grounds" => vec![crate::ModifierDef::flag(
            crate::RuleFlag::HolySiteBomb,
            Always,
        )],
        "religious_colonization" => vec![crate::ModifierDef::flag(
            crate::RuleFlag::ConvertNewCities,
            Always,
        )],
        "papal_primacy" => vec![effect(Player, EnvoyPressure, Always, Add(200))],
        "religious_unity" => vec![effect(Player, ConversionEnvoys, Always, Add(1))],
        "reliquaries" => vec![city(RelicPercent, Always, 200)],
        "lay_ministry" => vec![
            year(PerReligion(
                crate::ReligionMetric::District(crate::DistrictRole::HolySite),
                faith(1),
            )),
            year(PerReligion(
                crate::ReligionMetric::District(crate::DistrictRole::TheaterSquare),
                Yields::whole(0, 0, 0, 0, 1, 0),
            )),
        ],
        "stewardship" => vec![
            year(PerReligion(
                crate::ReligionMetric::District(crate::DistrictRole::Campus),
                Yields::whole(0, 0, 0, 1, 0, 0),
            )),
            year(PerReligion(
                crate::ReligionMetric::District(crate::DistrictRole::CommercialHub),
                Yields::whole(0, 0, 1, 0, 0, 0),
            )),
        ],
        "sacred_places" => vec![year(PerReligion(
            crate::ReligionMetric::WonderCities,
            Yields::whole(0, 0, 2, 2, 2, 2),
        ))],
        "religious_settlements" => vec![city(BorderGrowthPercent, Always, 15)],
        "fertility_rites" => vec![city(GrowthPercent, Always, 10)],
        "god_of_craftsmen" => vec![plot(
            ImprovedResource(ResourceClass::Strategic),
            Yields::whole(0, 1, 0, 0, 0, 1),
        )],
        "dance_of_the_aurora" => vec![effect(
            Plot,
            HolySiteAdjacency,
            Terrain(crate::Terrain::Tundra),
            Add(1),
        )],
        "desert_folklore" => vec![effect(
            Plot,
            HolySiteAdjacency,
            Terrain(crate::Terrain::Desert),
            Add(1),
        )],
        "sacred_path" => vec![effect(
            Plot,
            HolySiteAdjacency,
            Feature(crate::Feature::Rainforest),
            Add(1),
        )],
        "river_goddess" => vec![
            city(Amenities, RiverHolySite, 2),
            city(Housing, RiverHolySite, 2),
        ],
        "monument_to_the_gods" => vec![city(
            WonderProductionPercent,
            WonderEraAtMost(Era::Classical),
            15,
        )],
        "lady_of_the_reeds_and_marshes" => vec![plot(
            Any(vec![
                Feature(crate::Feature::Marsh),
                Feature(crate::Feature::Oasis),
                All(vec![
                    Terrain(crate::Terrain::Desert),
                    Feature(crate::Feature::Floodplains),
                ]),
            ]),
            Yields::whole(0, 2, 0, 0, 0, 0),
        )],
        "god_of_the_sea" => vec![plot(
            improvement("fishing_boats"),
            Yields::whole(0, 1, 0, 0, 0, 0),
        )],
        "god_of_the_open_sky" => vec![plot(
            improvement("pasture"),
            Yields::whole(0, 0, 0, 0, 1, 0),
        )],
        "goddess_of_the_hunt" => vec![plot(improvement("camp"), Yields::whole(1, 1, 0, 0, 0, 0))],
        "stone_circles" => vec![plot(improvement("quarry"), faith(2))],
        "religious_idols" => vec![plot(
            All(vec![
                improvement("mine"),
                Any(vec![
                    ImprovedResource(ResourceClass::Bonus),
                    ImprovedResource(ResourceClass::Luxury),
                ]),
            ]),
            faith(2),
        )],
        "goddess_of_festivals" => vec![plot(
            improvement("plantation"),
            Yields::whole(0, 0, 0, 0, 1, 0),
        )],
        "god_of_the_forge" => vec![city(
            UnitProductionPercent,
            All(vec![UnitEraAtMost(Era::Classical), MilitaryUnit]),
            25,
        )],
        "city_patron_goddess" => vec![city(DistrictProductionPercent, NoSpecialtyDistrict, 25)],
        "goddess_of_fire" => vec![plot(
            Any(vec![
                Feature(crate::Feature::VolcanicSoil),
                Feature(crate::Feature::GeothermalFissure),
            ]),
            faith(2),
        )],
        "tithe" => vec![year(PerReligion(
            crate::ReligionMetric::Cities,
            Yields::whole(0, 0, 3, 0, 0, 0),
        ))],
        "church_property" => vec![year(PerReligion(
            crate::ReligionMetric::Cities,
            Yields::whole(0, 0, 2, 0, 0, 0),
        ))],
        "pilgrimage" => vec![year(PerReligion(crate::ReligionMetric::Cities, faith(2)))],
        "world_church" => vec![year(PerReligion(
            crate::ReligionMetric::FollowersPer(4),
            Yields::whole(0, 0, 0, 0, 1, 0),
        ))],
        "cross_cultural_dialogue" => vec![year(PerReligion(
            crate::ReligionMetric::FollowersPer(4),
            Yields::whole(0, 0, 0, 1, 0, 0),
        ))],
        "zen_meditation" => vec![city(Amenities, SpecialtyDistricts(2), 1)],
        "divine_inspiration" => vec![effect(City, YieldFlat, Always, PerWonder(faith(4)))],
        "work_ethic" => vec![city(HolySiteProductionPercent, Always, 100)],
        "choral_music" => vec![
            effect(
                City,
                YieldFlat,
                building("shrine"),
                AddYields(Yields::whole(0, 0, 0, 0, 2, 0)),
            ),
            effect(
                City,
                YieldFlat,
                building("temple"),
                AddYields(Yields::whole(0, 0, 0, 0, 4, 0)),
            ),
        ],
        "feed_the_world" => ["shrine", "temple"]
            .into_iter()
            .flat_map(|b| {
                [
                    effect(
                        City,
                        YieldFlat,
                        building(b),
                        AddYields(Yields::whole(3, 0, 0, 0, 0, 0)),
                    ),
                    city(Housing, building(b), 2),
                ]
            })
            .collect(),
        "holy_order" => vec![effect(
            Player,
            FaithPurchaseDiscount,
            Any(["apostle", "missionary"]
                .into_iter()
                .map(|key| UnitType(r.units.iter().find(|u| u.key == key).unwrap().kind))
                .collect()),
            AddPercent(30),
        )],
        "itinerant_preachers" => vec![effect(Player, PressureRange, Always, Add(3))],
        "scripture" => {
            let printing = r
                .techs
                .iter()
                .find(|t| t.key == "printing")
                .expect("Printing")
                .kind;
            vec![
                effect(Player, PressurePercent, Always, AddPercent(25)),
                effect(Player, PressurePercent, HasTech(printing), AddPercent(25)),
            ]
        }
        "defender_of_faith" => vec![effect(
            Combat,
            CombatStrength,
            FollowsFoundedReligion,
            Add(5),
        )],
        "just_war" => vec![effect(
            Combat,
            CombatStrength,
            ForeignCityFollowingReligion,
            Add(10),
        )],
        _ => Vec::new(),
    }
}
