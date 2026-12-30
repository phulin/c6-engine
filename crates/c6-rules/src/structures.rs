//! Stable district, building and wonder definitions. Resolve names only here.
use crate::*;
use c6_core::{BuildingKind, DistrictKind, WonderKind, Yields};

// The XP2 definition collection interleaves buildings and wonders.
// Catalog IDs remain stable across additions to the installed content.
fn building_index(key: &str) -> u16 {
    // Database row numbers start at one. XP2 moments store zero-based slots.
    let row: u16 = match key {
        "monument" => 1,
        "palace" => 2,
        "barracks" => 3,
        "granary" => 4,
        "library" => 5,
        "shrine" => 6,
        "ancient_walls" => 7,
        "water_mill" => 8,
        "arena" => 9,
        "lighthouse" => 10,
        "market" => 11,
        "stable" => 12,
        "temple" => 13,
        "stave_church" => 14,
        "amphitheater" => 15,
        "medieval_walls" => 16,
        "university" => 17,
        "madrasa" => 18,
        "workshop" => 19,
        "armory" => 20,
        "shipyard" => 21,
        "bank" => 22,
        "renaissance_walls" => 23,
        "museum_art" => 24,
        "museum_artifact" => 25,
        "factory" => 26,
        "electronics_factory" => 27,
        "stock_exchange" => 28,
        "military_academy" => 29,
        "sewer" => 30,
        "zoo" => 31,
        "hangar" => 32,
        "seaport" => 33,
        "nuclear_power_plant" => 34,
        "broadcast_center" => 35,
        "film_studio" => 36,
        "research_lab" => 37,
        "airport" => 38,
        "stadium" => 39,
        "cathedral" => 40,
        "gurdwara" => 41,
        "meeting_house" => 42,
        "mosque" => 43,
        "pagoda" => 44,
        "synagogue" => 45,
        "wat" => 46,
        "stupa" => 47,
        "dar_e_mehr" => 48,
        "stonehenge" => 49,
        "hanging_gardens" => 50,
        "pyramids" => 51,
        "oracle" => 52,
        "great_lighthouse" => 53,
        "colossus" => 54,
        "petra" => 55,
        "colosseum" => 56,
        "great_library" => 57,
        "mahabodhi_temple" => 58,
        "terracotta_army" => 59,
        "hagia_sophia" => 60,
        "alhambra" => 61,
        "chichen_itza" => 62,
        "mont_st_michel" => 63,
        "venetian_arsenal" => 64,
        "great_zimbabwe" => 65,
        "forbidden_city" => 66,
        "potala_palace" => 67,
        "ruhr_valley" => 68,
        "bolshoi_theatre" => 69,
        "oxford_university" => 70,
        "big_ben" => 71,
        "hermitage" => 72,
        "eiffel_tower" => 73,
        "broadway" => 74,
        "cristo_redentor" => 75,
        "estadio_do_maracana" => 76,
        "sydney_opera_house" => 77,
        "tlachtli" => 81,
        "huey_teocalli" => 82,
        "prasat" => 83,
        "angkor_wat" => 84,
        "sukiennice" => 85,
        "jebel_barkal" => 86,
        "basilikoi_paides" => 87,
        "apadana" => 88,
        "halicarnassus_mausoleum" => 89,
        "ordu" => 90,
        "tsikhe" => 91,
        "temple_artemis" => 92,
        "kilwa_kisiwani" => 93,
        "kotoku_in" => 94,
        "casa_de_contratacion" => 95,
        "st_basils_cathedral" => 96,
        "taj_mahal" => 97,
        "statue_liberty" => 98,
        "amundsen_scott_research_station" => 99,
        "ferris_wheel" => 100,
        "aquarium" => 101,
        "aquatics_center" => 102,
        "gov_tall" => 103,
        "gov_wide" => 104,
        "gov_conquest" => 105,
        "gov_citystates" => 106,
        "gov_spies" => 107,
        "gov_faith" => 108,
        "gov_military" => 109,
        "gov_culture" => 110,
        "gov_science" => 111,
        "food_market" => 112,
        "shopping_mall" => 113,
        "flood_barrier" => 114,
        "hydroelectric_dam" => 115,
        "coal_power_plant" => 116,
        "oil_power_plant" => 117,
        "grand_bazaar" => 118,
        "marae" => 119,
        "queens_bibliotheque" => 120,
        "thermal_bath" => 121,
        "great_bath" => 122,
        "machu_picchu" => 123,
        "meenakshi_temple" => 124,
        "university_sankore" => 125,
        "orszaghaz" => 126,
        "panama_canal" => 127,
        "golden_gate_bridge" => 128,
        "statue_of_zeus" => 129,
        "biosphere" => 130,
        "grove" => 131,
        "sanctuary" => 132,
        "consulate" => 133,
        "chancery" => 134,
        "palgum" => 135,
        "navigation_school" => 136,
        "etemenanki" => 137,
        "torre_de_belem" => 138,
        _ => return u16::MAX,
    };
    row - 1
}

fn specialist(key: &str, worship: bool) -> (u8, Yields) {
    // Stock XP2 slots are provided by buildings, not specialty districts.
    let bonus = match key {
        "military_academy" | "coal_power_plant" | "oil_power_plant" | "nuclear_power_plant" => {
            Yields::whole(0, 1, 0, 0, 0, 0)
        }
        "stock_exchange" => Yields::whole(0, 0, 2, 0, 0, 0),
        "seaport" => Yields::whole(1, 0, 0, 0, 0, 0),
        "broadcast_center" | "film_studio" => Yields::whole(0, 0, 0, 0, 1, 0),
        "research_lab" => Yields::whole(0, 0, 0, 1, 0, 0),
        _ if worship => Yields::whole(0, 0, 0, 0, 0, 1),
        "barracks"
        | "basilikoi_paides"
        | "stable"
        | "ordu"
        | "armory"
        | "library"
        | "university"
        | "madrasa"
        | "navigation_school"
        | "shrine"
        | "temple"
        | "stave_church"
        | "prasat"
        | "lighthouse"
        | "shipyard"
        | "market"
        | "sukiennice"
        | "bank"
        | "grand_bazaar"
        | "amphitheater"
        | "marae"
        | "museum_art"
        | "museum_artifact"
        | "workshop"
        | "factory"
        | "electronics_factory" => Yields::ZERO,
        _ => return (0, Yields::ZERO),
    };
    (1, bonus)
}

fn building_points(key: &str) -> Vec<(GreatPersonClass, u8)> {
    use GreatPersonClass::*;
    match key {
        "barracks" | "basilikoi_paides" | "stable" | "ordu" | "armory" | "military_academy"
        | "tlachtli" => {
            vec![(General, 1)]
        }
        "lighthouse" | "shipyard" | "seaport" => vec![(Admiral, 1)],
        "market" | "sukiennice" | "bank" | "grand_bazaar" | "stock_exchange" => vec![(Merchant, 1)],
        "navigation_school" => vec![(Admiral, 1), (Scientist, 1)],
        "library" | "university" | "madrasa" | "research_lab" => vec![(Scientist, 1)],
        "shrine" | "temple" | "stave_church" | "prasat" => vec![(Prophet, 1)],
        "workshop"
        | "factory"
        | "electronics_factory"
        | "coal_power_plant"
        | "oil_power_plant"
        | "nuclear_power_plant" => vec![(Engineer, 1)],
        "amphitheater" => vec![(Writer, 1)],
        "museum_art" | "museum_artifact" => vec![(Writer, 1), (Artist, 2)],
        "broadcast_center" | "film_studio" => vec![(Artist, 1), (Musician, 2)],
        "queens_bibliotheque" => vec![(Artist, 2), (Writer, 2), (Musician, 2)],
        _ => Vec::new(),
    }
}

