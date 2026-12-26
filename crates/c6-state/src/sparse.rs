//! Sparse wire encoding for mostly empty plot-indexed arrays. The simulation still
//! reads and clones dense vectors. Legacy JSON arrays remain readable.
use crate::RememberedPlot;
use c6_core::{
    CityId, DistrictId, DistrictKind, ImprovementKind, NaturalWonderKind, PlayerId, ResourceKind,
    RouteTier, WonderKind,
};
use c6_rules::{Feature, Terrain};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

pub(crate) trait Sparse: Copy + Eq {
    type Encoded: Serialize + serde::de::DeserializeOwned;
    fn empty() -> Self;
    fn encode(self) -> Self::Encoded;
    fn decode(encoded: Self::Encoded) -> Self;
}

macro_rules! sparse_id {
    ($($id:ty),+) => { $(
        impl Sparse for $id {
            type Encoded = Self;
            fn empty() -> Self { Self::NONE }
            fn encode(self) -> Self { self }
            fn decode(id: Self) -> Self { id }
        }
    )+ };
}
sparse_id!(
    CityId,
    DistrictId,
    PlayerId,
    ResourceKind,
    NaturalWonderKind,
    ImprovementKind,
    WonderKind
);

impl Sparse for RememberedPlot {
    // Offset the four kind IDs by one so NONE becomes the single digit 0.
    type Encoded = (
        Terrain,
        Feature,
        RouteTier,
        u8,
        bool,
        bool,
        u16,
        u16,
        u16,
        u16,
    );
    fn empty() -> Self {
        Self::default()
    }
    fn encode(self) -> Self::Encoded {
        (
            self.terrain,
            self.feature,
            self.route,
            self.owner_slot,
            self.hills,
            self.improvement_pillaged,
            self.resource.0.wrapping_add(1),
            self.improvement.0.wrapping_add(1),
            self.district_kind.0.wrapping_add(1),
            self.wonder.0.wrapping_add(1),
        )
    }
    fn decode(
        (
            terrain,
            feature,
            route,
            owner_slot,
            hills,
            improvement_pillaged,
            res,
            imp,
            district,
            wonder,
        ): Self::Encoded,
    ) -> Self {
        Self {
            terrain,
            feature,
            route,
            owner_slot,
            hills,
            improvement_pillaged,
            resource: ResourceKind::new(res.wrapping_sub(1)),
            improvement: ImprovementKind::new(imp.wrapping_sub(1)),
            district_kind: DistrictKind::new(district.wrapping_sub(1)),
            wonder: WonderKind::new(wonder.wrapping_sub(1)),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Column<E> {
    len: usize,
    entries: Vec<(usize, E)>,
}

pub(crate) fn serialize<T: Sparse, S: Serializer>(
    array: &[T],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let entries = array
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, v)| *v != T::empty())
        .map(|(i, v)| (i, v.encode()))
        .collect();
    Column {
        len: array.len(),
        entries,
    }
    .serialize(serializer)
}

pub(crate) fn deserialize<'de, T: Sparse + Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Format<T, E> {
        Sparse(Column<E>),
        Dense(Vec<T>),
    }
    let col = if deserializer.is_human_readable() {
        match Format::<T, T::Encoded>::deserialize(deserializer)? {
            Format::Dense(array) => return Ok(array),
            Format::Sparse(col) => col,
        }
    } else {
        Column::<T::Encoded>::deserialize(deserializer)?
    };
    if col.len > 16_777_216 || col.entries.len() > col.len {
        return Err(D::Error::custom("invalid sparse plot count"));
    }
    let mut array = vec![T::empty(); col.len];
    let mut next = 0;
    for (i, value) in col.entries {
        if i < next || i >= col.len {
            return Err(D::Error::custom("invalid sparse plot index"));
        }
        array[i] = T::decode(value);
        next = i + 1;
    }
    Ok(array)
}
