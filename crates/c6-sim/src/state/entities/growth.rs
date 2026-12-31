use serde::{Deserialize, Serialize};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusYield {
    Food,
    Production,
    Gold,
    Science,
    Culture,
    Faith,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusDirective {
    Favor(FocusYield),
    Disfavor(FocusYield),
}

/// XP2 keeps the two directives independent, even for the same yield.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CitizenFocus(u16);

impl FocusDirective {
    fn bit(self) -> u16 {
        match self {
            Self::Favor(y) => 1 << y as u8,
            Self::Disfavor(y) => 1 << (8 + y as u8),
        }
    }
}

impl CitizenFocus {
    pub fn contains(self, directive: FocusDirective) -> bool {
        self.0 & directive.bit() != 0
    }
    pub(crate) fn set(&mut self, directive: FocusDirective, enabled: bool) {
        if enabled {
            self.0 |= directive.bit();
        } else {
            self.0 &= !directive.bit();
        }
    }
}