enum Unlock {
    Start,
    Tech(&'static str),
    Civic(&'static str),
}

fn links(b: &mut BuildingDef, requires: &[BuildingKind], excludes: &[BuildingKind]) {
    b.prereq_building = requires.first().copied();
    b.alternative_prereqs
        .extend(requires.iter().skip(1).copied());
    b.excludes.extend_from_slice(excludes);
}

#[rustfmt::skip]
pub(crate) fn install(r: &mut Ruleset) {
    use Unlock::*;
    let unlock = |value| match value {
        Start => (None,None,Era::Ancient),
        Tech(key) => {
            let def = r.techs.iter().find(|t|t.key == key).expect("structure tech");
            (Some(def.kind),None,def.era)
        }
        Civic(key) => {
            let def = r.civics.iter().find(|c|c.key == key).expect("structure civic");
            (None,Some(def.kind),def.era)
        }
    };
    let flight = r.techs.iter().find(|t|t.key=="flight").unwrap().kind;
    let mut district = |key:&str,name:&str,req,role,plunder: PlunderKind,specialty,defensible,coastal_only,unique,
                        cost,maintenance,housing,citizen_yields,trade_domestic_yields,trade_intl_yields,gp_class:Option<GreatPersonClass>| {
        use GreatPersonClass as G;
        let person_points=match key {
            "theater_square"|"acropolis"=>vec![(G::Writer,1),(G::Artist,1),(G::Musician,1)],
            "lavra"=>vec![(G::Prophet,2)],
            "royal_navy_dockyard"=>vec![(G::Admiral,2)],
            "hansa"=>vec![(G::Engineer,1)],
            "ikanda"=>vec![(G::General,1)],
            "seowon"=>vec![(G::Scientist,1)],
            "cothon"=>vec![(G::Admiral,1)],
            "suguba"=>vec![(G::Merchant,1)],
            _=>gp_class.into_iter().map(|g|(g,1)).collect(),
        };
        let (prereq_tech,prereq_civic,_) = unlock(req);
        let pricing = match role {
            DistrictRole::Preserve => crate::DistrictCost::Progress,
            DistrictRole::Spaceport | DistrictRole::Center => crate::DistrictCost::Fixed,
            DistrictRole::Government | DistrictRole::DiplomaticQuarter => crate::DistrictCost::UnderAverage(25),
            _ if specialty || key=="thanh" => crate::DistrictCost::UnderAverage(40),
            _ if cost > 0 => crate::DistrictCost::Progress,
            _ => crate::DistrictCost::Fixed,
        };
        r.districts.push(DistrictDef {
            // Expansion2_Districts reduces the Aerodrome from four to two.
            air_slots: match role {
                DistrictRole::Center => 1,
                DistrictRole::Aerodrome => 2,
                _ => 0,
            },
            training:(key=="royal_navy_dockyard").then_some(crate::training::Training::Dockyard),
            adjacent_district_culture: (key=="thanh").then_some((2,flight)),
            appeal: match key{
                "holy_site"|"entertainment_complex"|"theater_square"|"acropolis"|"lavra"|"street_carnival"|"hippodrome"|
                "water_entertainment_complex"|"water_street_carnival"|"canal"|"dam"|"preserve"=>1,
                "encampment"|"aerodrome"|"industrial_zone"|"spaceport"|"hansa"|"ikanda"|"oppidum"|"thanh"=>-1,
                _=>0,
            },
            appeal_housing:match key{
                "neighborhood"=>vec![(4,2),(2,1),(-1,0),(-3,-1),(-100,-2)],
                "preserve"=>vec![(4,2),(2,1),(-1,0),(-3,-1),(-100,-1)],
                _=>Vec::new(),
            },
            adjacent_appeal_yields:Vec::new(),
            collection_index: match key {
                "city_center"=>1,"holy_site"=>2,"campus"=>3,"encampment"=>4,"harbor"=>5,
                "aerodrome"=>6,"commercial_hub"=>7,"entertainment_complex"=>8,"theater_square"=>9,
                "industrial_zone"=>10,"neighborhood"=>11,"aqueduct"=>12,"spaceport"=>13,
                "acropolis"=>15,"bath"=>16,"hansa"=>17,"lavra"=>18,"mbanza"=>19,
                "street_carnival"=>20,"royal_navy_dockyard"=>21,"ikanda"=>22,"seowon"=>23,
                "government"=>24,"water_entertainment_complex"=>25,"water_street_carnival"=>26,
                "canal"=>27,"dam"=>28,"cothon"=>29,"suguba"=>30,"observatory"=>31,"hippodrome"=>32,"oppidum"=>33,"thanh"=>34,"preserve"=>35,"diplomatic_quarter"=>36,
                _=>unreachable!("unknown district"),
            } - 1,
            engineer_charge_percent: if matches!(key, "canal"|"dam"|"aqueduct"|"bath"){20}else{0},
            entertainment_complex:key=="entertainment_complex",
            city_strength: match key {
                "city_center"|"aqueduct"|"bath"|"dam"|"canal"|"preserve" => 0,
                _ => 2,
            },
            spy_travel_turns: match role {
                DistrictRole::Center => Some(4),
                DistrictRole::CommercialHub => Some(3),
                DistrictRole::Harbor => Some(2),
                DistrictRole::Aerodrome => Some(1),
                _ => None
            },
            venue: Venue::stock(key),
            replaces: None,
            removed_on_capture: matches!(role, DistrictRole::Government|DistrictRole::DiplomaticQuarter),
            exclusive_with: None,
            hills: match key {
                "acropolis" | "seowon" => Some(true),
                "aerodrome" | "spaceport" | "canal" => Some(false),
                _ => None,
            },
            requires_forest: key == "mbanza",
            repeatable: matches!(key, "neighborhood" | "mbanza" | "canal" | "dam"),
            science_improvements:None,
            quarry_strategic_production: (key=="oppidum").then_some(2),
            completion_tech: (key=="oppidum").then(|| unlock(Tech("apprenticeship")).0.unwrap()),
            pricing,
            kind: DistrictKind::new(r.districts.len() as u16), key:key.into(), name:name.into(),
            free_embark: matches!(role,DistrictRole::Center|DistrictRole::Harbor) || matches!(key,"royal_navy_dockyard"|"cothon"),
            // The Dam specifies healing but leaves PlunderAmount at the schema default.
            plunder_amount: if role == DistrictRole::Dam { 0 } else { plunder.stock_amount() },
            role, plunder, specialty, defensible, coastal_only, unique, cost, maintenance, housing,
            citizen_slots:0, citizen_yields,trade_domestic_yields,trade_intl_yields,
            person_points,prereq_tech,prereq_civic,modifiers:Vec::new(),
        });
    };
    district("city_center", "City Center", Start, DistrictRole::Center, PlunderKind::None, false, true, false, false, 54, 0, 0, Yields::ZERO, Yields::whole(1, 1, 0, 0, 0, 0), Yields::whole(0, 0, 3, 0, 0, 0), None);
    district("campus", "Campus", Tech("writing"), DistrictRole::Campus, PlunderKind::Science, true, false, false, false, 54, 1, 0, Yields::whole(0, 0, 0, 2, 0, 0), Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(0, 0, 0, 1, 0, 0), Some(GreatPersonClass::Scientist));
    district("holy_site", "Holy Site", Tech("astrology"), DistrictRole::HolySite, PlunderKind::Faith, true, false, false, false, 54, 1, 0, Yields::whole(0, 0, 0, 0, 0, 2), Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(0, 0, 0, 0, 0, 1), Some(GreatPersonClass::Prophet));
    district("commercial_hub", "Commercial Hub", Tech("currency"), DistrictRole::CommercialHub, PlunderKind::Gold, true, false, false, false, 54, 0, 0, Yields::whole(0, 0, 4, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 0, 3, 0, 0, 0), Some(GreatPersonClass::Merchant));
    district("harbor", "Harbor", Tech("celestial_navigation"), DistrictRole::Harbor, PlunderKind::Gold, true, false, true, false, 54, 0, 0, Yields::whole(1, 0, 2, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 0, 3, 0, 0, 0), Some(GreatPersonClass::Admiral));
    district("encampment", "Encampment", Tech("bronze_working"), DistrictRole::Encampment, PlunderKind::None, true, true, false, false, 54, 1, 0, Yields::whole(0, 1, 2, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Some(GreatPersonClass::General));
    district("theater_square", "Theater Square", Civic("drama_and_poetry"), DistrictRole::TheaterSquare, PlunderKind::Culture, true, false, false, false, 54, 1, 0, Yields::whole(0, 0, 0, 0, 2, 0), Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(0, 0, 0, 0, 1, 0), Some(GreatPersonClass::Writer));
    district("industrial_zone", "Industrial Zone", Tech("apprenticeship"), DistrictRole::IndustrialZone, PlunderKind::Science, true, false, false, false, 54, 1, 0, Yields::whole(0, 2, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Some(GreatPersonClass::Engineer));
    district("entertainment_complex", "Entertainment Complex", Civic("games_and_recreation"), DistrictRole::General, PlunderKind::Heal, true, false, false, false, 54, 1, 0, Yields::ZERO, Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(1, 0, 0, 0, 0, 0), None);
    district("spaceport", "Spaceport", Tech("rocketry"), DistrictRole::Spaceport, PlunderKind::Science, false, false, false, false, 1800, 0, 0, Yields::ZERO, Yields::ZERO, Yields::ZERO, None);
    district("aerodrome", "Aerodrome", Tech("flight"), DistrictRole::Aerodrome, PlunderKind::Gold, true, false, false, false, 54, 1, 0, Yields::ZERO, Yields::ZERO, Yields::ZERO, None);
    district("neighborhood", "Neighborhood", Civic("urbanization"), DistrictRole::Neighborhood, PlunderKind::Gold, false, false, false, false, 54, 0, 4, Yields::ZERO, Yields::ZERO, Yields::ZERO, None);
    district("aqueduct", "Aqueduct", Tech("engineering"), DistrictRole::Aqueduct, PlunderKind::Gold, false, false, false, false, 36, 0, 0, Yields::ZERO, Yields::ZERO, Yields::ZERO, None);
    district("acropolis", "Acropolis", Civic("drama_and_poetry"), DistrictRole::General, PlunderKind::Culture, true, false, false, true, 27, 1, 0, Yields::whole(0, 0, 0, 0, 2, 0), Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(0, 0, 0, 0, 1, 0), None);
    district("bath", "Bath", Tech("engineering"), DistrictRole::General, PlunderKind::Gold, false, false, false, true, 18, 0, 2, Yields::ZERO, Yields::ZERO, Yields::ZERO, None);
    district("hansa", "Hansa", Tech("apprenticeship"), DistrictRole::General, PlunderKind::Science, true, false, false, true, 27, 1, 0, Yields::whole(0, 2, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), None);
    district("lavra", "Lavra", Tech("astrology"), DistrictRole::HolySite, PlunderKind::Faith, true, false, false, true, 27, 1, 0, Yields::whole(0, 0, 0, 0, 0, 2), Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(0, 0, 0, 0, 0, 1), None);
    district("mbanza", "Mbanza", Civic("guilds"), DistrictRole::Neighborhood, PlunderKind::Gold, false, false, false, true, 27, 0, 5, Yields::ZERO, Yields::ZERO, Yields::ZERO, None);
    district("street_carnival", "Street Carnival", Civic("games_and_recreation"), DistrictRole::General, PlunderKind::Heal, true, false, false, true, 27, 1, 0, Yields::ZERO, Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(1, 0, 0, 0, 0, 0), None);
    district("royal_navy_dockyard", "Royal Navy Dockyard", Tech("celestial_navigation"), DistrictRole::General, PlunderKind::Gold, true, false, true, true, 27, 0, 0, Yields::whole(1, 0, 2, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 0, 3, 0, 0, 0), None);
    district("government", "Government", Civic("state_workforce"), DistrictRole::Government, PlunderKind::Culture, true, false, false, false, 30, 1, 0, Yields::ZERO, Yields::whole(1, 1, 0, 0, 0, 0), Yields::whole(0, 0, 2, 0, 0, 0), None);
    district("water_entertainment_complex", "Water Entertainment Complex", Civic("natural_history"), DistrictRole::General, PlunderKind::Heal, true, false, true, false, 54, 1, 0, Yields::ZERO, Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(1, 0, 0, 0, 0, 0), None);
    district("water_street_carnival", "Water Street Carnival", Civic("natural_history"), DistrictRole::General, PlunderKind::Heal, true, false, true, true, 27, 1, 0, Yields::ZERO, Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(1, 0, 0, 0, 0, 0), None);
    district("ikanda", "Ikanda", Tech("bronze_working"), DistrictRole::General, PlunderKind::None, true, true, false, true, 27, 1, 1, Yields::whole(0, 1, 2, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), None);
    district("seowon", "Seowon", Tech("writing"), DistrictRole::General, PlunderKind::Science, true, false, false, true, 27, 1, 0, Yields::whole(0, 0, 0, 2, 0, 0), Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(0, 0, 0, 1, 0, 0), None);
    district("canal", "Canal", Tech("steam_power"), DistrictRole::Canal, PlunderKind::Gold, false, false, false, false, 81, 0, 0, Yields::ZERO, Yields::ZERO, Yields::ZERO, None);
    district("dam", "Dam", Tech("buttress"), DistrictRole::Dam, PlunderKind::Heal, false, false, false, false, 81, 0, 3, Yields::ZERO, Yields::ZERO, Yields::ZERO, None);
    district("cothon", "Cothon", Tech("celestial_navigation"), DistrictRole::General, PlunderKind::Gold, true, false, true, true, 27, 0, 0, Yields::whole(1, 0, 2, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 0, 3, 0, 0, 0), None);
    district("suguba", "Suguba", Tech("currency"), DistrictRole::General, PlunderKind::Gold, true, false, false, true, 27, 0, 0, Yields::whole(0, 0, 4, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 0, 3, 0, 0, 0), None);
    district("diplomatic_quarter", "Diplomatic Quarter", Tech("mathematics"), DistrictRole::DiplomaticQuarter, PlunderKind::Culture, true, false, false, false, 30, 1, 0, Yields::ZERO, Yields::whole(1,1,0,0,0,0), Yields::whole(0,0,0,0,1,0), None);
    district("preserve","Preserve",Civic("mysticism"),DistrictRole::Preserve,PlunderKind::Gold,true,false,false,false,54,0,1,Yields::ZERO,Yields::ZERO,Yields::ZERO,None);
    district("oppidum", "Oppidum", Tech("iron_working"), DistrictRole::IndustrialZone, PlunderKind::None, true, true, false, true, 27, 1, 0, Yields::whole(0, 2, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Some(GreatPersonClass::Engineer));
    district("thanh", "Thành", Tech("bronze_working"), DistrictRole::Encampment, PlunderKind::None, false, true, false, true, 27, 1, 0, Yields::whole(0, 1, 2, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), None);
    district("observatory", "Observatory", Tech("writing"), DistrictRole::Campus, PlunderKind::Science, true, false, false, true, 27, 1, 0, Yields::whole(0, 0, 0, 2, 0, 0), Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(0, 0, 0, 1, 0, 0), Some(GreatPersonClass::Scientist));
    // The saved XP2 concert modifiers also reference foreign unique
    // districts whose leaders are not playable in this ruleset.
    district("hippodrome", "Hippodrome", Civic("games_and_recreation"), DistrictRole::General, PlunderKind::Heal, true, false, false, true, 27, 1, 0, Yields::ZERO, Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(1, 0, 0, 0, 0, 0), None);
    // Suguba covers every unit (including civilians), building and district.
    // Both currencies add this city discount to the government bonus.
    let suguba = r.districts.iter_mut().find(|d| d.key == "suguba").unwrap();
    for channel in [Channel::PurchaseDiscountPercent, Channel::FaithPurchaseDiscount] {
        suguba.modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel,
            predicate: Predicate::Always,
            op: ModifierOp::AddPercent(20),
        });
    }
    // Base Entertainment stacks with the separate XP2 geothermal bonus.
    for d in &mut r.districts {
        let entertainment = match d.key.as_str() {
            "bath" | "dam" | "entertainment_complex" | "water_entertainment_complex" => 1,
            "street_carnival" | "water_street_carnival" => 2,
            "hippodrome" => 3,
            _ => continue,
        };
        d.modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel: Channel::Amenities,
            predicate: Predicate::Always,
            op: ModifierOp::Add(entertainment),
        });
    }
    let district_id = |key: &str| r.districts.iter().find(|d| d.key == key).expect("district").kind;
    let conservation = c6_core::CivicKind::Conservation;
    macro_rules! wonder {
        ($key:literal,$name:literal,$req:expr,$cost:literal,$amenities:literal,$housing:literal,
         $yields:expr,$coast:literal,$river:literal,$mountain:literal,$district:literal,
         $resource:literal,$imp:literal,$requires:expr) => {{
            let (prereq_tech,prereq_civic,era) = unlock($req);
            use crate::works::Collection::*;
            let (work_slots,collection)=match $key {
                "apadana" => (2,Open),
                "great_library"|"oxford_university" => (2,Dedicated(WorkKind::Writing)),
                "mont_st_michel" => (2,Dedicated(WorkKind::Relic)),
                "st_basils_cathedral" => (3,Dedicated(WorkKind::Relic)),
                "hermitage" => (4,Dedicated(WorkKind::Art)),
                "bolshoi_theatre" => (2,Stage),
                "broadway" => (3,Stage),
                "sydney_opera_house" => (3,Dedicated(WorkKind::Music)),
                _=>(0,Open),
            };
            r.wonders.push(WonderDef {
                collection_index: building_index($key),
                defense_bonus: match $key {
                    "alhambra" => 4,
                    "mont_st_michel" => 6,
                    _ => 0,
                },
                grant_fortification: if matches!($key, "alhambra" | "mont_st_michel") { 2 } else { 0 },
                obsolete_start: wonder_obsolete($key),
                grants_promotion:None,
                work_slots, collection,
                extra_person_charge: ($key=="halicarnassus_mausoleum").then_some(crate::GreatPersonClass::Engineer),
                adjacent_capital:$key=="apadana",
                envoys_per_local_wonder:if $key=="apadana"{2}else{0},
                prevents_floods:$key=="great_bath",
                rewards:Vec::new(),
                kind:WonderKind::new(r.wonders.len() as u16),key:$key.into(),name:$name.into(),
                era,prereq_tech,prereq_civic,cost:$cost,amenities:$amenities,housing:$housing,
                terrain_mask:terrain_mask($key),feature_mask:feature_mask($key),
                bridge:$key == "golden_gate_bridge",
                canal:$key == "panama_canal",
                requires_religion: matches!($key, "mahabodhi_temple" | "hagia_sophia" | "meenakshi_temple"),
                requires_adjacent_land: sea_wonder($key)||$key=="huey_teocalli",
                must_be_lake:$key=="huey_teocalli",
                excludes_lakes: sea_wonder($key),
                yields:$yields,coastal:$coast,river:$river,mountain:$mountain,
                adjacent_district:(!$district.is_empty()).then(||district_id($district)),
                adjacent_resource:r.resources.iter().find(|d|d.key == $resource).map(|d|d.kind),
                adjacent_improvement:r.improvements.iter().find(|d|d.key == $imp).map(|d|d.kind),
                requires:Vec::from($requires),modifiers:Vec::new(),
            });
        }};
    }
    // ID order. Cost, maintenance, housing, amenities, defense, walls, unique, worship, yields, power, powered yields.
    let buildings_data = [
        ("palace", "Palace", "city_center", Start, 1, 0, 1, 2, 0, 0, false, false, Yields::whole(0, 2, 5, 2, 1, 0), 0, Yields::ZERO),
        ("monument", "Monument", "city_center", Start, 60, 0, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 0, 1, 0), 0, Yields::ZERO),
        ("granary", "Granary", "city_center", Tech("pottery"), 65, 0, 2, 0, 0, 0, false, false, Yields::whole(1, 0, 0, 0, 0, 0), 0, Yields::ZERO),
        ("water_mill", "Water Mill", "city_center", Tech("wheel"), 80, 0, 0, 0, 0, 0, false, false, Yields::whole(1, 1, 0, 0, 0, 0), 0, Yields::ZERO),
        ("ancient_walls", "Ancient Walls", "city_center", Tech("masonry"), 80, 0, 0, 0, 3, 100, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("medieval_walls", "Medieval Walls", "city_center", Tech("castles"), 220, 0, 0, 0, 3, 100, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("library", "Library", "campus", Tech("writing"), 90, 1, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 2, 0, 0), 0, Yields::ZERO),
        ("university", "University", "campus", Tech("education"), 250, 2, 1, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 4, 0, 0), 0, Yields::ZERO),
        ("shrine", "Shrine", "holy_site", Tech("astrology"), 70, 1, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 0, 0, 2), 0, Yields::ZERO),
        ("temple", "Temple", "holy_site", Civic("theology"), 120, 2, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 0, 0, 4), 0, Yields::ZERO),
        ("market", "Market", "commercial_hub", Tech("currency"), 120, 0, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 2, 0, 0, 0), 0, Yields::ZERO),
        ("lighthouse", "Lighthouse", "harbor", Tech("celestial_navigation"), 120, 0, 1, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("barracks", "Barracks", "encampment", Tech("bronze_working"), 90, 1, 1, 0, 0, 0, false, false, Yields::whole(0, 1, 0, 0, 0, 0), 0, Yields::ZERO),
        ("amphitheater", "Amphitheater", "theater_square", Civic("drama_and_poetry"), 150, 1, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 0, 2, 0), 0, Yields::ZERO),
        ("workshop", "Workshop", "industrial_zone", Tech("apprenticeship"), 195, 1, 0, 0, 0, 0, false, false, Yields::whole(0, 3, 0, 0, 0, 0), 0, Yields::ZERO),
        ("arena", "Arena", "entertainment_complex", Civic("games_and_recreation"), 150, 1, 0, 2, 0, 0, false, false, Yields::whole(0, 0, 0, 0, 1, 0), 0, Yields::ZERO),
        ("factory", "Factory", "industrial_zone", Tech("industrialization"), 330, 2, 0, 0, 0, 0, false, false, Yields::whole(0, 3, 0, 0, 0, 0), 2, Yields::whole(0, 3, 0, 0, 0, 0)),
        ("coal_power_plant", "Coal Power Plant", "industrial_zone", Tech("industrialization"), 300, 3, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("oil_power_plant", "Oil Power Plant", "industrial_zone", Tech("electricity"), 360, 3, 0, 0, 0, 0, false, false, Yields::whole(0, 3, 0, 0, 0, 0), 0, Yields::ZERO),
        ("nuclear_power_plant", "Nuclear Power Plant", "industrial_zone", Tech("nuclear_fission"), 480, 3, 0, 0, 0, 0, false, false, Yields::whole(0, 4, 0, 3, 0, 0), 0, Yields::ZERO),
        ("research_lab", "Research Lab", "campus", Tech("chemistry"), 440, 3, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 3, 0, 0), 3, Yields::whole(0, 0, 0, 5, 0, 0)),
        ("stable", "Stable", "encampment", Tech("horseback_riding"), 120, 1, 1, 0, 0, 0, false, false, Yields::whole(0, 1, 0, 0, 0, 0), 0, Yields::ZERO),
        ("stave_church", "Stave Church", "holy_site", Civic("theology"), 120, 2, 0, 0, 0, 0, true, false, Yields::whole(0, 0, 0, 0, 0, 4), 0, Yields::ZERO),
        ("madrasa", "Madrasa", "campus", Civic("theology"), 250, 2, 1, 0, 0, 0, true, false, Yields::whole(0, 0, 0, 5, 0, 0), 0, Yields::ZERO),
        ("armory", "Armory", "encampment", Tech("military_engineering"), 195, 2, 0, 0, 0, 0, false, false, Yields::whole(0, 3, 0, 0, 0, 0), 0, Yields::ZERO),
        ("shipyard", "Shipyard", "harbor", Tech("mass_production"), 290, 1, 0, 0, 0, 0, false, false, Yields::whole(1, 0, 0, 0, 0, 0), 0, Yields::ZERO),
        ("bank", "Bank", "commercial_hub", Tech("banking"), 290, 0, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 5, 0, 0, 0), 0, Yields::ZERO),
        ("renaissance_walls", "Renaissance Walls", "city_center", Tech("siege_tactics"), 300, 0, 0, 0, 3, 100, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("museum_art", "Art Museum", "theater_square", Civic("humanism"), 290, 2, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 0, 2, 0), 0, Yields::ZERO),
        ("museum_artifact", "Archaeological Museum", "theater_square", Civic("humanism"), 290, 2, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 0, 2, 0), 0, Yields::ZERO),
        ("electronics_factory", "Electronics Factory", "industrial_zone", Tech("industrialization"), 330, 2, 0, 0, 0, 0, true, false, Yields::whole(0, 3, 0, 0, 0, 0), 2, Yields::whole(0, 5, 0, 0, 0, 0)),
        ("stock_exchange", "Stock Exchange", "commercial_hub", Tech("economics"), 330, 0, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 4, 0, 0, 0), 3, Yields::whole(0, 0, 7, 0, 0, 0)),
        ("military_academy", "Military Academy", "encampment", Tech("military_science"), 330, 2, 1, 0, 0, 0, false, false, Yields::whole(0, 4, 0, 0, 0, 0), 0, Yields::ZERO),
        ("sewer", "Sewer", "city_center", Tech("sanitation"), 200, 2, 2, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("zoo", "Zoo", "entertainment_complex", Civic("natural_history"), 360, 2, 0, 1, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("hangar", "Hangar", "aerodrome", Tech("flight"), 380, 1, 0, 0, 0, 0, false, false, Yields::whole(0, 2, 0, 0, 0, 0), 0, Yields::ZERO),
        ("seaport", "Seaport", "harbor", Tech("electricity"), 440, 0, 1, 0, 0, 0, false, false, Yields::whole(2, 0, 2, 0, 0, 0), 0, Yields::ZERO),
        ("broadcast_center", "Broadcast Center", "theater_square", Tech("radio"), 440, 3, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 0, 2, 0), 3, Yields::whole(0, 0, 0, 0, 4, 0)),
        ("film_studio", "Film Studio", "theater_square", Tech("radio"), 440, 3, 0, 0, 0, 0, true, false, Yields::whole(0, 0, 0, 0, 2, 0), 3, Yields::whole(0, 0, 0, 0, 4, 0)),
        ("airport", "Airport", "aerodrome", Tech("advanced_flight"), 480, 2, 0, 0, 0, 0, false, false, Yields::whole(0, 4, 0, 0, 0, 0), 1, Yields::whole(0, 2, 0, 0, 0, 0)),
        ("stadium", "Stadium", "entertainment_complex", Civic("professional_sports"), 480, 3, 0, 1, 0, 0, false, false, Yields::ZERO, 2, Yields::ZERO),
        ("cathedral", "Cathedral", "holy_site", Start, 190, 0, 0, 0, 0, 0, false, true, Yields::whole(0, 0, 0, 0, 0, 3), 0, Yields::ZERO),
        ("gurdwara", "Gurdwara", "holy_site", Start, 190, 0, 1, 0, 0, 0, false, true, Yields::whole(2, 0, 0, 0, 0, 3), 0, Yields::ZERO),
        ("meeting_house", "Meeting House", "holy_site", Start, 190, 0, 0, 0, 0, 0, false, true, Yields::whole(0, 2, 0, 0, 0, 3), 0, Yields::ZERO),
        ("mosque", "Mosque", "holy_site", Start, 190, 0, 0, 0, 0, 0, false, true, Yields::whole(0, 0, 0, 0, 0, 3), 0, Yields::ZERO),
        ("pagoda", "Pagoda", "holy_site", Start, 190, 0, 0, 0, 0, 0, false, true, Yields::whole(0, 0, 0, 0, 0, 3), 0, Yields::ZERO),
        ("synagogue", "Synagogue", "holy_site", Start, 190, 0, 0, 0, 0, 0, false, true, Yields::whole(0, 0, 0, 0, 0, 5), 0, Yields::ZERO),
        ("wat", "Wat", "holy_site", Start, 190, 0, 0, 0, 0, 0, false, true, Yields::whole(0, 0, 0, 2, 0, 3), 0, Yields::ZERO),
        ("stupa", "Stupa", "holy_site", Start, 190, 0, 0, 1, 0, 0, false, true, Yields::whole(0, 0, 0, 0, 0, 3), 0, Yields::ZERO),
        ("dar_e_mehr", "Dar E Mehr", "holy_site", Start, 190, 0, 0, 0, 0, 0, false, true, Yields::whole(0, 0, 0, 0, 0, 3), 0, Yields::ZERO),
        ("ferris_wheel", "Ferris Wheel", "water_entertainment_complex", Civic("natural_history"), 290, 1, 0, 2, 0, 0, false, false, Yields::whole(0, 0, 0, 0, 3, 0), 0, Yields::ZERO),
        ("aquarium", "Aquarium", "water_entertainment_complex", Civic("natural_history"), 360, 2, 0, 1, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("aquatics_center", "Aquatics Center", "water_entertainment_complex", Civic("professional_sports"), 480, 3, 0, 1, 0, 0, false, false, Yields::ZERO, 2, Yields::ZERO),
        ("gov_tall", "Audience Chamber", "government", Start, 150, 1, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("gov_wide", "Ancestral Hall", "government", Start, 150, 1, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("gov_conquest", "Warlord’s Throne", "government", Start, 150, 1, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("gov_citystates", "Foreign Ministry", "government", Start, 290, 2, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("gov_spies", "Intelligence Agency", "government", Start, 290, 2, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("gov_faith", "Grand Master’s Chapel", "government", Start, 290, 2, 0, 0, 0, 0, false, false, Yields::whole(0, 0, 0, 0, 0, 5), 0, Yields::ZERO),
        ("gov_military", "War Department", "government", Start, 440, 3, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("gov_culture", "National History Museum", "government", Start, 440, 3, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("gov_science", "Royal Society", "government", Start, 440, 3, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("food_market", "Food Market", "neighborhood", Tech("replaceable_parts"), 380, 1, 0, 0, 0, 0, false, false, Yields::whole(4, 0, 0, 0, 0, 0), 1, Yields::whole(2, 0, 0, 0, 0, 0)),
        ("shopping_mall", "Shopping Mall", "neighborhood", Civic("capitalism"), 440, 1, 0, 1, 0, 0, false, false, Yields::whole(0, 0, 2, 0, 0, 0), 1, Yields::whole(0, 0, 2, 0, 0, 0)),
        ("ordu", "Ordu", "encampment", Tech("horseback_riding"), 120, 1, 1, 0, 0, 0, true, false, Yields::whole(0, 1, 0, 0, 0, 0), 0, Yields::ZERO),
        ("tsikhe", "Tsikhe", "city_center", Tech("siege_tactics"), 260, 0, 0, 0, 3, 200, true, false, Yields::whole(0, 0, 0, 0, 0, 4), 0, Yields::ZERO),
        ("flood_barrier", "Flood Barrier", "city_center", Tech("computers"), 80, 1, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("hydroelectric_dam", "Hydroelectric Dam", "dam", Tech("electricity"), 440, 1, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("grand_bazaar", "Grand Bazaar", "commercial_hub", Tech("banking"), 220, 0, 0, 0, 0, 0, true, false, Yields::whole(0, 0, 5, 0, 0, 0), 0, Yields::ZERO),
        ("marae", "Marae", "theater_square", Civic("drama_and_poetry"), 150, 0, 0, 0, 0, 0, true, false, Yields::ZERO, 0, Yields::ZERO),
        ("queens_bibliotheque", "Queens Bibliotheque", "government", Start, 217, 2, 0, 0, 0, 0, true, false, Yields::ZERO, 0, Yields::ZERO),
        ("thermal_bath", "Thermal Bath", "entertainment_complex", Civic("natural_history"), 360, 2, 0, 2, 0, 0, true, false, Yields::whole(0, 2, 0, 0, 0, 0), 0, Yields::ZERO),
        ("prasat", "Prasat", "holy_site", Civic("theology"), 120, 2, 0, 0, 0, 0, true, false, Yields::whole(0, 0, 0, 0, 0, 6), 0, Yields::ZERO),
        ("tlachtli", "Tlachtli", "entertainment_complex", Civic("games_and_recreation"), 135, 1, 0, 2, 0, 0, true, false, Yields::whole(0, 0, 0, 0, 2, 2), 0, Yields::ZERO),
        ("consulate", "Consulate", "diplomatic_quarter", Tech("mathematics"), 150, 1, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("chancery", "Chancery", "diplomatic_quarter", Civic("diplomatic_service"), 290, 2, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("sukiennice", "Sukiennice", "commercial_hub", Tech("currency"), 120, 0, 0, 0, 0, 0, true, false, Yields::whole(0, 0, 2, 0, 0, 0), 0, Yields::ZERO),
        ("basilikoi_paides", "Basilikoi Paides", "encampment", Tech("bronze_working"), 90, 1, 1, 0, 0, 0, true, false, Yields::whole(0, 1, 0, 0, 0, 0), 0, Yields::ZERO),
        ("grove", "Grove", "preserve", Civic("mysticism"), 150, 0, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("sanctuary", "Sanctuary", "preserve", Civic("conservation"), 440, 0, 0, 0, 0, 0, false, false, Yields::ZERO, 0, Yields::ZERO),
        ("palgum", "Palgum", "city_center", Tech("irrigation"), 80, 0, 1, 0, 0, 0, true, false, Yields::whole(0, 2, 0, 0, 0, 0), 0, Yields::ZERO),
        ("navigation_school", "Navigation School", "campus", Tech("education"), 250, 2, 1, 0, 0, 0, true, false, Yields::whole(0, 0, 0, 4, 0, 0), 0, Yields::ZERO),
    ];
    for (key, name, district, req, cost, maintenance, housing, amenities, defense, walls,
         unique, worship, yields, power, bonus) in buildings_data {
        let (prereq_tech,prereq_civic,_) = unlock(req);
        let mut modifiers = Vec::new();
        let regional=match key{
            "factory"=>Some(crate::RegionalGroup::Factory),
            "electronics_factory"=>Some(crate::RegionalGroup::ElectronicsFactory),
            "coal_power_plant"|"oil_power_plant"|"nuclear_power_plant"=>Some(crate::RegionalGroup::PowerPlant),
            "zoo"=>Some(crate::RegionalGroup::Zoo),
            "stadium"=>Some(crate::RegionalGroup::Stadium),
            "aquarium"=>Some(crate::RegionalGroup::Aquarium),
            "aquatics_center"=>Some(crate::RegionalGroup::AquaticsCenter),
            "thermal_bath"=>Some(crate::RegionalGroup::ThermalBath),
            _=>None,
        }.map(|group|crate::RegionalBuilding{group,range:if matches!(key,"aquarium"|"aquatics_center"){9}else{6},powered_yields:bonus});
        if regional.is_none() && bonus != Yields::ZERO {
            modifiers.push(ModifierDef {target:TargetKind::City,channel:Channel::YieldFlat,
                predicate:Predicate::CityPowered, op:ModifierOp::AddYields(bonus)});
        }
        if key == "hydroelectric_dam" {
            modifiers.push(ModifierDef {target:TargetKind::City,channel:Channel::YieldFlat,
                predicate:Predicate::EstablishedPromotion(GovernorPromotion::RenewableEnergy),
                op:ModifierOp::AddYields(Yields::whole(0,0,2,0,0,0))});
            for (predicate, power) in [(Predicate::Always,6), (Predicate::EstablishedPromotion(GovernorPromotion::RenewableEnergy),2)] {
                modifiers.push(ModifierDef {target:TargetKind::City,channel:Channel::CityPower,predicate,op:ModifierOp::Add(power)});
            }
        }
        if key == "sukiennice" {
            for (predicate, y) in [
                (Predicate::Not(Box::new(Predicate::InternationalRoute)), Yields::whole(0,0,4,0,0,0)),
                (Predicate::InternationalRoute, Yields::whole(0,2,0,0,0,0)),
            ] {
                modifiers.push(ModifierDef{target:TargetKind::City,channel:Channel::TradeSent,predicate,op:ModifierOp::AddYields(y)});
            }
        }
        use crate::works::Collection::*;
        let (work_slots, collection) = match key {
            "palace" => (1, Open),
            "amphitheater" => (2, Dedicated(WorkKind::Writing)),
            "museum_art" => (3, Dedicated(WorkKind::Art)),
            "museum_artifact" => (3, Dedicated(WorkKind::Artifact)),
            "broadcast_center" | "film_studio" => (1, Dedicated(WorkKind::Music)),
            "temple" | "stave_church" | "prasat" => (1, Dedicated(WorkKind::Relic)),
            "cathedral" => (1, Cathedral),
            "gov_culture" => (4, Open),
            "queens_bibliotheque" => (6, Bibliotheque),
            _ => (0,Open),
        };
        let (citizen_slots,citizen_yields)=specialist(key,worship);
        r.buildings.push(BuildingDef {
            engineer_charge_percent: if key=="flood_barrier" {20} else {0},
            empire_modifiers: Vec::new(),
            faith_per_era:if key=="dar_e_mehr"{1}else{0},
            collection_index: building_index(key),
            requires_adjacent_river:matches!(key,"water_mill"|"palgum"),
            training: crate::training::Training::building(key),
            trade_route_blocker:None,
            district_copy:match key {
                "madrasa"=>Some(DistrictCopy::ScienceToFaith),
                "shipyard"=>Some(DistrictCopy::GoldToProduction),
                "coal_power_plant"=>Some(DistrictCopy::ProductionToProduction),
                _=>None,
            },
            citizen_slots,citizen_yields,
            envoy:crate::EnvoyBuilding::stock(key,worship),
            encampment_building: match key {
                "barracks" | "basilikoi_paides" => Some(crate::EncampmentBuilding::Barracks),
                "stable" | "ordu" => Some(crate::EncampmentBuilding::Stable),
                "armory" => Some(crate::EncampmentBuilding::Armory),
                "military_academy" => Some(crate::EncampmentBuilding::MilitaryAcademy),
                _ => None,
            },
            completes_district:matches!(key,"airport"|"military_academy"|"stadium"|"aquatics_center"),
            regional,powered_amenities:match key{"aquatics_center"|"stadium"=>2,"shopping_mall"=>1,_=>0},blocks_coastal_flooding: key == "flood_barrier",
            prevents_ram: matches!(key,"medieval_walls"|"renaissance_walls"|"tsikhe"),
            prevents_tower: matches!(key,"renaissance_walls"|"tsikhe"),
            pillageable: !matches!(key, "dar_e_mehr" | "flood_barrier"),
            free_unit:None,
            concert_tourism:match key {
                "marae"|"amphitheater"|"arena"|"tlachtli"|"ferris_wheel"=>250,
                "shipyard"|"university"|"madrasa"|"navigation_school"=>500,
                "stadium"|"broadcast_center"|"film_studio"|"aquatics_center"=>750,
                _=>0,
            },
            replaces: None,
            work_slots, collection, person_points: building_points(key),
            air_slots: u8::from(matches!(key, "hangar" | "airport")),
            gold_purchase: !worship && walls == 0 && district!="government" && !matches!(key,"palace"|"flood_barrier"),
            government_tier: match key {
                "gov_tall" | "gov_wide" | "gov_conquest" => 1,
                "gov_citystates" | "gov_spies" | "gov_faith" | "queens_bibliotheque" => 2,
                "gov_military" | "gov_culture" | "gov_science" => 3,
                _ => 0,
            },
            kind: BuildingKind::new(r.buildings.len() as u16), key:key.into(),name:name.into(),
            district:district_id(district),prereq_tech,prereq_civic,prereq_building:None,
            alternative_prereqs:Vec::new(),excludes:Vec::new(),unique,worship,
            cost,maintenance,housing,amenities,defense,
            outer_defense_hp:walls, yields, power_demand:power, plant:None,
            power_order: match key {
                "factory"=>0, "electronics_factory"=>1, "stock_exchange"=>2,
                "research_lab"=>3, "stadium"=>4, "aquatics_center"=>5,
                "broadcast_center"=>6, "film_studio"=>7, "food_market"=>8,
                "shopping_mall"=>9, "airport"=>10, _=>u8::MAX,
            },
            palace:key == "palace",tourism:if key=="shopping_mall" {4} else {0},
            enhanced_tourism:(key=="film_studio").then_some((Era::Modern,100)),
            grants_trade_route:matches!(key,"market"|"sukiennice"|"lighthouse"),modifiers,
        });
    }
    if r.content.ethiopia {
        links(&mut r.buildings[BuildingKind::Chancery.index()], &[BuildingKind::Consulate], &[]);
        for (key,channel,amount) in [
            (BuildingKind::Consulate,Channel::InfluencePerTurn,2),
            (BuildingKind::Consulate,Channel::EncampmentSpyDefense,1),
            (BuildingKind::Chancery,Channel::InfluencePerTurn,3),
            (BuildingKind::Chancery,Channel::CounterspySciencePerLevel,50),
        ] {
            r.buildings[key.index()].modifiers.push(ModifierDef {
                target:TargetKind::Player,channel,predicate:Predicate::Always,op:ModifierOp::Add(amount)
            });
        }
    }
    r.buildings[BuildingKind::BasilikoiPaides.index()].modifiers.push(ModifierDef {
        target:TargetKind::City,channel:Channel::TrainedSciencePercent,predicate:Predicate::Always,op:ModifierOp::AddPercent(25)
    });
    links(&mut r.buildings[BuildingKind::BasilikoiPaides.index()], &[], &[BuildingKind::Stable]);
    for key in [BuildingKind::Barracks, BuildingKind::BasilikoiPaides, BuildingKind::Stable, BuildingKind::Ordu, BuildingKind::Armory, BuildingKind::MilitaryAcademy] {
        r.buildings[key.index()].modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel: Channel::StockpileCapacity,
            predicate: Predicate::Always,
            op: ModifierOp::Add(10),
        });
    }
    links(&mut r.buildings[BuildingKind::Barracks.index()], &[], &[BuildingKind::Stable]);
    links(&mut r.buildings[BuildingKind::Stable.index()], &[], &[BuildingKind::Barracks]);
    links(&mut r.buildings[BuildingKind::Temple.index()], &[BuildingKind::Shrine], &[]);
    links(&mut r.buildings[BuildingKind::Prasat.index()], &[BuildingKind::Shrine], &[]);
    r.buildings[BuildingKind::Prasat.index()].modifiers.push(ModifierDef{
        target:TargetKind::City, channel:Channel::YieldFlat,
        predicate:Predicate::Always,op:ModifierOp::PerPopulation(Yields{culture:50,..Yields::ZERO})
    });
    links(&mut r.buildings[BuildingKind::StaveChurch.index()], &[BuildingKind::Shrine], &[]);
    let golden =Predicate::Any(vec![Predicate::Age(Age::Golden), Predicate::Age(Age::Heroic)]);
    r.buildings[BuildingKind::Tsikhe.index()].modifiers.extend([
        ModifierDef { target:TargetKind::City,channel:Channel::YieldFlat,predicate:golden.clone(),op:ModifierOp::AddYields(Yields::whole(0,0,0,0,0,4)) },
        ModifierDef {target:TargetKind::City,channel:Channel::TourismFlat,predicate:Predicate::All(vec![golden,Predicate::HasCivic(conservation)]),op:ModifierOp::Add(3)}
    ]);
    for (wall, amount) in [(BuildingKind::Arena,1),(BuildingKind::Tlachtli,1),(BuildingKind::AncientWalls,1),(BuildingKind::MedievalWalls,2),(BuildingKind::RenaissanceWalls,3),(BuildingKind::Tsikhe,3)] {
        r.buildings[wall.index()].modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel: Channel::TourismFlat,
            predicate: Predicate::HasCivic(conservation),
            op: ModifierOp::Add(amount),
        });
    }
    links(&mut r.buildings[BuildingKind::MedievalWalls.index()], &[BuildingKind::AncientWalls], &[]);
    links(&mut r.buildings[BuildingKind::University.index()], &[BuildingKind::Library], &[]);
    links(&mut r.buildings[BuildingKind::Madrasa.index()], &[BuildingKind::Library], &[]);
    links(&mut r.buildings[BuildingKind::Armory.index()], &[BuildingKind::Barracks, BuildingKind::Stable], &[]);
    links(&mut r.buildings[BuildingKind::Shipyard.index()], &[BuildingKind::Lighthouse], &[]);
    links(&mut r.buildings[BuildingKind::Bank.index()], &[BuildingKind::Market], &[]);
    links(&mut r.buildings[BuildingKind::RenaissanceWalls.index()], &[BuildingKind::MedievalWalls], &[]);
    links(&mut r.buildings[BuildingKind::MuseumArt.index()], &[BuildingKind::Amphitheater], &[BuildingKind::MuseumArtifact]);
    links(&mut r.buildings[BuildingKind::MuseumArtifact.index()], &[BuildingKind::Amphitheater], &[BuildingKind::MuseumArt]);
    links(&mut r.buildings[BuildingKind::Factory.index()], &[BuildingKind::Workshop], &[]);
    links(&mut r.buildings[BuildingKind::ElectronicsFactory.index()], &[BuildingKind::Workshop], &[]);
    links(&mut r.buildings[BuildingKind::StockExchange.index()], &[BuildingKind::Bank], &[]);
    links(&mut r.buildings[BuildingKind::MilitaryAcademy.index()], &[BuildingKind::Armory], &[]);
    links(&mut r.buildings[BuildingKind::Zoo.index()], &[BuildingKind::Arena], &[]);
    links(&mut r.buildings[BuildingKind::Seaport.index()], &[BuildingKind::Shipyard], &[]);
    links(&mut r.buildings[BuildingKind::NuclearPowerPlant.index()], &[BuildingKind::Factory], &[BuildingKind::CoalPowerPlant, BuildingKind::OilPowerPlant]);
    links(&mut r.buildings[BuildingKind::BroadcastCenter.index()], &[BuildingKind::MuseumArt, BuildingKind::MuseumArtifact], &[]);
    links(&mut r.buildings[BuildingKind::FilmStudio.index()], &[BuildingKind::MuseumArt, BuildingKind::MuseumArtifact], &[]);
    links(&mut r.buildings[BuildingKind::ResearchLab.index()], &[BuildingKind::University], &[]);
    links(&mut r.buildings[BuildingKind::Airport.index()], &[BuildingKind::Hangar], &[]);
    links(&mut r.buildings[BuildingKind::Stadium.index()], &[BuildingKind::Zoo], &[]);
    links(&mut r.buildings[BuildingKind::Cathedral.index()], &[BuildingKind::Temple], &[]);
    links(&mut r.buildings[BuildingKind::Gurdwara.index()], &[BuildingKind::Temple], &[]);
    links(&mut r.buildings[BuildingKind::MeetingHouse.index()], &[BuildingKind::Temple], &[]);
    links(&mut r.buildings[BuildingKind::Mosque.index()], &[BuildingKind::Temple], &[]);
    links(&mut r.buildings[BuildingKind::Pagoda.index()], &[BuildingKind::Temple], &[]);
    links(&mut r.buildings[BuildingKind::Synagogue.index()], &[BuildingKind::Temple], &[]);
    links(&mut r.buildings[BuildingKind::Wat.index()], &[BuildingKind::Temple], &[]);
    links(&mut r.buildings[BuildingKind::Stupa.index()], &[BuildingKind::Temple], &[]);
    links(&mut r.buildings[BuildingKind::DarEMehr.index()], &[BuildingKind::Temple], &[]);
    links(&mut r.buildings[BuildingKind::Aquarium.index()], &[BuildingKind::FerrisWheel], &[]);
    links(&mut r.buildings[BuildingKind::AquaticsCenter.index()], &[BuildingKind::Aquarium], &[]);
    links(&mut r.buildings[BuildingKind::GovTall.index()], &[], &[BuildingKind::GovWide, BuildingKind::GovConquest]);
    links(&mut r.buildings[BuildingKind::GovWide.index()], &[], &[BuildingKind::GovTall, BuildingKind::GovConquest]);
    links(&mut r.buildings[BuildingKind::GovConquest.index()], &[], &[BuildingKind::GovTall, BuildingKind::GovWide]);
    links(&mut r.buildings[BuildingKind::GovCitystates.index()], &[BuildingKind::GovTall, BuildingKind::GovWide, BuildingKind::GovConquest], &[BuildingKind::GovSpies, BuildingKind::GovFaith, BuildingKind::QueensBibliotheque]);
    links(&mut r.buildings[BuildingKind::GovSpies.index()], &[BuildingKind::GovTall, BuildingKind::GovWide, BuildingKind::GovConquest], &[BuildingKind::GovCitystates, BuildingKind::GovFaith, BuildingKind::QueensBibliotheque]);
    links(&mut r.buildings[BuildingKind::GovFaith.index()], &[BuildingKind::GovTall, BuildingKind::GovWide, BuildingKind::GovConquest], &[BuildingKind::GovCitystates, BuildingKind::GovSpies, BuildingKind::QueensBibliotheque]);
    links(&mut r.buildings[BuildingKind::GovMilitary.index()], &[BuildingKind::GovCitystates, BuildingKind::GovSpies, BuildingKind::GovFaith, BuildingKind::QueensBibliotheque], &[BuildingKind::GovCulture, BuildingKind::GovScience]);
    links(&mut r.buildings[BuildingKind::GovCulture.index()], &[BuildingKind::GovCitystates, BuildingKind::GovSpies, BuildingKind::GovFaith, BuildingKind::QueensBibliotheque], &[BuildingKind::GovMilitary, BuildingKind::GovScience]);
    links(&mut r.buildings[BuildingKind::GovScience.index()], &[BuildingKind::GovCitystates, BuildingKind::GovSpies, BuildingKind::GovFaith, BuildingKind::QueensBibliotheque], &[BuildingKind::GovMilitary, BuildingKind::GovCulture]);
    links(&mut r.buildings[BuildingKind::FoodMarket.index()], &[], &[BuildingKind::ShoppingMall]);
    links(&mut r.buildings[BuildingKind::ShoppingMall.index()], &[], &[BuildingKind::FoodMarket]);
    links(&mut r.buildings[BuildingKind::Ordu.index()], &[], &[BuildingKind::Barracks]);
    links(&mut r.buildings[BuildingKind::Tsikhe.index()], &[BuildingKind::MedievalWalls], &[]);
    links(&mut r.buildings[BuildingKind::CoalPowerPlant.index()], &[BuildingKind::Factory], &[BuildingKind::OilPowerPlant, BuildingKind::NuclearPowerPlant]);
    links(&mut r.buildings[BuildingKind::OilPowerPlant.index()], &[BuildingKind::Factory], &[BuildingKind::CoalPowerPlant, BuildingKind::NuclearPowerPlant]);
    links(&mut r.buildings[BuildingKind::GrandBazaar.index()], &[BuildingKind::Market], &[]);
    links(&mut r.buildings[BuildingKind::QueensBibliotheque.index()], &[BuildingKind::GovTall, BuildingKind::GovWide, BuildingKind::GovConquest], &[BuildingKind::GovCitystates, BuildingKind::GovSpies, BuildingKind::GovFaith]);
    links(&mut r.buildings[BuildingKind::ThermalBath.index()], &[BuildingKind::Arena], &[]);
    wonder!("stonehenge", "Stonehenge", Tech("astrology"), 180, 0, 0, Yields::whole(0, 0, 0, 0, 0, 2), false, false, false, "", "stone", "", &[]);
    wonder!("pyramids", "Pyramids", Tech("masonry"), 220, 0, 0, Yields::whole(0, 0, 0, 0, 2, 0), false, false, false, "", "", "", &[]);
    wonder!("oracle", "Oracle", Civic("mysticism"), 290, 0, 0, Yields::whole(0, 0, 0, 0, 1, 1), false, false, false, "", "", "", &[]);
    wonder!("hanging_gardens", "Hanging Gardens", Tech("irrigation"), 180, 0, 2, Yields::ZERO, false, true, false, "", "", "", &[]);
    wonder!("great_lighthouse", "Great Lighthouse", Tech("celestial_navigation"), 290, 0, 0, Yields::whole(0, 0, 3, 0, 0, 0), false, false, false, "harbor", "", "", &[BuildingKind::Lighthouse]);
    wonder!("colossus", "Colossus", Tech("shipbuilding"), 400, 0, 0, Yields::whole(0, 0, 3, 0, 0, 0), false, false, false, "harbor", "", "", &[]);
    wonder!("petra", "Petra", Tech("mathematics"), 400, 0, 0, Yields::ZERO, false, false, false, "", "", "", &[]);
    wonder!("colosseum", "Colosseum", Civic("games_and_recreation"), 400, 2, 0, Yields::whole(0, 0, 0, 0, 2, 0), false, false, false, "entertainment_complex", "", "", &[BuildingKind::Arena]);
    wonder!("great_library", "Great Library", Civic("recorded_history"), 400, 0, 0, Yields::whole(0, 0, 0, 2, 0, 0), false, false, false, "campus", "", "", &[BuildingKind::Library]);
    wonder!("mahabodhi_temple", "Mahabodhi Temple", Civic("theology"), 400, 0, 0, Yields::whole(0, 0, 0, 0, 0, 4), false, false, false, "holy_site", "", "", &[BuildingKind::Temple]);
    wonder!("terracotta_army", "Terracotta Army", Tech("construction"), 400, 0, 0, Yields::ZERO, false, false, false, "encampment", "", "", &[BuildingKind::Barracks, BuildingKind::Stable]);
    wonder!("hagia_sophia", "Hagia Sophia", Tech("buttress"), 710, 0, 0, Yields::whole(0, 0, 0, 0, 0, 4), false, false, false, "holy_site", "", "", &[]);
    wonder!("alhambra", "Alhambra", Tech("castles"), 710, 2, 0, Yields::ZERO, false, false, false, "encampment", "", "", &[]);
    wonder!("chichen_itza", "Chichen Itza", Civic("guilds"), 710, 0, 0, Yields::ZERO, false, false, false, "", "", "", &[]);
    wonder!("mont_st_michel", "Mont St Michel", Civic("divine_right"), 710, 0, 0, Yields::whole(0, 0, 0, 0, 0, 2), false, false, false, "", "", "", &[]);
    wonder!("venetian_arsenal", "Venetian Arsenal", Tech("mass_production"), 920, 0, 0, Yields::ZERO, false, false, false, "industrial_zone", "", "", &[]);
    wonder!("great_zimbabwe", "Great Zimbabwe", Tech("banking"), 920, 0, 0, Yields::whole(0, 0, 5, 0, 0, 0), false, false, false, "commercial_hub", "cattle", "", &[BuildingKind::Market]);
    wonder!("forbidden_city", "Forbidden City", Tech("printing"), 920, 0, 0, Yields::whole(0, 0, 0, 0, 5, 0), false, false, false, "city_center", "", "", &[]);
    wonder!("potala_palace", "Potala Palace", Tech("astronomy"), 1060, 0, 0, Yields::whole(0, 0, 0, 0, 2, 3), false, false, true, "", "", "", &[]);
    wonder!("ruhr_valley", "Ruhr Valley", Tech("industrialization"), 1240, 0, 0, Yields::ZERO, false, true, false, "industrial_zone", "", "", &[BuildingKind::Factory]);
    wonder!("bolshoi_theatre", "Bolshoi Theatre", Civic("opera_ballet"), 1240, 0, 0, Yields::ZERO, false, false, false, "theater_square", "", "", &[]);
    wonder!("oxford_university", "Oxford University", Tech("scientific_theory"), 1240, 0, 0, Yields::ZERO, false, false, false, "campus", "", "", &[BuildingKind::University]);
    wonder!("big_ben", "Big Ben", Tech("economics"), 1450, 0, 0, Yields::whole(0, 0, 6, 0, 0, 0), false, true, false, "commercial_hub", "", "", &[BuildingKind::Bank]);
    wonder!("hermitage", "Hermitage", Civic("natural_history"), 1450, 0, 0, Yields::ZERO, false, true, false, "", "", "", &[]);
    wonder!("eiffel_tower", "Eiffel Tower", Tech("steel"), 1620, 0, 0, Yields::ZERO, false, false, false, "city_center", "", "", &[]);
    wonder!("broadway", "Broadway", Civic("mass_media"), 1620, 0, 0, Yields::ZERO, false, false, false, "theater_square", "", "", &[]);
    wonder!("cristo_redentor", "Cristo Redentor", Civic("mass_media"), 1620, 0, 0, Yields::whole(0, 0, 0, 0, 4, 0), false, false, false, "", "", "", &[]);
    wonder!("estadio_do_maracana", "Estadio Do Maracana", Civic("professional_sports"), 1740, 2, 0, Yields::whole(0, 0, 0, 0, 6, 0), false, false, false, "entertainment_complex", "", "", &[BuildingKind::Stadium]);
    wonder!("sydney_opera_house", "Sydney Opera House", Civic("cultural_heritage"), 1850, 0, 0, Yields::whole(0, 0, 0, 0, 8, 0), false, false, false, "harbor", "", "", &[]);
    wonder!("temple_artemis", "Temple Artemis", Tech("archery"), 180, 0, 3, Yields::whole(4, 0, 0, 0, 0, 0), false, false, false, "", "", "camp", &[]);
    r.suzerainty_wonder=Some(WonderKind::new(r.wonders.len() as u16));
    wonder!("kilwa_kisiwani", "Kilwa Kisiwani", Tech("machinery"), 710, 0, 0, Yields::ZERO, true, false, false, "", "", "", &[]);
    wonder!("kotoku_in", "Kotoku In", Civic("divine_right"), 710, 0, 0, Yields::ZERO, false, false, false, "holy_site", "", "", &[BuildingKind::Temple]);
    wonder!("casa_de_contratacion", "Casa De Contratacion", Tech("cartography"), 920, 0, 0, Yields::ZERO, false, false, false, "government", "", "", &[]);
    wonder!("st_basils_cathedral", "St Basils Cathedral", Civic("reformed_church"), 920, 0, 0, Yields::ZERO, false, false, false, "city_center", "", "", &[]);
    wonder!("taj_mahal", "Taj Mahal", Civic("humanism"), 920, 0, 0, Yields::ZERO, false, true, false, "", "", "", &[]);
    wonder!("statue_liberty", "Statue Liberty", Civic("civil_engineering"), 1240, 0, 0, Yields::ZERO, false, false, false, "harbor", "", "", &[]);
    wonder!("amundsen_scott_research_station", "Amundsen Scott Research Station", Civic("rapid_deployment"), 1620, 0, 0, Yields::ZERO, false, false, false, "campus", "", "", &[BuildingKind::ResearchLab]);
    wonder!("great_bath", "Great Bath", Tech("pottery"), 180, 1, 3, Yields::ZERO, false, false, false, "", "", "", &[]);
    wonder!("machu_picchu", "Machu Picchu", Tech("engineering"), 400, 0, 0, Yields::whole(0, 0, 4, 0, 0, 0), false, false, false, "", "", "", &[]);
    wonder!("meenakshi_temple", "Meenakshi Temple", Civic("civil_service"), 710, 0, 0, Yields::whole(0, 0, 0, 0, 0, 3), false, false, false, "holy_site", "", "", &[]);
    wonder!("university_sankore", "University Sankore", Tech("education"), 710, 0, 0, Yields::whole(0, 0, 0, 3, 0, 1), false, false, false, "campus", "", "", &[BuildingKind::University]);
    wonder!("orszaghaz", "Orszaghaz", Tech("sanitation"), 920, 0, 0, Yields::whole(0, 0, 0, 0, 4, 0), false, true, false, "", "", "", &[]);
    wonder!("panama_canal", "Panama Canal", Tech("steam_power"), 920, 0, 0, Yields::whole(0, 0, 10, 0, 0, 0), false, false, false, "", "", "", &[]);
    wonder!("golden_gate_bridge", "Golden Gate Bridge", Tech("combustion"), 1620, 3, 0, Yields::ZERO, false, false, false, "", "", "", &[]);
    wonder!("apadana", "Apadana", Civic("political_philosophy"), 400, 0, 0, Yields::ZERO, false, false, false, "", "", "", &[]);
    wonder!("angkor_wat", "Angkor Wat", Civic("medieval_faires"), 710, 0, 0, Yields::whole(0,0,0,0,0,2), false, false, false, "aqueduct", "", "", &[]);

    wonder!("halicarnassus_mausoleum", "Mausoleum at Halicarnassus", Civic("defensive_tactics"), 400, 0, 0, Yields::ZERO, false, false, false, "harbor", "", "", &[]);

    wonder!("jebel_barkal", "Jebel Barkal", Tech("iron_working"), 400, 0, 0, Yields::ZERO, false, false, false, "", "", "", &[]);
    wonder!("huey_teocalli", "Huey Teocalli", Tech("military_tactics"), 710, 0, 0, Yields::ZERO, false, false, false, "", "", "", &[]);
    wonder!("etemenanki", "Etemenanki", Tech("writing"), 220, 0, 0, Yields::whole(0,0,0,2,0,0), false, false, false, "", "", "", &[]);
    wonder!("statue_of_zeus", "Statue of Zeus", Civic("military_training"), 400, 0, 0, Yields::whole(0,0,3,0,0,0), false, false, false, "encampment", "", "", &[BuildingKind::Barracks]);
    wonder!("torre_de_belem", "Torre de Belém", Civic("mercantilism"), 920, 0, 0, Yields::whole(0,0,5,0,0,0), false, false, false, "harbor", "", "", &[]);
    wonder!("biosphere", "Biosphère", Tech("synthetic_materials"), 1740, 0, 0, Yields::ZERO, false, true, false, "neighborhood", "", "", &[]);
    r.forest_planting=Some(conservation);
    // Old-growth woods gain appeal when the owner unlocks planting.
    r.global_modifiers.push(ModifierDef{
        target:TargetKind::Plot, channel:Channel::Appeal, op:ModifierOp::Add(1),
        predicate:Predicate::OldGrowthWoods,
    });
    let preserve = DistrictKind::Preserve;
    let hippodrome = DistrictKind::Hippodrome;
    let exclusions = [
        (DistrictKind::EntertainmentComplex, DistrictKind::WaterEntertainmentComplex),
        (DistrictKind::StreetCarnival, DistrictKind::WaterStreetCarnival),
    ];
    {
        r.districts[preserve.index()].adjacent_appeal_yields=[
            (BuildingKind::Grove,2,3,Yields::whole(1,0,0,0,0,1)),
            (BuildingKind::Grove,4,100,Yields::whole(2,0,0,0,2,2)),
            (BuildingKind::Sanctuary,2,3,Yields::whole(0,0,1,1,0,0)),
            (BuildingKind::Sanctuary,4,100,Yields::whole(0,2,2,2,0,0)),
        ].into_iter().map(|(key,minimum,maximum,yields)|AdjacentAppealYield{building:key,minimum,maximum,yields}).collect();
    }
    let (complex, park) = exclusions[0];
    r.districts[hippodrome.index()].replaces = Some(complex);
    r.districts[hippodrome.index()].exclusive_with = Some(park);
    for (land, water) in exclusions {
        r.districts[land.index()].exclusive_with = Some(water);
        r.districts[water.index()].exclusive_with = Some(land);
    }
}
fn sea_wonder(key: &str) -> bool {
    matches!(
        key,
        "colossus"
            | "great_lighthouse"
            | "sydney_opera_house"
            | "venetian_arsenal"
            | "statue_liberty"
            | "golden_gate_bridge"
            | "torre_de_belem"
    )
}

fn terrain_mask(key: &str) -> u16 {
    match key {
        "alhambra" | "cristo_redentor" | "oracle" | "potala_palace" => {
            (1 << (Terrain::Desert as u8 + 8))
                | (1 << (Terrain::Grassland as u8 + 8))
                | (1 << (Terrain::Plains as u8 + 8))
                | (1 << (Terrain::Snow as u8 + 8))
                | (1 << (Terrain::Tundra as u8 + 8))
        }
        "bolshoi_theatre"
        | "broadway"
        | "colosseum"
        | "eiffel_tower"
        | "estadio_do_maracana"
        | "forbidden_city"
        | "great_library"
        | "hagia_sophia"
        | "stonehenge"
        | "kilwa_kisiwani"
        | "statue_of_zeus" => {
            (1 << (Terrain::Desert as u8))
                | (1 << (Terrain::Grassland as u8))
                | (1 << (Terrain::Plains as u8))
                | (1 << (Terrain::Snow as u8))
                | (1 << (Terrain::Tundra as u8))
        }
        "huey_teocalli" => 1 << Terrain::Coast as u8,
        k if sea_wonder(k) => 1 << (Terrain::Coast as u8),
        "oxford_university" | "terracotta_army" => {
            (1 << (Terrain::Grassland as u8)) | (1 << (Terrain::Plains as u8))
        }
        "jebel_barkal" => 1 << (Terrain::Desert as u8 + 8),
        "pyramids" | "petra" => 1 << (Terrain::Desert as u8),
        "amundsen_scott_research_station" => {
            (1 << (Terrain::Snow as u8 + 8)) | (1 << (Terrain::Snow as u8))
        }
        "university_sankore" => (1 << (Terrain::Desert as u8 + 8)) | (1 << (Terrain::Desert as u8)),
        "machu_picchu" => 1 << (Terrain::Mountain as u8),
        _ => 0,
    }
}

fn feature_mask(key: &str) -> u16 {
    match key {
        "chichen_itza" => 1 << Feature::Rainforest as u8,
        "mahabodhi_temple" => 1 << Feature::Woods as u8,
        "mont_st_michel" | "etemenanki" => {
            (1 << Feature::Floodplains as u8) | (1 << Feature::Marsh as u8)
        }
        "great_bath" => 1 << Feature::Floodplains as u8,
        _ => 0,
    }
}

// Buildings.ObsoleteEra is a configuration gate, independent of the
// era reached by research during a match.
fn wonder_obsolete(key: &str) -> Option<crate::Era> {
    use crate::Era::*;
    match key {
        "etemenanki" | "great_bath" | "hanging_gardens" | "oracle" | "pyramids" | "stonehenge"
        | "temple_artemis" => Some(Medieval),
        "apadana"
        | "colosseum"
        | "colossus"
        | "great_library"
        | "great_lighthouse"
        | "halicarnassus_mausoleum"
        | "jebel_barkal"
        | "machu_picchu"
        | "mahabodhi_temple"
        | "petra"
        | "statue_of_zeus"
        | "terracotta_army" => Some(Renaissance),
        "alhambra" | "angkor_wat" | "chichen_itza" | "hagia_sophia" | "huey_teocalli"
        | "kilwa_kisiwani" | "kotoku_in" | "meenakshi_temple" | "mont_st_michel"
        | "university_sankore" => Some(Industrial),
        "casa_de_contratacion"
        | "forbidden_city"
        | "great_zimbabwe"
        | "potala_palace"
        | "st_basils_cathedral"
        | "torre_de_belem"
        | "venetian_arsenal" => Some(Modern),
        "big_ben" | "bolshoi_theatre" | "hermitage" | "orszaghaz" | "oxford_university"
        | "panama_canal" | "ruhr_valley" => Some(Atomic),
        "broadway" | "cristo_redentor" | "eiffel_tower" | "golden_gate_bridge"
        | "statue_liberty" | "taj_mahal" => Some(Information),
        _ => None,
    }
}
