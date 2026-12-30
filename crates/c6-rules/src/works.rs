//! Stock XP2 Great Work definitions in each individual's creation order.
use crate::{GreatPersonClass, WorkKind, great_people::IndividualId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Artwork {
    Religious,
    Sculpture,
    Landscape,
    Portrait,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Object {
    Writing,
    Music,
    Art(Artwork),
}

impl Object {
    pub fn kind(self) -> WorkKind {
        match self {
            Self::Writing => WorkKind::Writing,
            Self::Music => WorkKind::Music,
            Self::Art(_) => WorkKind::Art,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkId {
    pub person: IndividualId,
    pub ordinal: u8,
}

impl WorkId {
    pub fn object(self) -> Option<Object> {
        self.person.works().get(usize::from(self.ordinal)).copied()
    }
}

impl WorkKind {
    /// GreatWorks and GreatWork_YieldChanges set values per work. The Babylon
    /// pack adds writings and artworks after XP2 reduces earlier works.
    pub fn base_output(self, author: Option<WorkId>) -> (c6_core::Yields, i32) {
        let creator = author.and_then(|id| id.person.definition()).map(|d| d.key);
        match (self, creator) {
            (Self::Writing, Some("beatrix_potter" | "valmiki" | "rumi" | "gabriela_mistral")) => {
                (c6_core::Yields::whole(0, 0, 0, 0, 4, 0), 4)
            }
            (Self::Art, Some("hasegawa_tohaku" | "kamal_ud_din_behzad" | "wassily_kandinsky")) => {
                (c6_core::Yields::whole(0, 0, 0, 0, 3, 0), 4)
            }
            _ => self.yield_and_tourism(),
        }
    }
}

impl IndividualId {
    pub fn works(self) -> &'static [Object] {
        use Artwork::*;
        use Object::*;
        let Some(definition) = self.definition() else {
            return &[];
        };
        match definition.class {
            GreatPersonClass::Writer => &[Writing; 2],
            GreatPersonClass::Musician => match definition.key {
                "dimitrie_cantemir" | "scott_joplin" => &[Music; 3],
                _ => &[Music; 2],
            },
            GreatPersonClass::General if definition.key == "sun_tzu" => &[Writing],
            GreatPersonClass::Artist => match definition.key {
                "andrey_rublev" | "hieronymus_bosch" => &[Art(Religious); 3],
                "donatello" | "edmonia_lewis" | "marie_anne_collot" | "boris_orlovsky" => {
                    &[Art(Sculpture); 3]
                }
                "sofonisba_anguissola"
                | "angelica_kauffman"
                | "amrita_sher_gil"
                | "mary_cassatt" => &[Art(Portrait); 3],
                "qiu_ying" | "jang_seung_eop" | "katsushika_hokusai" | "vincent_van_gogh"
                | "claude_monet" | "hasegawa_tohaku" => &[Art(Landscape); 3],
                "kamal_ud_din_behzad" => &[Art(Landscape), Art(Landscape), Art(Portrait)],
                "wassily_kandinsky" => &[Art(Landscape), Art(Portrait), Art(Landscape)],
                "michelangelo" => &[Art(Religious), Art(Sculpture), Art(Sculpture)],
                "titian" => &[Art(Religious), Art(Religious), Art(Portrait)],
                "el_greco" => &[Art(Religious), Art(Religious), Art(Landscape)],
                "rembrandt_van_rijn" => &[Art(Portrait), Art(Portrait), Art(Religious)],
                "gustav_klimt" => &[Art(Portrait), Art(Landscape), Art(Landscape)],
                _ => &[],
            },
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Collection {
    Open,
    Products,
    Dedicated(WorkKind),
    Cathedral,
    Bibliotheque,
    Stage,
}

impl Collection {
    pub fn accepts(self, index: u8, kind: WorkKind, art: Option<Artwork>) -> bool {
        match self {
            Self::Open => !matches!(kind, WorkKind::Artifact | WorkKind::Product(..)),
            Self::Products => matches!(kind, WorkKind::Product(..)),
            Self::Dedicated(k) => kind == k,
            Self::Cathedral => kind == WorkKind::Art && art == Some(Artwork::Religious),
            Self::Stage => {
                if index == 0 {
                    kind == WorkKind::Writing
                } else {
                    kind == WorkKind::Music
                }
            }
            Self::Bibliotheque => match index {
                0 | 1 => kind == WorkKind::Writing,
                2 | 3 => kind == WorkKind::Art,
                4 | 5 => kind == WorkKind::Music,
                _ => false,
            },
        }
    }
}

#[test]
fn catalogue_has_the_stock_number_of_works_per_creator() {
    let mut counts = [0; 3];
    for (id, person) in crate::great_people::individuals() {
        let expected = match person.class {
            GreatPersonClass::Musician
                if matches!(person.key, "dimitrie_cantemir" | "scott_joplin") =>
            {
                3
            }
            GreatPersonClass::Writer | GreatPersonClass::Musician => 2,
            GreatPersonClass::Artist => 3,
            GreatPersonClass::General if person.key == "sun_tzu" => 1,
            _ => 0,
        };
        assert_eq!(id.works().len(), expected);
        for object in id.works() {
            counts[match object {
                Object::Writing => 0,
                Object::Music => 1,
                Object::Art(_) => 2,
            }] += 1;
        }
    }
    assert_eq!(counts, [59, 38, 69]);
}

/// The five definitions of each Product share a yield and a modifier.
/// Order follows Projects in the base, expansion and optional Honey rows.
macro_rules! products {
    ($($variant:ident => $key:literal),+) => {
        #[derive(Hash, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Product { $($variant),+ }

        impl Product {
            pub const ALL: [Self; 28] = [$(Self::$variant),+];

            pub fn resource(self) -> c6_core::ResourceKind {
                match self { $(Self::$variant => c6_core::ResourceKind::$variant),+ }
            }
            pub fn key(self) -> &'static str {
                match self { $(Self::$variant => $key),+ }
            }
        }
    }
}
products!(
    Citrus => "citrus", Cocoa => "cocoa", Coffee => "coffee", Cotton => "cotton",
    Dyes => "dyes", Incense => "incense", Silk => "silk", Spices => "spices",
    Sugar => "sugar", Tea => "tea", Tobacco => "tobacco", Wine => "wine",
    Diamonds => "diamonds", Jade => "jade", Mercury => "mercury", Salt => "salt",
    Silver => "silver", Gypsum => "gypsum", Marble => "marble", Furs => "furs",
    Ivory => "ivory", Truffles => "truffles", Pearls => "pearls", Whales => "whales",
    Amber => "amber", Olives => "olives", Turtles => "turtles", Honey => "honey"
);
impl Product {
    /// Resources collection order, used for Currency notifications.
    pub const RESOURCE_ORDER: [Self; 28] = {
        use Product::*;
        [
            Citrus, Cocoa, Coffee, Cotton, Diamonds, Dyes, Furs, Gypsum, Incense, Ivory, Jade,
            Marble, Mercury, Pearls, Salt, Silk, Silver, Spices, Sugar, Tea, Tobacco, Truffles,
            Whales, Wine, Amber, Olives, Turtles, Honey,
        ]
    };

    pub(crate) fn output(self) -> c6_core::Yields {
        use Product::*;
        use c6_core::Yields as Y;
        match self {
            Citrus | Furs | Honey | Salt | Spices | Sugar | Wine => Y::whole(3, 0, 0, 0, 0, 0),
            Gypsum | Ivory | Olives | Whales => Y::whole(0, 2, 0, 0, 0, 0),
            Cocoa | Cotton | Diamonds | Silver | Truffles => Y::whole(0, 0, 6, 0, 0, 0),
            Mercury | Tea => Y::whole(0, 0, 0, 3, 0, 0),
            Turtles => Y::whole(0, 0, 0, 5, 0, 0),
            Amber | Coffee | Jade | Marble | Silk => Y::whole(0, 0, 0, 0, 3, 0),
            Dyes | Incense | Pearls | Tobacco => Y::whole(0, 0, 0, 0, 0, 4),
        }
    }
}
