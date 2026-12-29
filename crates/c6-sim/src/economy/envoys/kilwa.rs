//! Kilwa's general production modifiers live on each city's BuildQueue.
//! Applying 15% adds 38 ticks. Removing it subtracts 39, so even an
//! inactive layer can still affect AddProductionSpecificYield.
use super::{
    Category, City, CityId, CompiledRules, GameState, Industrial, Militaristic, PlayerId, Schedule,
};
use c6_state::WorldMut;

impl Schedule {
    pub(crate) fn production_q8(&self, c: &City, production: Option<Category>) -> i32 {
        let residual = match production {
            Some(Industrial) => c.construction_rounding.kilwa_infrastructure,
            Some(Militaristic) => c.construction_rounding.kilwa_units,
            _ => return 0,
        };
        let n = self.suzerainties[production.unwrap() as usize];
        let layers = i32::from(n >= 1 && self.kilwa == Some(c.id)) + i32::from(n >= 2);
        residual + layers * (15 * 256 / 100)
    }
}

fn count(s: &GameState, owner: PlayerId, category: Category) -> usize {
    s.players()
        .iter()
        .filter(|(id, p)| {
            p.city_state.is_some_and(|kind| kind.category() == category)
                && s.suzerain(*id) == Some(owner)
        })
        .take(2)
        .count()
}

fn retract(w: &mut WorldMut<'_>, owner: PlayerId, host: CityId, category: Category, empire: bool) {
    let remove = |c: &mut City| {
        if category == Industrial {
            c.construction_rounding.kilwa_infrastructure -= 1;
        } else {
            c.construction_rounding.kilwa_units -= 1;
        }
    };
    if empire {
        let cities = w.state().players().get(owner).unwrap().cities.clone();
        for id in cities {
            w.edit_city(id, remove);
        }
    } else {
        w.edit_city(host, remove);
    }
}

/// PlayerIsSuzerainXType checks actual patrons on the influence signal.
/// Dropping from two to one loses the empire layer including the host.
pub(crate) fn lost_patronage(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    old: PlayerId,
    minor: PlayerId,
) {
    let s = w.state();
    let Some(host) = r
        .suzerainty_wonder
        .and_then(|kind| s.operating_wonder_city(kind))
    else {
        return;
    };
    if s.cities().get(host).is_none_or(|c| c.owner != old) {
        return;
    }
    let Some(category @ (Industrial | Militaristic)) = s
        .players()
        .get(minor)
        .and_then(|p| p.city_state)
        .map(|kind| kind.category())
    else {
        return;
    };
    let left = count(s, old, category);
    if left < 2 {
        retract(w, old, host, category, left == 1);
    }
}

pub(crate) fn retract_wonder(w: &mut WorldMut<'_>, owner: PlayerId, host: CityId) {
    for category in [Industrial, Militaristic] {
        for layer in 0..count(w.state(), owner, category) {
            retract(w, owner, host, category, layer == 1);
        }
    }
}
