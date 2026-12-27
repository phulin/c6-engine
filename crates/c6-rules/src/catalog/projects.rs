//! Base district projects with the Gathering Storm yield overrides.
use super::*;

pub(super) fn district_activities(r: &mut Ruleset) {
    use GreatPersonClass::*;
    use ProjectYield::*;
    let mut add = |key: &str,
                   name: &str,
                   site: &str,
                   points: &[(GreatPersonClass, u8)],
                   activity: DistrictActivity| {
        let district = r
            .districts
            .iter()
            .find(|d| d.key == site)
            .expect("project prerequisite")
            .kind;
        r.projects.push(ProjectDef {
            collection_index: 0,
            prerequisite: None,
            aid_score: 0,
            competition: None,
            repair_outer_defenses: false,
            plant: None,
            prereq_civic: None,
            recapture: None,
            kind: ProjectKind::new(r.projects.len() as u16),
            key: key.into(),
            name: name.into(),
            district,
            cost: 25,
            progress_target_percent: Some(1500),
            activity: Some(DistrictActivity {
                points: points.to_vec(),
                points_target_percent: 800,
                ..activity
            }),
            once_per_player: false,
            citizen_pressure_q8: 0,
            completion_loyalty: 0,
            space: None,
            weapon: None,
            prereq_tech: None,
        });
    };
    let convert = |kind, rate| DistrictActivity {
        conversion: Some((kind, rate)),
        ..Default::default()
    };
    add(
        "encampment_training",
        "Encampment Training",
        "encampment",
        &[(General, 10)],
        convert(Gold, 15),
    );
    add(
        "harbor_shipping",
        "Harbor Shipping",
        "harbor",
        &[(Admiral, 10)],
        convert(Gold, 15),
    );
    add(
        "industrial_zone_logistics",
        "Industrial Zone Logistics",
        "industrial_zone",
        &[(Engineer, 10)],
        DistrictActivity {
            fully_powered: true,
            ..Default::default()
        },
    );
    add(
        "commercial_hub_investment",
        "Commercial Hub Investment",
        "commercial_hub",
        &[(Merchant, 10)],
        convert(Gold, 30),
    );
    add(
        "holy_site_prayers",
        "Holy Site Prayers",
        "holy_site",
        &[(Prophet, 10)],
        DistrictActivity {
            religious_pressure_percent: 100,
            ..convert(Faith, 15)
        },
    );
    add(
        "campus_research_grants",
        "Campus Research Grants",
        "campus",
        &[(Scientist, 10)],
        convert(Science, 15),
    );
    add(
        "theater_square_festival",
        "Theater Square Festival",
        "theater_square",
        &[(Writer, 5), (Artist, 5), (Musician, 5)],
        convert(Culture, 15),
    );
    for (key, site) in [
        ("carnival", "street_carnival"),
        ("water_carnival", "water_street_carnival"),
    ] {
        add(
            key,
            "Carnival",
            site,
            &[
                (Engineer, 5),
                (Merchant, 5),
                (Writer, 5),
                (Artist, 5),
                (Musician, 5),
            ],
            DistrictActivity {
                amenities: 1,
                ..Default::default()
            },
        );
    }
}

pub(super) fn power_plants(
    r: &mut Ruleset,
    center: DistrictKind,
    coal: BuildingKind,
    oil: BuildingKind,
    uranium: BuildingKind,
) {
    use PlantProject::*;
    for (key, name, cost, plant) in [
        (
            "convert_reactor_to_coal",
            "Convert to Coal Power",
            200,
            Convert {
                consume: [oil, uranium],
                create: coal,
            },
        ),
        (
            "convert_reactor_to_oil",
            "Convert to Oil Power",
            300,
            Convert {
                consume: [coal, uranium],
                create: oil,
            },
        ),
        (
            "convert_reactor_to_uranium",
            "Convert to Nuclear Power",
            400,
            Convert {
                consume: [coal, oil],
                create: uranium,
            },
        ),
        (
            "recommission_reactor",
            "Recommission Nuclear Reactor",
            400,
            Recommission(uranium),
        ),
    ] {
        add_plant(r, center, key, name, cost, plant);
    }
}

pub(super) fn decommission(
    r: &mut Ruleset,
    center: DistrictKind,
    coal: BuildingKind,
    oil: BuildingKind,
    nuclear: BuildingKind,
) {
    for (key, name, plant) in [
        (
            "decommission_coal_power_plant",
            "Decommission Coal Power Plant",
            coal,
        ),
        (
            "decommission_oil_power_plant",
            "Decommission Oil Power Plant",
            oil,
        ),
        (
            "decommission_nuclear_power_plant",
            "Decommission Nuclear Power Plant",
            nuclear,
        ),
    ] {
        add_plant(r, center, key, name, 400, PlantProject::Decommission(plant));
    }
}

