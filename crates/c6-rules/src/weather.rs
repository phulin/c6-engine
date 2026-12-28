//! Stock global weather events. Per-map weighting uses Standard's 84×54
//! dimensions and integer truncation before applying the temperature factor.
use crate::{
    Terrain,
    disasters::{Intensity, Severity, Source},
};
use c6_core::Direction;

#[derive(Clone, Copy, Debug)]
pub struct Weather {
    pub source: Source,
    pub severity: Severity,
    pub frequency: [u32; 5],
    pub hexes: u8,
    pub duration: u32,
    pub increase: u32,
    /// Improvement destroyed, improvement pillaged, district pillaged,
    /// building pillaged, population, civilians, land units, naval units.
    pub damage: [u32; 8],
    pub gains: [u32; 2],
}

impl Weather {
    pub fn weight(self, intensity: Intensity, plots: u32, warming: f32) -> u32 {
        let base = self.frequency[intensity as usize] * 10 * plots / (84 * 54);
        base.saturating_add_signed(((base * self.increase) as f32 * warming) as i32 / 100)
    }
    pub fn terrain(self, terrain: Terrain) -> bool {
        match self.source {
            Blizzard => matches!(terrain, Terrain::Snow | Terrain::Tundra),
            Dust => terrain == Terrain::Desert,
            Tornado | Drought => matches!(terrain, Terrain::Plains | Terrain::Grassland),
            Hurricane => terrain == Terrain::Ocean,
            _ => false,
        }
    }
    pub fn lowland_override(self, row: usize) -> bool {
        self.source == Hurricane && (row == 2 || row == 1 && self.severity == Major)
    }
}

use Severity::*;
use Source::*;

const fn storm(
    source: Source,
    severity: Severity,
    frequency: [u32; 5],
    hexes: u8,
    damage: [u32; 8],
    gains: [u32; 2],
) -> Weather {
    Weather {
        source,
        severity,
        frequency,
        hexes,
        duration: 3,
        increase: if matches!(severity, Extreme) { 50 } else { 0 },
        damage,
        gains,
    }
}
#[rustfmt::skip]
pub const STORMS:[Weather;8]=[
    storm(Blizzard,Major,[2,5,8,10,5],7,[25,50,15,40,0,0,0,0],[10,0]),
    storm(Blizzard,Extreme,[0,1,2,5,10],19,[50,100,50,100,15,20,100,60],[20,0]),
    storm(Dust,Major,[2,5,8,10,5],3,[35,75,20,60,0,0,0,0],[10,20]),
    storm(Dust,Extreme,[0,1,2,5,10],7,[75,100,75,100,20,20,100,60],[20,30]),
    storm(Tornado,Major,[4,10,15,20,10],1,[35,75,20,60,0,0,0,0],[0,0]),
    storm(Tornado,Extreme,[0,2,3,10,20],3,[75,100,75,100,20,20,100,100],[0,0]),
    storm(Hurricane,Major,[4,10,15,20,10],7,[25,50,15,40,0,0,0,60],[30,0]),
    storm(Hurricane,Extreme,[0,2,3,10,20],19,[50,100,50,100,15,20,100,100],[45,15]),
];

#[rustfmt::skip]
pub const DROUGHTS:[Weather;2]=[
    Weather{source:Drought,severity:Minor,frequency:[6,15,23,30,15],hexes:7,duration:5,increase:0,damage:[0,100,0,0,0,0,0,0],gains:[0,0]},
    Weather{source:Drought,severity:Major,frequency:[0,3,5,15,30],hexes:7,duration:10,increase:50,damage:[30,100,0,0,0,0,0,0],gains:[0,0]},
];

/// Both bands contribute their rows at shared boundaries.
pub fn winds(latitude: i32) -> impl Iterator<Item = (Direction, u32)> + Clone {
    use Direction::*;
    #[rustfmt::skip]
    const BANDS:&[(i32,i32,&[(Direction,u32)])]=&[
        (60,90,&[(NorthWest,1),(West,2),(SouthWest,2)]),
        (30,60,&[(NorthEast,2),(East,2),(SouthEast,1)]),
        (5,30,&[(NorthWest,2),(West,2),(SouthWest,1)]),
        (0,5,&[(NorthWest,1),(West,1)]),
        (-5,0,&[(West,1),(SouthWest,1)]),
        (-30,-5,&[(NorthWest,1),(West,2),(SouthWest,2)]),
        (-60,-30,&[(NorthEast,1),(East,2),(SouthEast,2)]),
        (-90,-60,&[(NorthWest,2),(West,2),(SouthWest,1)]),
    ];
    BANDS
        .iter()
        .filter(move |&&(a, b, _)| a <= latitude && latitude <= b)
        .flat_map(|(_, _, dirs)| dirs.iter().copied())
}
