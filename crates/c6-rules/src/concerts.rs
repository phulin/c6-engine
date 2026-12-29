//! Stock venue and promotion data for the concert event.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Venue {
    Wonder,
    Arena,
    Theater,
    WaterPark,
    Spaceport,
    Campus,
    Harbor,
    Resort,
    Park,
    NaturalWonder,
}
impl Venue {
    pub(crate) fn stock(key: &str) -> Option<Self> {
        use Venue::*;
        Some(match key {
            "entertainment_complex" | "street_carnival" | "hippodrome" => Arena,
            "theater_square" | "acropolis" => Theater,
            "water_entertainment_complex" | "water_street_carnival" => WaterPark,
            "spaceport" => Spaceport,
            "campus" | "seowon" | "observatory" => Campus,
            "harbor" | "royal_navy_dockyard" | "cothon" => Harbor,
            _ => return None,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConcertEffect {
    Venue([Option<Venue>; 2], i32, i32),
    Share { range: u32, percent: i32 },
    Loyalty(i32),
    Gold(i32),
    Convert,
}
impl ConcertEffect {
    pub(crate) fn stock(key: &str) -> Option<Self> {
        use Venue::*;
        let venue = |a, b, n, t| Self::Venue([Some(a), b], n, t);
        Some(match key {
            "album_cover_art" => venue(Wonder, None, 1, 0),
            "arena_rock" => venue(Arena, None, 2, 0),
            "glam_rock" => venue(Theater, None, 2, 0),
            "reggae_rock" => venue(WaterPark, None, 2, 0),
            "music_festival" => venue(Park, Some(NaturalWonder), 1, 1000),
            "space_rock" => venue(Spaceport, Some(Campus), 1, 500),
            "surf_rock" => venue(Resort, Some(Harbor), 1, 500),
            "goes_to" => Self::Share {
                range: 10,
                percent: 50,
            },
            "indie" => Self::Loyalty(-40),
            "pop" => Self::Gold(25),
            "religious_rock" => Self::Convert,
            _ => return None,
        })
    }
}

/// Unit_RockbandResults_XP2 in draw order. The two highest results
/// increase both band level and promotion experience, with separate caps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConcertResult {
    pub stars: u8,
    pub threshold: i32,
    pub tourism_percent: i32,
    pub album_sales: i32,
    pub advances: bool,
    pub retires: bool,
}

impl ConcertResult {
    pub const MAX_LEVEL: i32 = 4;
    pub const MAX_PROMOTIONS: u8 = 4; // including the initial unit level
    pub const STOCK: [Self; 6] = [
        Self::row(6, 17, 200, 200, true, false),
        Self::row(5, 15, 0, 150, true, false),
        Self::row(4, 13, 150, 100, false, false),
        Self::row(3, 11, -25, 50, false, false),
        Self::row(2, 9, 100, 0, false, true),
        Self::row(1, 7, -25, 0, false, true),
    ];

    const fn row(
        stars: u8,
        threshold: i32,
        tourism_percent: i32,
        album_sales: i32,
        advances: bool,
        retires: bool,
    ) -> Self {
        Self {
            stars,
            threshold,
            tourism_percent,
            album_sales,
            advances,
            retires,
        }
    }
}
