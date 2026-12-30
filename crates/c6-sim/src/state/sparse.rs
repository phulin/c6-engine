//! Sparse wire encoding for mostly empty plot-indexed arrays. The simulation still
//! reads and clones dense vectors. Legacy JSON arrays remain readable.
use crate::state::RememberedPlot;
use c6_core::{
    CityId, DistrictId, DistrictKind, ImprovementKind, NaturalWonderKind, PlayerId, ResourceKind,
    RouteTier, WonderKind,
};
use c6_rules::{Feature, Terrain};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

pub(in crate::state) trait Sparse: Copy + Eq {
    type Encoded: Serialize + serde::de::DeserializeOwned;
    fn empty() -> Self;
    fn encode(self) -> Self::Encoded;
    fn decode(encoded: Self::Encoded) -> Self;
}

macro_rules! sparse_column {
    ($($id:ty => $empty:expr),+) => { $(
        impl Sparse for $id {
            type Encoded = Self;
            fn empty() -> Self { $empty }
            fn encode(self) -> Self { self }
            fn decode(id: Self) -> Self { id }
        }
    )+ };
}
sparse_column!(
    CityId => CityId::NONE,
    DistrictId => DistrictId::NONE,
    PlayerId => PlayerId::NONE,
    ResourceKind => ResourceKind::NONE,
    NaturalWonderKind => NaturalWonderKind::NONE,
    ImprovementKind => ImprovementKind::NONE,
    WonderKind => WonderKind::NONE,
    Feature => Feature::None,
    Option<crate::state::climate::Lowland> => None,
    RouteTier => RouteTier::None
);

impl Sparse for RememberedPlot {
    // Offset the four kind IDs by one so NONE becomes the single digit 0.
    type Encoded = (
        Terrain,
        Feature,
        RouteTier,
        RouteTier,
        // Low byte is the owner. Old JSON checkpoints have zero navigation bits.
        u32,
        bool,
        bool,
        u16,
        u16,
        u16,
        u16,
        Option<CityId>,
    );
    fn empty() -> Self {
        Self::default()
    }
    fn encode(self) -> Self::Encoded {
        (
            self.terrain,
            self.feature,
            self.route,
            self.pillaged_route,
            self.owner_slot as u32
                | ((self.navigation as u32) << 8)
                | (u32::from(self.wonder_pillaged) << 24)
                | (u32::from(self.district_complete) << 25),
            self.hills,
            self.improvement_pillaged,
            self.resource.raw().wrapping_add(1),
            self.improvement.raw().wrapping_add(1),
            self.district_kind.raw().wrapping_add(1),
            self.wonder.raw().wrapping_add(1),
            self.district_city,
        )
    }
    fn decode(
        (
            terrain,
            feature,
            route,
            pillaged_route,
            owner_slot,
            hills,
            improvement_pillaged,
            res,
            imp,
            district,
            wonder,
            district_city,
        ): Self::Encoded,
    ) -> Self {
        Self {
            terrain,
            feature,
            route,
            pillaged_route,
            owner_slot: owner_slot as u8,
            navigation: (owner_slot >> 8) as u16,
            district_complete: owner_slot & (1 << 25) != 0,
            wonder_pillaged: owner_slot & (1 << 24) != 0,
            hills,
            improvement_pillaged,
            resource: ResourceKind::new(res.wrapping_sub(1)),
            improvement: ImprovementKind::new(imp.wrapping_sub(1)),
            district_kind: DistrictKind::new(district.wrapping_sub(1)),
            district_city,
            wonder: WonderKind::new(wonder.wrapping_sub(1)),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Column<E> {
    len: usize,
    entries: Vec<(usize, E)>,
}

pub(in crate::state) fn serialize<T: Sparse, S: Serializer>(
    array: &[T],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    // Stream JSON entries directly into the serializer. Binary serializers
    // can require an exact sequence length, so count only on that path.
    struct Entries<'a, T>(&'a [T]);
    impl<T: Sparse> Serialize for Entries<'_, T> {
        fn serialize<Out: Serializer>(&self, out: Out) -> Result<Out::Ok, Out::Error> {
            use serde::ser::SerializeSeq;
            let len = (!out.is_human_readable())
                .then(|| self.0.iter().filter(|&&v| v != T::empty()).count());
            let mut seq = out.serialize_seq(len)?;
            for (i, &v) in self.0.iter().enumerate() {
                if v != T::empty() {
                    seq.serialize_element(&(i, v.encode()))?;
                }
            }
            seq.end()
        }
    }
    use serde::ser::SerializeStruct;
    let mut col = serializer.serialize_struct("Column", 2)?;
    col.serialize_field("len", &array.len())?;
    col.serialize_field("entries", &Entries(array))?;
    col.end()
}

pub(in crate::state) fn deserialize<'de, T: Sparse + Deserialize<'de>, D: Deserializer<'de>>(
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

/// Terrain is dense. Use its stable numeric values in JSON and accept old
/// snapshots containing enum names. Binary codecs keep their enum encoding.
pub mod terrain {
    use super::*;
    pub fn serialize<S: Serializer>(data: &[Terrain], serializer: S) -> Result<S::Ok, S::Error> {
        if !serializer.is_human_readable() {
            return data.serialize(serializer);
        }
        serializer.collect_seq(data.iter().map(|&t| t as u8))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Terrain>, D::Error> {
        if !d.is_human_readable() {
            return Vec::<Terrain>::deserialize(d);
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Codes(Vec<u8>),
            Names(Vec<Terrain>),
        }
        use Terrain::*;
        const ALL: [Terrain; Terrain::COUNT] = [
            Grassland, Plains, Desert, Tundra, Snow, Coast, Ocean, Mountain,
        ];
        match Wire::deserialize(d)? {
            Wire::Names(v) => Ok(v),
            Wire::Codes(v) => v
                .into_iter()
                .map(|code| {
                    ALL.get(code as usize)
                        .copied()
                        .ok_or_else(|| D::Error::custom("unknown terrain"))
                })
                .collect(),
        }
    }
}
