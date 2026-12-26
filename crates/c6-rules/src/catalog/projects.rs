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
