//! XP2 Religions in collection order. Index zero is reserved for the
//! pantheon, which is a separate choice and never a founded religion.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum ReligionKind {
    Buddhism = 1,
    Catholicism,
    Confucianism,
    Hinduism,
    Islam,
    Judaism,
    Orthodoxy,
    Protestantism,
    Shinto,
    Sikhism,
    Taoism,
    Zoroastrianism,
    Custom1,
    Custom2,
    Custom3,
    Custom4,
    Custom5,
    Custom6,
    Custom7,
    Custom8,
    Custom9,
    Custom10,
    Custom11,
    Custom12,
}

impl ReligionKind {
    pub const ALL: [Self; 24] = {
        use ReligionKind::*;
        [
            Buddhism,
            Catholicism,
            Confucianism,
            Hinduism,
            Islam,
            Judaism,
            Orthodoxy,
            Protestantism,
            Shinto,
            Sikhism,
            Taoism,
            Zoroastrianism,
            Custom1,
            Custom2,
            Custom3,
            Custom4,
            Custom5,
            Custom6,
            Custom7,
            Custom8,
            Custom9,
            Custom10,
            Custom11,
            Custom12,
        ]
    };

    pub fn definition_index(self) -> usize {
        self as usize
    }

    pub fn stock_name(self) -> Option<&'static str> {
        const NAMES: [&str; 12] = [
            "Buddhism",
            "Catholicism",
            "Confucianism",
            "Hinduism",
            "Islam",
            "Judaism",
            "Eastern Orthodoxy",
            "Protestantism",
            "Shinto",
            "Sikhism",
            "Taoism",
            "Zoroastrianism",
        ];
        NAMES.get(self.definition_index() - 1).copied()
    }

    pub fn requires_custom_name(self) -> bool {
        self.stock_name().is_none()
    }

    /// FOUND_RELIGION takes an optional C string. Text input restrictions
    /// belong to the screen that submits the operation.
    pub fn identity(self, custom_name: Option<&str>) -> ReligionIdentity {
        ReligionIdentity {
            kind: self,
            custom_name: custom_name
                .unwrap_or_default()
                .split('\0')
                .next()
                .unwrap()
                .to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReligionIdentity {
    kind: ReligionKind,
    custom_name: String,
}

impl ReligionIdentity {
    pub fn kind(&self) -> ReligionKind {
        self.kind
    }

    pub fn name(&self) -> &str {
        self.kind.stock_name().unwrap_or(&self.custom_name)
    }
}
