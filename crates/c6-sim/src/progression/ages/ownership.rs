//! City ownership moments read the former owner's roster before the transfer.
//! A cultural accession awards the return and accession only on acceptance.
use super::{Moment, record};
use crate::WorldMut;
use crate::state::{MomentKey, PlayerKind};
use c6_core::{CityId, PlayerId};

pub(crate) fn returned(w: &mut WorldMut<'_>, city: CityId, owner: PlayerId) {
    if let Some(c) = w.state().cities().get(city)
        && c.original_owner == owner
    {
        record(w, owner, Moment::First(MomentKey::ReturnedCity(c.plot)));
    }
}

pub(crate) fn transferred(w: &mut WorldMut<'_>, city: CityId, owner: PlayerId) {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let old = s.players().get(c.owner).unwrap();
    if old.kind != PlayerKind::Major {
        return;
    }
    // XP2 replaces the capital award on loss of the last city, even
    // when the previous owner survives with a settler.
    if old.cities.len() < 2 {
        record(w, owner, Moment::LastCityTaken);
    } else if c.is_original_capital && c.original_owner == c.owner && owner != c.owner {
        record(w, owner, Moment::ForeignCapital);
    }
}
