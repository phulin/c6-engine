//! StartEras parameters and typed starting-unit, building and boost rows.
use crate::{Difficulty, Era, FoundingGrants, Ruleset};
use c6_core::{BuildingKind, CivicKind, TechKind, UnitKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug)]
pub struct Settlement {
    pub population: u16,
    pub amenities: i32,
    pub housing: i32,
}
#[derive(Clone, Copy, Debug)]
pub struct Opening {
    pub gold: i32,
    pub faith: i32,
    pub victory_points: i32,
    pub capital: Settlement,
    pub other: Settlement,
    pub growth: i32,
    production: i32,
    district: i32,
    pub melee: [i16; 2],
    pub ranged: i16,
    pub extra_tiles: u8,
}
impl Era {
    /// The stock configuration validator uses the first row for unknown starts.
    pub const fn start(self) -> Self {
        if matches!(self, Self::Future) {
            Self::Ancient
        } else {
            self
        }
    }
    pub const fn opening(self) -> Opening {
        let i = self.start() as usize;
        let (
            gold,
            faith,
            victory_points,
            capital,
            other,
            growth,
            production,
            district,
            melee,
            ranged,
        ) = [
            (10, 0, 0, (1, 0, 0), (1, 0, 0), 0, 0, 0, [20, 25], 0),
            (110, 10, 0, (4, 1, 2), (1, 0, 0), 10, 0, 20, [35, 40], 0),
            (210, 20, 0, (4, 1, 2), (2, 0, 1), 10, 10, 40, [35, 35], 25),
            (250, 20, 0, (7, 3, 5), (2, 0, 1), 20, 10, 60, [50, 50], 40),
            (360, 400, 4, (7, 3, 5), (4, 1, 2), 20, 20, 80, [50, 50], 40),
            (
                485,
                800,
                6,
                (10, 4, 8),
                (4, 0, 2),
                30,
                20,
                100,
                [50, 50],
                60,
            ),
            (
                550,
                1600,
                10,
                (10, 4, 8),
                (6, 2, 4),
                30,
                30,
                120,
                [70, 70],
                60,
            ),
            (
                710,
                2400,
                14,
                (13, 6, 11),
                (6, 2, 4),
                40,
                30,
                140,
                [70, 70],
                75,
            ),
        ][i];
        Opening {
            gold,
            faith,
            victory_points,
            capital: Settlement {
                population: capital.0,
                amenities: capital.1,
                housing: capital.2,
            },
            other: Settlement {
                population: other.0,
                amenities: other.1,
                housing: other.2,
            },
            growth,
            production,
            district,
            melee,
            ranged,
            extra_tiles: i as u8,
        }
    }
}
impl Opening {
    pub fn settlement(self, first: bool) -> Settlement {
        if first { self.capital } else { self.other }
    }
    /// Start-era factors use Q8 division after game speed. District rates
    /// reach 100% at Modern and exceed it thereafter, floored at one.
    pub fn production_cost(self, cost: i32) -> i32 {
        cost * ((100 - self.production) * 256 / 100) / 256
    }
    pub fn district_cost(self, cost: i32) -> i32 {
        (cost * ((100 - self.district) * 256 / 100) / 256).max(1)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StartRows {
    pub techs: Vec<TechKind>,
    pub civics: Vec<CivicKind>,
    pub buildings: Vec<BuildingKind>,
    /// Base settlers, forced-alternate recon, combat unit at the start location.
    settlers: u8,
    recon: (UnitKind, u8),
    combat: (UnitKind, u8),
    bonus: UnitKind,
    guard: Option<(UnitKind, u8)>,
    minor: [UnitKind; 3],
}
impl StartRows {
    pub fn units(
        &self,
        era: Era,
        difficulty: Difficulty,
        human: bool,
        minor: bool,
    ) -> (FoundingGrants, [(UnitKind, u8, bool); 5]) {
        use Era::*;
        let mut grants = FoundingGrants::default();
        if minor {
            let [first, last, extra] = self.minor;
            grants.traders = u8::from(era >= Industrial);
            let n = (difficulty as u8).saturating_sub(Difficulty::King as u8);
            let mut rows = [
                (UnitKind::Settler, 1, false),
                (UnitKind::Builder, u8::from(era >= Medieval), true),
                (first, 1, true),
                (last, 1, true),
                (extra, n, true),
            ];
            if era == Classical {
                rows.swap(3, 4)
            }
            return (grants, rows);
        }
        let (warriors, ai) = difficulty.ancient_major(human);
        grants = ai;
        if era >= Medieval {
            grants.builders += self.settlers;
            grants.guards = self.settlers;
            grants.traders = if era >= Modern { 2 } else { 1 };
        }
        (
            grants,
            [
                (UnitKind::Settler, self.settlers, false),
                (UnitKind::Builder, u8::from(era == Classical), false),
                (self.recon.0, self.recon.1, true),
                (self.combat.0, self.combat.1, false),
                (self.bonus, warriors - 1, true),
            ],
        )
    }
    /// XP2's two-entry unsigned hash table visits Settler before Builder.
    /// With the additional Trader and guard rows, five buckets are active.
    /// A newly inserted guard in bucket zero precedes the Trader there.
    pub fn spend(&self, g: &mut FoundingGrants) -> [Option<UnitKind>; 4] {
        fn take(k: UnitKind, n: &mut u8) -> Option<UnitKind> {
            *n = n.checked_sub(1)?;
            Some(k)
        }
        let settler = take(UnitKind::Settler, &mut g.settlers);
        let trader = take(UnitKind::Trader, &mut g.traders);
        let builder = take(UnitKind::Builder, &mut g.builders);
        let guard = self.guard.and_then(|(k, _)| take(k, &mut g.guards));
        match self.guard.map(|(_, bucket)| bucket) {
            Some(0) => [settler, guard, trader, builder],
            Some(1) => [settler, trader, guard, builder],
            _ => [settler, trader, builder, guard],
        }
    }
}

pub(crate) fn install(r: &mut Ruleset) {
    use Era::*;
    let u = |key: &str| r.units.iter().find(|d| d.key == key).unwrap().kind;
    let (war, spear, scout, sword) = (
        UnitKind::Warrior,
        UnitKind::Spearman,
        UnitKind::Scout,
        UnitKind::Swordsman,
    );
    let (pike, cross, skirm, shot, musket) = (
        u("pikeman"),
        u("crossbowman"),
        u("skirmisher"),
        u("pike_and_shot"),
        u("musketman"),
    );
    let (ranger, field, at, infantry, gun) = (
        u("ranger"),
        u("field_cannon"),
        u("at_crew"),
        u("infantry"),
        u("machine_gun"),
    );
    #[rustfmt::skip]
    let rows=[
        (Ancient,1,(war,1),(war,0),war,None,[war,war,war],"","",""),
        (Classical,1,(scout,1),(spear,1),spear,None,[war,spear,war],"celestial_navigation horseback_riding iron_working","drama_and_poetry political_philosophy",""),
        (Medieval,2,(scout,1),(UnitKind::Archer,1),spear,Some((spear,3)),[spear,UnitKind::Archer,sword],"military_tactics apprenticeship education","naval_tradition feudalism","monument"),
        (Renaissance,2,(skirm,2),(cross,1),pike,Some((pike,0)),[pike,cross,sword],"cartography mass_production banking","humanism diplomatic_service mercantilism the_enlightenment","granary library shrine ancient_walls grove"),
        (Industrial,2,(skirm,2),(cross,2),shot,Some((shot,0)),[shot,cross,musket],"scientific_theory ballistics military_science rifling","colonialism nationalism","arena lighthouse market temple amphitheater consulate"),
        (Modern,3,(ranger,3),(field,2),ranger,Some((shot,0)),[shot,field,musket],"flight replaceable_parts steel refining","mobilization","medieval_walls university workshop"),
        (Atomic,3,(ranger,3),(field,3),at,Some((at,1)),[infantry,field,infantry],"combined_arms plastics computers","","renaissance_walls bank shipyard chancery"),
        (Information,4,(u("spec_ops"),3),(gun,3),at,Some((at,1)),[infantry,gun,infantry],"guidance_systems","","sewer zoo ferris_wheel aquarium"),
    ];
    for (era, settlers, recon, combat, bonus, guard, minor, techs, civics, buildings) in rows {
        assert_eq!(era as usize, r.starts.len());
        r.starts.push(StartRows {
            settlers,
            recon,
            combat,
            bonus,
            guard,
            minor,
            techs: techs
                .split_whitespace()
                .map(|k| r.techs.iter().find(|d| d.key == k).unwrap().kind)
                .collect(),
            civics: civics
                .split_whitespace()
                .map(|k| r.civics.iter().find(|d| d.key == k).unwrap().kind)
                .collect(),
            buildings: buildings
                .split_whitespace()
                .filter(|k| r.content.ethiopia || !matches!(*k, "consulate" | "chancery"))
                .filter(|k| r.content.vietnam_kublai_khan || *k != "grove")
                .map(|k| r.buildings.iter().find(|d| d.key == k).unwrap().kind)
                .collect(),
        });
    }
}
