use super::*;
use c6_core::{DistrictKind, ProjectKind};

// Base Projects + XP2 ProjectPrereqs, Technologies and TechnologyRandomCosts.
// The two Future unlocks draw their parents at match creation.
#[test]
fn stock_space_race_links_and_future_unlocks() {
    let r = c6_rules::stock_rules();
    let port = r.district(DistrictKind::Spaceport);
    assert_eq!(
        (port.prereq_tech, port.cost, port.hills),
        (Some(c6_core::TechKind::Rocketry), 1800, Some(false))
    );
    let sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let v = PlayerView::from_simulator(&sim, ROME).unwrap();
    for (stage, kind, parent, unlock, cost) in [
        (0, ProjectKind::EarthSatellite, None, "rocketry", 900),
        (
            1,
            ProjectKind::MoonLanding,
            Some(ProjectKind::EarthSatellite),
            "satellites",
            1500,
        ),
        (
            2,
            ProjectKind::MarsColony,
            Some(ProjectKind::MoonLanding),
            "nanotechnology",
            1800,
        ),
        (
            3,
            ProjectKind::Exoplanet,
            Some(ProjectKind::MarsColony),
            "smart_materials",
            2100,
        ),
        (
            4,
            ProjectKind::LagrangeLaser,
            Some(ProjectKind::Exoplanet),
            "offworld_mission",
            600,
        ),
        (
            4,
            ProjectKind::TerrestrialLaser,
            Some(ProjectKind::Exoplanet),
            "offworld_mission",
            600,
        ),
    ] {
        let p = r.project(kind);
        assert_eq!(
            (p.district, p.cost, p.prerequisite),
            (DistrictKind::Spaceport, cost, parent)
        );
        assert_eq!(p.space.unwrap().required_stage(), stage);
        assert_eq!(p.once_per_player, stage < 4);
        let tech = r.tech(p.prereq_tech.unwrap());
        assert_eq!(tech.key, unlock);
        let node = sim.state().technology_node(tech);
        let fixed: &[&str] = match stage {
            0 => &["radio", "chemistry"],
            1 => &["advanced_flight", "rocketry"],
            2 => &["composites"],
            _ => {
                assert!(v.technology_node(tech.kind).is_none());
                assert!(!node.prereqs.is_empty());
                if stage == 3 {
                    assert!(matches!(node.cost, 2200 | 2300));
                } else {
                    assert_eq!(node.cost, 2500);
                }
                let previous = r
                    .techs
                    .iter()
                    .map(|d| sim.state().technology_node(d).cost)
                    .filter(|&x| x < node.cost)
                    .max()
                    .unwrap();
                assert!(
                    node.prereqs
                        .iter_ones()
                        .all(|n| sim.state().technology_node(&r.techs[n]).cost == previous)
                );
                continue;
            }
        };
        assert_eq!(node.cost, [1480, 1850, 2155][stage as usize]);
        assert_eq!(node.prereqs.count() as usize, fixed.len());
        assert!(
            node.prereqs
                .iter_ones()
                .all(|n| fixed.contains(&r.techs[n].key.as_str()))
        );
    }
}
