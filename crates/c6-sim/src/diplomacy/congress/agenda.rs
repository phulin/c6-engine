//! Normal ballots use a uniform three-item draw. Only the first draw is
//! screened against the previous session, and two regular items survive.
use c6_rules::{CompiledRules, Era};
use c6_state::{WorldMut, congress::Issue};

pub(super) fn select(r: &CompiledRules, w: &mut WorldMut<'_>) -> Vec<Issue> {
    use Era::*;
    use Issue::*;
    let era = w.state().world_era();
    let mut possible = vec![
        (Luxury, Medieval, Future),
        (TradeTreaty, Medieval, Future),
        (WorldReligion, Medieval, Industrial),
        (MercenaryCompanies, Medieval, Future),
        (ArmsControl, Atomic, Future),
        (HeritageOrganization, Modern, Future),
        (WorldIdeology, Modern, Future),
        (UrbanDevelopment, Medieval, Modern),
        (BorderControl, Medieval, Modern),
        (PublicWorks, Atomic, Information),
        (Patronage, Medieval, Modern),
        (GlobalEnergyTreaty, Modern, Future),
        (Sovereignty, Medieval, Modern),
        (MigrationTreaty, Industrial, Future),
        (DeforestationTreaty, Atomic, Information),
        (PublicRelations, Medieval, Atomic),
        (EspionagePact, Industrial, Atomic),
        (MilitaryAdvisory, Medieval, Atomic),
    ];
    possible.retain(|&(issue, lo, hi)| {
        era >= lo && era <= hi && !super::targets::all(r, w.state(), issue).is_empty()
    });
    let count = possible.len().min(3);
    let mut agenda = Vec::with_capacity(3);
    for i in 0..count {
        let index = w.gameplay_rng().draw_index(possible.len());
        let (issue, _, _) = possible.remove(index);
        if i == 0
            && count > 2
            && w.state()
                .congress()
                .resolutions
                .iter()
                .any(|x| x.target.issue() == issue)
        {
            continue;
        }
        if agenda.len() < 2 {
            agenda.push(issue)
        }
    }
    if era >= Modern && w.state().victory_options().diplomacy {
        w.gameplay_rng().draw_index(1);
        agenda.push(DiplomaticVictory);
    }
    agenda
}
