//! Dense, strongly typed integer IDs and rule-kind indices.
//! Every ID is `Copy`, compact (`u32` or `u16`), and uses `MAX` as an explicit
//! `NONE` sentinel for zero-overhead flat array storage.

use serde::{Deserialize, Serialize};
use std::fmt;

pub trait EntityId: Copy + Eq + Ord + fmt::Debug + 'static {
    const NONE: Self;
    fn from_index(index: usize) -> Self;
    fn index(self) -> usize;
    fn is_none(self) -> bool {
        self == Self::NONE
    }
    fn is_some(self) -> bool {
        self != Self::NONE
    }
    #[inline]
    fn into_option(self) -> Option<Self> {
        if self == Self::NONE { None } else { Some(self) }
    }
}

macro_rules! entity_id_u32 {
    ($($name:ident),+ $(,)?) => {
        $(
            #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
            #[serde(transparent)]
            pub struct $name(pub u32);

            impl $name {
                pub const NONE: Self = Self(u32::MAX);

                #[inline]
                pub const fn new(raw: u32) -> Self {
                    Self(raw)
                }

                #[inline]
                pub const fn raw(self) -> u32 {
                    self.0
                }

                #[inline]
                pub const fn is_none(self) -> bool {
                    self.0 == u32::MAX
                }

                #[inline]
                pub const fn is_some(self) -> bool {
                    self.0 != u32::MAX
                }

                #[inline]
                pub const fn index(self) -> usize {
                    self.0 as usize
                }
            }

            impl EntityId for $name {
                const NONE: Self = Self::NONE;

                #[inline]
                fn from_index(index: usize) -> Self {
                    debug_assert!(index < u32::MAX as usize);
                    Self(index as u32)
                }

                #[inline]
                fn index(self) -> usize {
                    self.0 as usize
                }
            }

            impl fmt::Debug for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    if self.is_none() {
                        write!(f, concat!(stringify!($name), "(NONE)"))
                    } else {
                        write!(f, concat!(stringify!($name), "({})"), self.0)
                    }
                }
            }
        )+
    };
}

macro_rules! kind_id_u16 {
    ($($name:ident),+ $(,)?) => {
        $(
            #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
            #[serde(transparent)]
            pub struct $name(pub u16);

            impl $name {
                pub const NONE: Self = Self(u16::MAX);

                #[inline]
                pub const fn new(raw: u16) -> Self {
                    Self(raw)
                }

                #[inline]
                pub const fn index(self) -> usize {
                    self.0 as usize
                }

                #[inline]
                pub const fn is_none(self) -> bool {
                    self.0 == u16::MAX
                }

                #[inline]
                pub const fn is_some(self) -> bool {
                    self.0 != u16::MAX
                }
            }

            impl fmt::Debug for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    if self.is_none() {
                        write!(f, concat!(stringify!($name), "(NONE)"))
                    } else {
                        write!(f, concat!(stringify!($name), "({})"), self.0)
                    }
                }
            }
        )+
    };
}

entity_id_u32!(
    PlotId,
    PlayerId,
    TeamId,
    CityId,
    DistrictId,
    UnitId,
    EscortId,
    TradeRouteId,
    TribeId,
    ReligionId,
    BeliefId,
);

kind_id_u16!(
    UnitKind,
    BuildingKind,
    DistrictKind,
    ImprovementKind,
    ResourceKind,
    TechKind,
    CivicKind,
    PolicyKind,
    GovernmentKind,
    WonderKind,
    ProjectKind,
    PromotionKind,
    NaturalWonderKind,
);
