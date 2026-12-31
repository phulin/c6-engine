//! XP2 start biases, one entry per stock row. Even multiple rows for
//! the same type and tier contribute separate draws to the tier lottery.
use crate::{CityState, Civilization, Feature, Ruleset, Terrain};
use c6_core::ResourceKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preference {
    Resource(ResourceKind),
    Vegetation(Feature),
    Floodplain(Terrain),
    Flat(Terrain),
    Hill(Terrain),
    Mountain(Terrain),
    River,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    pub ocean: bool,
    pub rows: Vec<(u8, Preference)>,
}

impl Start {
    pub fn minor(c: CityState) -> Self {
        use CityState::*;
        use Preference::*;
        let rows = match c {
            Mogadishu | NanMadol => vec![(1, Flat(Terrain::Coast))],
            Nazca => vec![(1, Flat(Terrain::Desert))],
            RapaNui => vec![(1, Vegetation(Feature::Volcano)), (1, Flat(Terrain::Coast))],
            _ => vec![],
        };
        Self { rows, ocean: false }
    }
    pub(crate) fn major(r: &Ruleset, c: Civilization) -> Self {
        use Civilization::*;
        use Feature::{Rainforest, Woods};
        use Preference::*;
        use Terrain::*;
        let resource =
            |key: &str| Resource(r.resources.iter().find(|v| v.key == key).unwrap().kind);
        let rows = match c {
            America if r.content.teddy_personas => vec![
                (3, Preference::Mountain(Grassland)),
                (3, Preference::Mountain(Plains)),
                (5, Preference::Mountain(Desert)),
                (5, Preference::Mountain(Tundra)),
            ],
            Ethiopia => [Desert, Grassland, Plains, Tundra]
                .map(|t| (2, Hill(t)))
                .to_vec(),
            Australia => vec![
                (2, Flat(Coast)),
                (5, resource("cattle")),
                (5, resource("horses")),
                (5, resource("sheep")),
            ],
            Vietnam => vec![
                (1, Vegetation(Rainforest)),
                (1, Vegetation(Woods)),
                (1, Vegetation(Feature::Marsh)),
            ],
            Brazil => vec![(2, Vegetation(Rainforest))],
            Canada => vec![
                (1, Flat(Tundra)),
                (1, Hill(Tundra)),
                (5, Flat(Snow)),
                (5, Hill(Snow)),
            ],
            Egypt => vec![
                (2, Floodplain(Desert)),
                (2, Floodplain(Grassland)),
                (2, Floodplain(Plains)),
                (5, River),
            ],
            England => vec![
                (3, Flat(Coast)),
                (5, resource("coal")),
                (5, resource("iron")),
            ],
            Portugal => vec![(1, Flat(Coast))],
            Babylon | France | Sumeria | Khmer => vec![(3, River)],
            Gaul => [
                "copper", "diamonds", "jade", "mercury", "salt", "silver", "iron",
            ]
            .map(|k| (2, resource(k)))
            .to_vec(),
            Germany => vec![(5, River)],
            Greece | Korea => vec![
                (3, Hill(Desert)),
                (3, Hill(Grassland)),
                (3, Hill(Plains)),
                (3, Hill(Tundra)),
            ],
            Hungary => vec![(3, River), (5, Vegetation(Feature::GeothermalFissure))],
            Inca => vec![
                (2, Preference::Mountain(Desert)),
                (2, Preference::Mountain(Grassland)),
                (2, Preference::Mountain(Plains)),
                (5, Preference::Mountain(Tundra)),
                (5, Preference::Mountain(Snow)),
            ],
            Indonesia | Phoenicia => vec![(2, Flat(Coast))],
            Japan => vec![(3, Flat(Coast))],
            Kongo => vec![(2, Vegetation(Rainforest)), (2, Vegetation(Woods))],
            Maya => {
                let mut rows = vec![
                    (1, Flat(Grassland)),
                    (1, Flat(Plains)),
                    (1, Hill(Grassland)),
                    (1, Hill(Plains)),
                ];
                rows.extend(
                    [
                        "citrus", "coffee", "cocoa", "cotton", "dyes", "silk", "spices", "sugar",
                        "tea", "tobacco", "wine", "incense", "olives",
                    ]
                    .map(|k| (2, resource(k))),
                );
                for shape in [Flat, Hill, Preference::Mountain] {
                    rows.extend([Desert, Snow, Tundra].map(|t| (3, shape(t))));
                }
                rows
            }
            Mali | Nubia => {
                let tier = if c == Nubia { 2 } else { 1 };
                let mut rows = vec![(tier, Flat(Desert)), (tier, Hill(Desert))];
                rows.extend(
                    [
                        "copper", "diamonds", "jade", "mercury", "salt", "silver", "aluminum",
                        "coal", "iron", "niter",
                    ]
                    .map(|k| (5, resource(k))),
                );
                if c == Nubia {
                    rows.push((5, resource("uranium")));
                }
                rows
            }
            Mapuche => [Desert, Grassland, Plains, Tundra]
                .into_iter()
                .map(|t| (3, Preference::Mountain(t)))
                .collect(),
            Mongolia => vec![(2, resource("horses"))],
            Netherlands => vec![(2, River), (4, Flat(Coast))],
            Norway => vec![(3, Flat(Coast)), (5, Vegetation(Woods))],
            Ottomans => vec![(5, resource("niter"))],
            Russia => vec![(2, Flat(Tundra)), (2, Hill(Tundra))],
            Scythia => vec![
                (2, resource("horses")),
                (5, Flat(Grassland)),
                (5, Flat(Plains)),
            ],
            Spain => vec![(3, Vegetation(Feature::GeothermalFissure))],
            _ => vec![],
        };
        Self {
            rows,
            ocean: c == Maori,
        }
    }
}
