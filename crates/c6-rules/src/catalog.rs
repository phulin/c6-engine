//! Stock Gathering Storm core ruleset builder.

mod buildings;
mod dedications;
mod global;
mod industries;
mod projects;
mod suzerains;
mod tiles;
use crate::defs::*;
use crate::modifier::{Channel, CompiledRules, ModifierDef, ModifierOp, Predicate, TargetKind};
use c6_core::{
    BuildingKind, CivicKind, DistrictKind, ImprovementKind, ProjectKind, ResourceKind, TechKind,
    UnitKind, Yields,
};
use std::sync::OnceLock;

fn terrain_mask(terrains: &[Terrain]) -> u8 {
    terrains.iter().fold(0u8, |m, &t| m | (1u8 << (t as u8)))
}

fn compile(content: Content) -> CompiledRules {
    let mut r = Ruleset {
        content,
        name: "Gathering Storm Core".into(),
        boost_percent: 40,
        natural_wonders: crate::natural::SITES
            .into_iter()
            .map(|(name, site)| NaturalWonderDef {
                name: name.into(),
                volcano: site.eruption.is_some(),
                eruption: site.eruption,
                adjacent: site.adjacent,
                site,
            })
            .collect(),
        ..Ruleset::default()
    };

    global::install(&mut r);
    crate::governors::install(&mut r);
    crate::research::install(&mut r);
    global::tourism(&mut r);
    tiles::install(&mut r);
    crate::structures::install(&mut r);
    let mining = TechKind::Mining;
    let animal_husbandry = TechKind::AnimalHusbandry;
    let computers = TechKind::Computers;
    let mathematics = TechKind::Mathematics;
    let printing = TechKind::Printing;
    let power_cells = TechKind::AdvancedPowerCells;
    let fission = TechKind::NuclearFission;
    let fusion = TechKind::NuclearFusion;
    let mitigation = CivicKind::GlobalWarmingMitigation;
    let mine = ImprovementKind::Mine;
    let camp = ImprovementKind::Camp;
    let feitoria = ImprovementKind::Feitoria;
    let coal = ResourceKind::Coal;
    let oil = ResourceKind::Oil;
    let uranium = ResourceKind::Uranium;
    let aluminum = ResourceKind::Aluminum;
    let city_center = DistrictKind::CityCenter;
    let spaceport = DistrictKind::Spaceport;
    let monument = BuildingKind::Monument;
    let coal_plant = BuildingKind::CoalPowerPlant;
    let oil_plant = BuildingKind::OilPowerPlant;
    let nuclear_plant = BuildingKind::NuclearPowerPlant;
    for (kind, fuel, output_per_fuel) in [
        (coal_plant, coal, 4),
        (oil_plant, oil, 4),
        (nuclear_plant, uranium, 16),
    ] {
        r.buildings[kind.index()].plant = Some(PowerPlant {
            reactor: kind == nuclear_plant,
            fuel,
            output_per_fuel,
            range: 6,
        });
    }
    r.global_modifiers.extend([
        // Mathematics checks the unit's native domain, including civilian Admirals.
        ModifierDef {
            target: TargetKind::Unit,
            channel: Channel::MovementAllowance,
            predicate: Predicate::All(vec![
                Predicate::UnitDomain(Domain::Sea),
                Predicate::HasTech(mathematics),
            ]),
            op: ModifierOp::Add(1),
        },
        ModifierDef {
            target: TargetKind::Player,
            channel: Channel::UnitCo2Reduction,
            predicate: Predicate::HasTech(power_cells),
            op: ModifierOp::AddPercent(50),
        },
        ModifierDef {
            target: TargetKind::Player,
            channel: Channel::StrengthPerVisibilityLevel,
            predicate: Predicate::Always,
            op: ModifierOp::Add(3),
        },
        ModifierDef {
            target: TargetKind::Player,
            channel: Channel::DiplomaticVisibility,
            predicate: Predicate::HasTech(printing),
            op: ModifierOp::Add(1),
        },
    ]);
    for (rank, bonus) in [
        (MilitaryFormation::Corps, 10),
        (MilitaryFormation::Army, 17),
    ] {
        for (channel, amount) in [
            (Channel::FormationStrength, bonus),
            (Channel::BombardFormationStrength, bonus),
            (Channel::AntiAirStrength, 7),
        ] {
            r.global_modifiers.push(ModifierDef::new(
                TargetKind::Unit,
                channel,
                Predicate::Formation(rank),
                ModifierOp::Add(amount),
            ));
        }
    }
    r.buildings[monument.index()].modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::LoyaltyPerTurn,
        predicate: Predicate::Always,
        op: ModifierOp::Add(1),
    });

    crate::units::install(&mut r);
    dedications::install(&mut r);
    let settler = UnitKind::Settler;
    let spy = UnitKind::Spy;
    r.improvements[feitoria.index()].exclusive_builder = Some(UnitKind::PortugueseNau);
    crate::governance::populate(&mut r);
    let pyramids = c6_core::WonderKind::Pyramids;
    r.wonders[pyramids.index()].modifiers.push(ModifierDef {
        target: TargetKind::Player,
        channel: Channel::BuilderCharges,
        predicate: Predicate::Always,
        op: ModifierOp::Add(1),
    });

    crate::promotions::populate(&mut r);
    // Keep the original project IDs stable for queued orders in saved matches.
    #[rustfmt::skip]
    let missions = [
        ("earth_satellite", "Launch Earth Satellite", 900, TechKind::Rocketry, SpaceProject::EarthSatellite),
        ("moon_landing", "Launch Moon Landing", 1500, TechKind::Satellites, SpaceProject::MoonLanding),
        ("mars_colony", "Launch Mars Colony", 1800, TechKind::Nanotechnology, SpaceProject::MarsColony),
        ("exoplanet", "Launch Exoplanet Expedition", 2100, TechKind::SmartMaterials, SpaceProject::Expedition),
    ];
    for (key, name, cost, tech, mission) in missions {
        r.projects.push(ProjectDef {
            once_per_player: true,
            prereq_tech: Some(tech),
            space: Some(mission),
            ..projects::base(r.projects.len(), key, name, spaceport, cost)
        });
    }
    for (device, tech_key, unlock, name, build, title, cost) in [
        (
            Device::Nuclear,
            fission,
            "manhattan_project",
            "Manhattan Project",
            "build_nuclear_device",
            "Build Nuclear Device",
            800,
        ),
        (
            Device::Thermonuclear,
            fusion,
            "operation_ivy",
            "Operation Ivy",
            "build_thermonuclear_device",
            "Build Thermonuclear Device",
            1000,
        ),
    ] {
        let prereq_tech = Some(tech_key);
        for (key, name, cost, weapon) in [
            (unlock, name, 1000, WeaponProject::Unlock(device)),
            (build, title, cost, WeaponProject::Produce(device, uranium)),
        ] {
            r.projects.push(ProjectDef {
                once_per_player: matches!(weapon, WeaponProject::Unlock(_)),
                prereq_tech,
                weapon: Some(weapon),
                ..projects::base(r.projects.len(), key, name, city_center, cost)
            });
        }
    }
    #[rustfmt::skip]
    let stations = [
        ("lagrange_laser", "Lagrange Laser Station", SpaceProject::LagrangeLaser(aluminum)),
        ("terrestrial_laser", "Terrestrial Laser Station", SpaceProject::TerrestrialLaser),
    ];
    for (key, name, space) in stations {
        r.projects.push(ProjectDef {
            prereq_tech: Some(TechKind::OffworldMission),
            space: Some(space),
            ..projects::base(r.projects.len(), key, name, spaceport, 600)
        });
    }
    projects::pressure(&mut r);
    projects::district_activities(&mut r);
    r.projects.push(ProjectDef {
        prereq_civic: Some(mitigation),
        recapture: Some((50_000, 30)),
        ..projects::base(
            r.projects.len(),
            "carbon_recapture",
            "Carbon Recapture",
            c6_core::DistrictKind::IndustrialZone,
            400,
        )
    });
    projects::power_plants(&mut r, city_center, coal_plant, oil_plant, nuclear_plant);
    r.projects.push(ProjectDef {
        repair_outer_defenses: true,
        ..projects::base(
            r.projects.len(),
            "repair_outer_defenses",
            "Repair Outer Defenses",
            city_center,
            0,
        )
    });
    for (key, name, district, competition, aid_score) in [
        (
            "train_athletes",
            "Train Athletes",
            city_center,
            Some((crate::CompetitionKind::WorldGames, 50)),
            0,
        ),
        (
            "train_astronauts",
            "Train Astronauts",
            spaceport,
            Some((crate::CompetitionKind::SpaceStation, 30)),
            0,
        ),
        ("send_aid", "Send Aid", city_center, None, 200),
    ] {
        r.projects.push(ProjectDef {
            aid_score,
            competition,
            ..projects::base(r.projects.len(), key, name, district, 200)
        });
    }
    projects::decommission(&mut r, city_center, coal_plant, oil_plant, nuclear_plant);
    projects::cothon(&mut r, settler);
    projects::links(&mut r);
    crate::beliefs::populate(&mut r);
    global::espionage(&mut r, computers, spy);
    // Existing saves contain archaeology resources immediately after
    // the original catalog. Append new resources without renumbering them.
    crate::archaeology::install(&mut r);
    tiles::production_resources(&mut r, mine, camp, mining, animal_husbandry);

    let gold = Yields::whole(0, 0, 1, 0, 0, 0);
    let culture = Yields::whole(0, 0, 0, 0, 1, 0);
    r.improvements[ImprovementKind::Pairidaeza.index()].district_yields = vec![
        (DistrictKind::CityCenter, gold),
        (DistrictKind::CommercialHub, gold),
        (DistrictKind::HolySite, culture),
        (DistrictKind::TheaterSquare, culture),
    ];
    tiles::sites::install(&mut r);
    crate::resources::install(&mut r);
    tiles::builders::install(&mut r);
    buildings::install(&mut r);
    crate::boosts::install(&mut r);
    r.villages = Some(crate::villages::Villages::stock());
    r.camp_inspiration = Some(CivicKind::MilitaryTradition);
    crate::leaders::populate(&mut r);
    global::city_states(&mut r);
    suzerains::install(&mut r);
    crate::wonders::populate(&mut r);
    crate::great_people::actions::install(&mut r);
    crate::opening::install(&mut r);
    industries::install(&mut r);
    r.projects.push(ProjectDef {
        progress_target_percent: Some(1500),
        collection_index: 38,
        ..projects::base(
            r.projects.len(),
            "court_festival",
            "Court Festival",
            DistrictKind::TheaterSquare,
            65,
        )
    });
    CompiledRules::new(r)
}

