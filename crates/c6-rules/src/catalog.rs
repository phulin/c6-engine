//! Stock Gathering Storm core ruleset builder.
//! Exposes `StockIds` with exact typed indices for fast lookups in tests,
//! map generation, and policies without ever comparing strings.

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
    BuildingKind, CivicKind, DistrictKind, GovernmentKind, ImprovementKind, PolicyKind,
    ProjectKind, PromotionKind, ResourceKind, TechKind, UnitKind, WonderKind, Yields,
};
use std::sync::{Arc, LazyLock};

mod ids;
pub use ids::StockIds;

fn terrain_mask(terrains: &[Terrain]) -> u8 {
    terrains.iter().fold(0u8, |m, &t| m | (1u8 << (t as u8)))
}

pub fn build_stock_rules() -> (Arc<CompiledRules>, StockIds) {
    build_stock_rules_with_content(Content::INSTALLED)
}

pub fn build_stock_rules_with_content(content: Content) -> (Arc<CompiledRules>, StockIds) {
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
    let mining = ids::tech(&r, "mining");
    let animal_husbandry = ids::tech(&r, "animal_husbandry");
    let computers = ids::tech(&r, "computers");
    let mathematics = ids::tech(&r, "mathematics");
    let printing = ids::tech(&r, "printing");
    let power_cells = ids::tech(&r, "advanced_power_cells");
    let fission = ids::tech(&r, "nuclear_fission");
    let fusion = ids::tech(&r, "nuclear_fusion");
    let mitigation = ids::civic(&r, "global_warming_mitigation");
    let mine = ids::improvement(&r, "mine");
    let camp = ids::improvement(&r, "camp");
    let feitoria = ids::improvement(&r, "feitoria");
    let coal = ids::resource(&r, "coal");
    let oil = ids::resource(&r, "oil");
    let uranium = ids::resource(&r, "uranium");
    let aluminum = ids::resource(&r, "aluminum");
    let city_center = ids::district(&r, "city_center");
    let spaceport = ids::district(&r, "spaceport");
    let monument = ids::building(&r, "monument");
    let coal_plant = ids::building(&r, "coal_power_plant");
    let oil_plant = ids::building(&r, "oil_power_plant");
    let nuclear_plant = ids::building(&r, "nuclear_power_plant");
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
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Combat,
            channel: Channel::CombatStrength,
            predicate: Predicate::Formation(rank),
            op: ModifierOp::Add(bonus),
        });
    }
    r.buildings[monument.index()].modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::LoyaltyPerTurn,
        predicate: Predicate::Always,
        op: ModifierOp::Add(1),
    });

    crate::units::install(&mut r);
    dedications::install(&mut r);
    let settler = ids::unit(&r, "settler");
    let spy = ids::unit(&r, "spy");
    r.improvements[feitoria.index()].exclusive_builder = Some(ids::unit(&r, "portuguese_nau"));
    crate::governance::populate(&mut r);
    let pyramids = ids::wonder(&r, "pyramids");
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
        ("earth_satellite", "Launch Earth Satellite", 900, "rocketry", SpaceProject::EarthSatellite),
        ("moon_landing", "Launch Moon Landing", 1500, "satellites", SpaceProject::MoonLanding),
        ("mars_colony", "Launch Mars Colony", 1800, "nanotechnology", SpaceProject::MarsColony),
        ("exoplanet", "Launch Exoplanet Expedition", 2100, "smart_materials", SpaceProject::Expedition),
    ];
    for (key, name, cost, tech, mission) in missions {
        r.projects.push(ProjectDef {
            once_per_player: true,
            prereq_tech: Some(ids::tech(&r, tech)),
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
            prereq_tech: Some(ids::tech(&r, "offworld_mission")),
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
            r.districts
                .iter()
                .find(|d| d.key == "industrial_zone")
                .unwrap()
                .kind,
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
    let ids = StockIds::resolve(&r);

    let gold = Yields::whole(0, 0, 1, 0, 0, 0);
    let culture = Yields::whole(0, 0, 0, 0, 1, 0);
    r.improvements[ids.pairidaeza.index()].district_yields = vec![
        (ids.city_center, gold),
        (ids.commercial_hub, gold),
        (ids.holy_site, culture),
        (ids.theater_square, culture),
    ];
    tiles::sites::install(&mut r, ids);
    crate::resources::install(&mut r, ids);
    tiles::builders::install(&mut r, ids);
    buildings::install(&mut r, ids);
    crate::boosts::install(&mut r, ids);
    r.villages = Some(crate::villages::Villages::stock(ids));
    r.camp_inspiration = Some(ids.c_military_tradition);
    crate::leaders::populate(&mut r, ids);
    global::city_states(&mut r, ids);
    suzerains::install(&mut r, ids);
    crate::wonders::populate(&mut r, ids);
    crate::great_people::actions::install(&mut r, ids);
    crate::opening::install(&mut r, ids);
    industries::install(&mut r, ids);
    (Arc::new(CompiledRules::new(r)), ids)
}

static STOCK: LazyLock<(Arc<CompiledRules>, StockIds)> = LazyLock::new(build_stock_rules);

pub fn stock_rules() -> (&'static Arc<CompiledRules>, StockIds) {
    (&STOCK.0, STOCK.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_catalog_compiles_and_indexes_modifiers() {
        let (rules, ids) = stock_rules();
        assert_eq!(rules.unit(ids.warrior).melee, 20);
        assert_eq!(rules.unit(ids.warrior).upgrade_to, Some(ids.swordsman));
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
