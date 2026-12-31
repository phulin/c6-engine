//! XP2 tests these leads when contact matures and when either player
//! completes the corresponding action. Capturing a wonder is not construction.
use super::*;
use crate::lifecycle::score;
use crate::state::Player;

#[derive(Clone, Copy)]
pub(crate) enum Comparison {
    GreatPeople,
    Wonders,
    Research,
}

use Comparison::*;
const ALL: [Comparison; 3] = [GreatPeople, Wonders, Research];

impl Comparison {
    fn opinions(self, p: &Player) -> Option<[Opinion; 2]> {
        let has = |agenda| p.random_agendas().contains(&Some(agenda));
        Some(match (self, p.leader) {
            (GreatPeople, Some(Leader::Pedro)) => [PedroLeading, PedroLagging],
            (Wonders, Some(Leader::QinShiHuang)) => [QinLeading, QinLagging],
            (Research, Some(Leader::Peter)) => [ProgressLeading, ProgressLagging],
            (GreatPeople, _) if has(RandomAgenda::GreatPersonAdvocate) => {
                [GreatPeopleLeading, GreatPeopleLagging]
            }
            (Wonders, _) if has(RandomAgenda::WonderAdvocate) => [WondersLeading, WondersLagging],
            _ => return None,
        })
    }

    fn compare(self, w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
        let s = w.state();
        let Some(kinds) = self.opinions(s.players().get(owner).unwrap()) else {
            return;
        };
        let total = |id| match self {
            GreatPeople => score::great_people(s, id),
            Wonders => score::wonders(s, id),
            Research => {
                let p = s.players().get(id).unwrap();
                p.techs.count() + p.civics.count()
            }
        } as i32;
        let (a, b) = (total(owner), total(other));
        let lead = match self {
            GreatPeople => signed_lead(a, b, 2, 307),
            Wonders => signed_lead(a, b, 0, 307),
            Research if b >= a + 3 => Some(High),
            Research if a >= b + 3 => Some(Low),
            Research => None,
        };
        apply(w, owner, other, kinds, lead);
    }

    pub(crate) fn changed(self, w: &mut WorldMut<'_>, actor: PlayerId) {
        for i in 0..w.state().diplomacy().tracked_pairs().len() {
            let s = w.state();
            let (owner, other, ref req) = s.diplomacy().tracked_pairs()[i];
            if req.comparison_contact_mature
                && (owner == actor || other == actor)
                && [owner, other]
                    .into_iter()
                    .all(|id| s.players().get(id).is_some_and(|p| p.alive))
            {
                self.compare(w, owner, other);
            }
        }
    }
}

pub(crate) fn revived(w: &mut WorldMut<'_>, actor: PlayerId) {
    for kind in ALL {
        kind.changed(w, actor);
    }
}

pub(super) fn activate(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId) {
    let s = w.state();
    let p = s.players().get(owner).unwrap();
    if !ALL.iter().any(|kind| kind.opinions(p).is_some()) || !known(s, owner, other, 10) {
        return;
    }
    let mut req = s.diplomacy().requirements(owner, other);
    if !req.comparison_contact_mature {
        req.comparison_contact_mature = true;
        w.set_requirements(owner, other, req);
        for kind in ALL {
            kind.compare(w, owner, other);
        }
    }
}

pub(super) fn attach(w: &mut WorldMut<'_>, owner: PlayerId, other: PlayerId, agenda: RandomAgenda) {
    if !w
        .state()
        .diplomacy()
        .requirements(owner, other)
        .comparison_contact_mature
    {
        activate(w, owner, other);
    } else if agenda == RandomAgenda::WonderAdvocate {
        Wonders.compare(w, owner, other);
    } else {
        GreatPeople.compare(w, owner, other);
    }
}