impl Content {
    const fn flags(self) -> [bool; 11] {
        let Self {
            vikings,
            australia,
            khmer_indonesia,
            rise_and_fall,
            monopolies,
            ethiopia,
            maya_gran_colombia,
            babylon,
            vietnam_kublai_khan,
            teddy_personas,
            leader_pass,
        } = self;
        [
            vikings,
            australia,
            khmer_indonesia,
            rise_and_fall,
            monopolies,
            ethiopia,
            maya_gran_colombia,
            babylon,
            vietnam_kublai_khan,
            teddy_personas,
            leader_pass,
        ]
    }

    /// Compile only selections actually used by generated or restored matches.
    pub fn compiled(self) -> &'static CompiledRules {
        const COUNT: usize = 1 << Content::INSTALLED.flags().len();
        static RULES: [OnceLock<Box<CompiledRules>>; COUNT] = [const { OnceLock::new() }; COUNT];
        let index = self
            .flags()
            .into_iter()
            .fold(0usize, |mask, flag| (mask << 1) | flag as usize);
        RULES[index].get_or_init(|| Box::new(compile(self)))
    }
}

pub fn stock_rules() -> &'static CompiledRules {
    Content::INSTALLED.compiled()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_preserve_definition_ids() {
        use c6_core::*;
        for mask in 0..32 {
            let content = Content {
                monopolies: mask & 1 != 0,
                ethiopia: mask & 2 != 0,
                maya_gran_colombia: mask & 4 != 0,
                babylon: mask & 8 != 0,
                vietnam_kublai_khan: mask & 16 != 0,
                ..Default::default()
            };
            let rules = compile(content);
            macro_rules! check {
                ($kind:ident, $table:ident, $id:ident) => {
                    assert_eq!(rules.$table.len(), $kind::ALL.len());
                    for &kind in $kind::ALL {
                        let row = &rules.$table[kind.index()];
                        assert_eq!(row.$id, kind);
                        assert_eq!(row.key, kind.key());
                    }
                };
            }
            check!(UnitKind, units, kind);
            check!(DistrictKind, districts, kind);
            check!(BuildingKind, buildings, kind);
            check!(ImprovementKind, improvements, kind);
            check!(ResourceKind, resources, kind);
            check!(TechKind, techs, kind);
            check!(CivicKind, civics, kind);
            check!(PolicyKind, policies, kind);
            check!(GovernmentKind, governments, kind);
            check!(WonderKind, wonders, kind);
            check!(PromotionKind, promotions, kind);
            check!(ProjectKind, projects, kind);
            check!(BeliefId, beliefs, id);
            assert_eq!(rules.natural_wonders.len(), NaturalWonderKind::ALL.len());
            for &kind in NaturalWonderKind::ALL {
                assert_eq!(rules.natural_wonders[kind.index()].name, kind.key());
            }
            assert_eq!(rules.industry.is_some(), content.monopolies);
            assert_eq!(
                rules.available_projects().count(),
                35 + if content.monopolies {
                    27 + usize::from(content.maya_gran_colombia)
                } else {
                    0
                }
            );
        }
    }

    #[test]
    fn stock_catalog_compiles_and_indexes_modifiers() {
        let rules = stock_rules();
        assert_eq!(rules.unit(UnitKind::Warrior).melee, 20);
        assert_eq!(
            rules.unit(UnitKind::Warrior).upgrade_to,
            Some(UnitKind::Swordsman)
        );
        assert!(
            !rules
                .modifiers
                .slice(TargetKind::Combat, Channel::CombatStrength)
                .is_empty()
        );
        assert!(
            !rules
                .modifiers
                .slice(TargetKind::City, Channel::YieldFlat)
                .is_empty()
        );
    }
}
