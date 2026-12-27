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

    /// ReligionScreen's edit box has a 32-character limit and rejects
    /// its localized prompt and strings consisting only of ASCII spaces.
    pub fn identity(self, custom_name: Option<&str>) -> Result<ReligionIdentity, &'static str> {
        match (self.requires_custom_name(), custom_name) {
            (false, None) => (),
            (true, Some(name))
                if name.chars().count() <= 32
                    && !name.contains('\0')
                    && !name.trim_matches(' ').is_empty()
                    && !name.eq_ignore_ascii_case("Set Religion Name") =>
            {
                ()
            }
            (false, _) => return Err("named religion cannot be renamed"),
            (true, _) => return Err("invalid custom religion name"),
        }
        Ok(ReligionIdentity {
            kind: self,
            custom_name: custom_name.map(str::to_owned),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReligionIdentity {
    kind: ReligionKind,
    custom_name: Option<String>,
}

impl ReligionIdentity {
    pub fn kind(&self) -> ReligionKind {
        self.kind
    }

    pub fn name(&self) -> &str {
        self.custom_name
            .as_deref()
            .or(self.kind.stock_name())
            .expect("validated religion name")
    }
}
