use super::*;

// Declare a stock field once. An explicit key is needed only for aliases.
macro_rules! stock_ids {
    ($($lookup:ident: $kind:ty => $table:ident.$id:ident { $($field:ident $(= $key:literal)?),+ $(,)? })+) => {
        #[derive(Clone, Copy, Debug)]
        pub struct StockIds {
            $($(pub $field: $kind,)+)+
        }

        $(pub(super) fn $lookup(r: &Ruleset, key: &str) -> $kind {
            r.$table.iter().find(|row| row.key == key)
                .unwrap_or_else(|| panic!("missing stock {} {key}", stringify!($lookup))).$id
        })+

        impl StockIds {
            pub(super) fn resolve(r: &Ruleset) -> Self {
                Self {
                    $($($field: $lookup(r, stock_ids!(@key $field $(= $key)?)),)+)+
                }
            }
        }
    };
    (@key $field:ident) => { stringify!($field) };
    (@key $field:ident = $key:literal) => { $key };
}

stock_ids! {
    unit: UnitKind => units.kind {
        settler, builder, scout, warrior, slinger, archer, spearman, heavy_chariot, horseman,
        swordsman, catapult, knight, crossbowman, musketman, infantry, galley, caravel, trader,
        missionary, apostle, great_prophet, great_general, battering_ram, siege_tower,
        aircraft_carrier, bomber, fighter, spy, naturalist, antiair_gun, ironclad,
        military_engineer, great_admiral, great_engineer, great_writer, great_artist,
        great_musician,
    }
    belief: c6_core::BeliefId => beliefs.id {
        belief_religious_settlements = "religious_settlements",
        belief_fertility_rites = "fertility_rites",
        belief_god_of_craftsmen = "god_of_craftsmen", belief_tithe = "tithe",
        belief_choral_music = "choral_music", belief_work_ethic = "work_ethic",
    }
    district: DistrictKind => districts.kind {
        city_center, campus, holy_site, aqueduct, commercial_hub, harbor,
        government_plaza = "government", encampment, theater_square, industrial_zone,
        entertainment_complex, spaceport,
    }
    building: BuildingKind => buildings.kind {
        palace, monument, granary, water_mill, ancient_walls, medieval_walls, renaissance_walls,
        library, university, shrine, temple, market, bank, lighthouse, shipyard, barracks,
        amphitheater, workshop, factory, coal_plant = "coal_power_plant",
        oil_plant = "oil_power_plant", nuclear_plant = "nuclear_power_plant", research_lab,
        arena,
    }
    improvement: ImprovementKind => improvements.kind {
        farm, mine, quarry, pasture, camp, plantation, fishing_boats, lumber_mill, fort,
        oil_well, missile_silo, airstrip, kampung, outback_station, pairidaeza, mountain_tunnel,
        ski_resort, feitoria,
    }
    resource: ResourceKind => resources.kind {
        wheat, cattle, stone, copper, deer, iron, horses, niter, coal, oil, uranium, aluminum,
        jeans, toys, cosmetics, perfume, wine, silk, diamonds, fish,
    }
    tech: TechKind => techs.kind {
        pottery, animal_husbandry, mining, sailing, celestial_navigation, astrology, flight,
        irrigation, writing, castles, printing, archery, masonry, bronze_working, wheel,
        shipbuilding, horseback_riding, iron_working, steam_power, currency, engineering,
        mathematics, computers, chemistry, construction, machinery, stirrups, apprenticeship,
        cartography, gunpowder, rocketry,
    }
    civic: CivicKind => civics.kind {
        c_code_of_laws = "code_of_laws", c_craftsmanship = "craftsmanship",
        c_foreign_trade = "foreign_trade", c_medieval_faires = "medieval_faires",
        c_military_tradition = "military_tradition", c_state_workforce = "state_workforce",
        c_military_training = "military_training", c_diplomatic_service = "diplomatic_service",
        c_nationalism = "nationalism", c_mobilization = "mobilization", c_ideology = "ideology",
        c_defensive_tactics = "defensive_tactics", c_civil_service = "civil_service",
        c_civil_engineering = "civil_engineering", c_mercantilism = "mercantilism",
        c_early_empire = "early_empire", c_mysticism = "mysticism",
        c_games_and_recreation = "games_and_recreation",
        c_political_philosophy = "political_philosophy",
        c_drama_and_poetry = "drama_and_poetry",
    }
    policy: PolicyKind => policies.kind {
        discipline, urban_planning, god_king, agoge, colonization, conscription,
        oligarchic_legacy,
    }
    government: GovernmentKind => governments.kind {
        chiefdom, autocracy, oligarchy, classical_republic, merchant_republic, monarchy,
        communism, corporate_libertarianism, digital_democracy,
    }
    wonder: WonderKind => wonders.kind {
        stonehenge, pyramids, oracle,
    }
    promotion: PromotionKind => promotions.kind {
        battlecry, tortoise, volley, garrison,
    }
    project: ProjectKind => projects.kind {
        earth_satellite, moon_landing, mars_colony, exoplanet, lagrange_laser,
        terrestrial_laser,
    }
}

impl StockIds {
    /// The six minor leader traits favor and subsidize the same base
    /// districts. The default Harbor bonus is independent of category.
    pub fn city_state_district(&self, category: crate::CityStateCategory) -> DistrictKind {
        use crate::CityStateCategory::*;
        match category {
            Scientific => self.campus,
            Religious => self.holy_site,
            Trade => self.commercial_hub,
            Cultural => self.theater_square,
            Militaristic => self.encampment,
            Industrial => self.industrial_zone,
        }
    }
}