fn add_plant(
    r: &mut Ruleset,
    center: DistrictKind,
    key: &str,
    name: &str,
    cost: i32,
    plant: PlantProject,
) {
    let (district, prereq_tech, competition) = match plant {
        PlantProject::Recommission(k) => (center, r.buildings[k.index()].prereq_tech, None),
        PlantProject::Convert { create, .. } => {
            let def = &r.buildings[create.index()];
            (def.district, def.prereq_tech, None)
        }
        PlantProject::Decommission(k) => (
            r.buildings[k.index()].district,
            None,
            Some((crate::CompetitionKind::ClimateAccords, 100)),
        ),
    };
    r.projects.push(ProjectDef {
        collection_index: 0,
        prerequisite: None,
        aid_score: 0,
        competition,
        repair_outer_defenses: false,
        plant: Some(plant),
        kind: ProjectKind::new(r.projects.len() as u16),
        key: key.into(),
        name: name.into(),
        cost,
        district,
        prereq_tech,
        prereq_civic: None,
        activity: None,
        progress_target_percent: None,
        once_per_player: false,
        citizen_pressure_q8: 0,
        completion_loyalty: 0,
        weapon: None,
        recapture: None,
        space: None,
    });
}

// XP2 Projects and ProjectPrereqs. Gaps are removed vanilla programs
// and the civilization-specific capital move.
pub(super) fn links(r: &mut Ruleset) {
    for (key, index, prerequisite) in [
        ("repair_outer_defenses", 1, None),
        ("earth_satellite", 2, None),
        ("moon_landing", 3, Some("earth_satellite")),
        ("manhattan_project", 7, None),
        ("operation_ivy", 8, Some("manhattan_project")),
        ("build_nuclear_device", 9, Some("manhattan_project")),
        ("build_thermonuclear_device", 10, Some("operation_ivy")),
        ("carnival", 11, None),
        ("encampment_training", 12, None),
        ("harbor_shipping", 13, None),
        ("industrial_zone_logistics", 14, None),
        ("commercial_hub_investment", 15, None),
        ("holy_site_prayers", 16, None),
        ("campus_research_grants", 17, None),
        ("theater_square_festival", 18, None),
        ("water_carnival", 19, None),
        ("bread_and_circuses", 20, None),
        ("water_bread_and_circuses", 21, None),
        ("cothon_capital_move", 22, None),
        ("carbon_recapture", 23, None),
        ("convert_reactor_to_coal", 24, None),
        ("convert_reactor_to_oil", 25, None),
        ("convert_reactor_to_uranium", 26, None),
        ("mars_colony", 27, Some("moon_landing")),
        ("exoplanet", 28, Some("mars_colony")),
        ("lagrange_laser", 29, Some("exoplanet")),
        ("terrestrial_laser", 30, Some("exoplanet")),
        ("send_aid", 31, None),
        ("train_athletes", 32, None),
        ("train_astronauts", 33, None),
        ("recommission_reactor", 34, None),
        ("decommission_coal_power_plant", 35, None),
        ("decommission_oil_power_plant", 36, None),
        ("decommission_nuclear_power_plant", 37, None),
    ] {
        let parent = prerequisite.map(|name| {
            r.projects
                .iter()
                .find(|p| p.key == name)
                .expect("project prerequisite")
                .kind
        });
        let Some(project) = r.projects.iter_mut().find(|p| p.key == key) else {
            continue;
        };
        project.collection_index = index;
        project.prerequisite = parent;
    }
    debug_assert!(r.projects.iter().all(|p| p.collection_index > 0));
}

pub(super) fn pressure(r: &mut Ruleset) {
    for (key, district_key) in [
        ("bread_and_circuses", "entertainment_complex"),
        ("water_bread_and_circuses", "water_entertainment_complex"),
    ] {
        let district = r
            .districts
            .iter()
            .find(|d| d.key == district_key)
            .expect("stock entertainment district")
            .kind;
        r.projects.push(ProjectDef {
            collection_index: 0,
            prerequisite: None,
            aid_score: 0,
            competition: None,
            repair_outer_defenses: false,
            plant: None,
            prereq_civic: None,
            recapture: None,
            activity: None,
            once_per_player: false,
            kind: ProjectKind::new(r.projects.len() as u16),
            key: key.into(),
            name: "Bread and Circuses".into(),
            district,
            cost: 25,
            progress_target_percent: Some(1500),
            citizen_pressure_q8: 256,
            completion_loyalty: 20,
            prereq_tech: None,
            weapon: None,
            space: None,
        });
    }
}

pub(super) fn cothon(r: &mut Ruleset, settler: UnitKind) {
    let d = r.districts.iter_mut().find(|d| d.key == "cothon").unwrap();
    for (channel, predicate, amount) in [
        (
            Channel::UnitProductionPercent,
            Predicate::UnitType(settler),
            50,
        ),
        (
            Channel::UnitProductionPercent,
            Predicate::UnitDomain(crate::Domain::Sea),
            50,
        ),
        (Channel::FriendlyNavalHealing, Predicate::Always, 100),
    ] {
        d.modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel,
            predicate,
            op: channel.scalar(amount),
        });
    }
    r.projects.push(ProjectDef {
        district: d.kind,
        kind: ProjectKind::new(r.projects.len() as u16),
        collection_index: 0,
        key: "cothon_capital_move".into(),
        name: "Move Capital".into(),
        cost: 100,
        progress_target_percent: Some(1500),
        once_per_player: false,
        prerequisite: None,
        prereq_tech: None,
        prereq_civic: None,
        competition: None,
        activity: None,
        recapture: None,
        plant: None,
        aid_score: 0,
        citizen_pressure_q8: 0,
        completion_loyalty: 0,
        repair_outer_defenses: false,
        weapon: None,
        space: None,
    });
}
