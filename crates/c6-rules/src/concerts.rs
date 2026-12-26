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
            "entertainment_complex" | "street_carnival" => Arena,
            "theater_square" | "acropolis" => Theater,
            "water_entertainment_complex" | "water_street_carnival" => WaterPark,
            "spaceport" => Spaceport,
            "campus" => Campus,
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
