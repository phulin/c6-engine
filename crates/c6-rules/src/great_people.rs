//! Stock Gathering Storm recruitment pool. IDs follow this table's order.
pub mod actions;
use crate::{Era, GreatPersonClass};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IndividualId(pub u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Individual {
    pub key: &'static str,
    pub class: GreatPersonClass,
    pub era: Era,
    pub action_charges: u8,
}

impl IndividualId {
    pub fn definition(self) -> Option<&'static Individual> {
        PEOPLE.get(usize::from(self.0))
    }
}

pub fn individuals() -> impl Iterator<Item = (IndividualId, &'static Individual)> {
    PEOPLE
        .iter()
        .enumerate()
        .map(|(i, d)| (IndividualId(i as u16), d))
}

/// Keep the full catalog's stable IDs even in games without the Babylon pack.
pub fn recruitment_pool(
    content: crate::Content,
) -> impl Iterator<Item = (IndividualId, &'static Individual)> {
    individuals()
        .take(if content.babylon {
            PEOPLE.len()
        } else {
            XP2_COUNT
        })
        .filter(move |(_, d)| d.class != GreatPersonClass::Comandante || content.maya_gran_colombia)
}

macro_rules! people {
    ($(($key:literal,$class:ident,$era:ident,$charges:literal),)+
     babylon: $(($extra:literal,$kind:ident,$age:ident,$uses:literal),)+) => {
        const XP2_COUNT: usize = [$($key),+].len();
        const PEOPLE: &[Individual] = &[
            $(Individual { key: $key, class: GreatPersonClass::$class, era: Era::$era, action_charges: $charges },)+
            $(Individual { key: $extra, class: GreatPersonClass::$kind, era: Era::$age, action_charges: $uses },)+
        ];
    };
}
people! {
    ("artemisia", Admiral, Classical, 1),
    ("gaius_duilius", Admiral, Classical, 1),
    ("themistocles", Admiral, Classical, 1),
    ("leif_erikson", Admiral, Medieval, 1),
    ("rajendra_chola", Admiral, Medieval, 1),
    ("zheng_he", Admiral, Medieval, 1),
    ("francis_drake", Admiral, Renaissance, 1),
    ("santa_cruz", Admiral, Renaissance, 1),
    ("yi_sun_sin", Admiral, Renaissance, 1),
    ("ching_shih", Admiral, Industrial, 1),
    ("horatio_nelson", Admiral, Industrial, 1),
    ("laskarina_bouboulina", Admiral, Industrial, 1),
    ("franz_von_hipper", Admiral, Modern, 1),
    ("joaquim_marques_lisboa", Admiral, Modern, 1),
    ("chester_nimitz", Admiral, Atomic, 1),
    ("grace_hopper", Admiral, Atomic, 1),
    ("sergey_gorshkov", Admiral, Atomic, 1),
    ("clancy_fernando", Admiral, Information, 1),
    ("andrey_rublev", Artist, Renaissance, 0),
    ("hieronymus_bosch", Artist, Renaissance, 0),
    ("donatello", Artist, Renaissance, 0),
    ("michelangelo", Artist, Renaissance, 0),
    ("qiu_ying", Artist, Industrial, 0),
    ("titian", Artist, Industrial, 0),
    ("el_greco", Artist, Industrial, 0),
    ("rembrandt_van_rijn", Artist, Industrial, 0),
    ("sofonisba_anguissola", Artist, Modern, 0),
    ("angelica_kauffman", Artist, Modern, 0),
    ("jang_seung_eop", Artist, Modern, 0),
    ("katsushika_hokusai", Artist, Modern, 0),
    ("vincent_van_gogh", Artist, Atomic, 0),
    ("edmonia_lewis", Artist, Atomic, 0),
    ("marie_anne_collot", Artist, Atomic, 0),
    ("claude_monet", Artist, Atomic, 0),
    ("boris_orlovsky", Artist, Information, 0),
    ("gustav_klimt", Artist, Information, 0),
    ("amrita_sher_gil", Artist, Information, 0),
    ("mary_cassatt", Artist, Information, 0),
    ("bi_sheng", Engineer, Medieval, 1),
    ("isidore_of_miletus", Engineer, Medieval, 2),
    ("james_of_st_george", Engineer, Medieval, 3),
    ("filippo_brunelleschi", Engineer, Renaissance, 2),
    ("leonardo_da_vinci", Engineer, Renaissance, 1),
    ("mimar_sinan", Engineer, Renaissance, 1),
    ("ada_lovelace", Engineer, Industrial, 1),
    ("gustave_eiffel", Engineer, Industrial, 2),
    ("james_watt", Engineer, Industrial, 1),
    ("alvar_aalto", Engineer, Modern, 1),
    ("nikola_tesla", Engineer, Modern, 1),
    ("robert_goddard", Engineer, Modern, 1),
    ("john_a_roebling", Engineer, Atomic, 2),
    ("jane_drew", Engineer, Atomic, 1),
    ("sergei_korolev", Engineer, Atomic, 1),
    ("charles_correa", Engineer, Information, 1),
    ("joseph_paxton", Engineer, Information, 1),
    ("wernher_von_braun", Engineer, Information, 1),
    ("boudica", General, Classical, 1),
    ("hannibal_barca", General, Classical, 1),
    ("sun_tzu", General, Classical, 0),
    ("aethelflaed", General, Medieval, 1),
    ("el_cid", General, Medieval, 1),
    ("gustavus_adolphus", General, Renaissance, 1),
    ("joan_of_arc", General, Renaissance, 1),
    ("ana_nzinga", General, Renaissance, 1),
    ("napoleon_bonaparte", General, Industrial, 1),
    ("rani_lakshmibai", General, Industrial, 1),
    ("simon_bolivar", General, Industrial, 1),
    ("john_monash", General, Modern, 1),
    ("marina_raskova", General, Modern, 1),
    ("samori_ture", General, Modern, 1),
    ("dwight_eisenhower", General, Atomic, 1),
    ("georgy_zhukov", General, Atomic, 1),
    ("douglas_macarthur", General, Atomic, 1),
    ("ahmad_shah_massoud", General, Information, 1),
    ("vijaya_wimalaratne", General, Information, 1),
    ("colaeus", Merchant, Classical, 1),
    ("marcus_licinius_crassus", Merchant, Classical, 3),
    ("zhang_qian", Merchant, Classical, 1),
    ("marco_polo", Merchant, Medieval, 1),
    ("piero_de_bardi", Merchant, Medieval, 1),
    ("irene_of_athens", Merchant, Medieval, 1),
    ("giovanni_de_medici", Merchant, Renaissance, 1),
    ("jakob_fugger", Merchant, Renaissance, 1),
    ("raja_todar_mal", Merchant, Renaissance, 1),
    ("adam_smith", Merchant, Industrial, 1),
    ("john_spilsbury", Merchant, Industrial, 1),
    ("john_jacob_astor", Merchant, Industrial, 1),
    ("mary_katherine_goddard", Merchant, Modern, 1),
    ("john_rockefeller", Merchant, Modern, 1),
    ("sarah_breedlove", Merchant, Modern, 1),
    ("helena_rubinstein", Merchant, Atomic, 1),
    ("melitta_bentz", Merchant, Atomic, 1),
    ("levi_strauss", Merchant, Atomic, 1),
    ("estee_lauder", Merchant, Information, 1),
    ("masaru_ibuka", Merchant, Information, 1),
    ("jamsetji_tata", Merchant, Information, 1),
    ("antonio_vivaldi", Musician, Industrial, 0),
    ("johann_sebastian_bach", Musician, Industrial, 0),
    ("ludwig_van_beethoven", Musician, Industrial, 0),
    ("wolfgang_amadeus_mozart", Musician, Industrial, 0),
    ("yatsuhashi_kengyo", Musician, Industrial, 0),
    ("antonio_carlos_gomez", Musician, Modern, 0),
    ("franz_liszt", Musician, Modern, 0),
    ("frederic_chopin", Musician, Modern, 0),
    ("peter_ilyich_tchaikovsky", Musician, Modern, 0),
    ("liu_tianhua", Musician, Modern, 0),
    ("antonin_dvorak", Musician, Atomic, 0),
    ("clara_schumann", Musician, Atomic, 0),
    ("juventino_rosas", Musician, Atomic, 0),
    ("liliuokalani", Musician, Atomic, 0),
    ("gauhar_jaan", Musician, Information, 0),
    ("mykola_leontovych", Musician, Information, 0),
    ("john_the_baptist", Prophet, Classical, 0),
    ("confucius", Prophet, Classical, 0),
    ("zoroaster", Prophet, Classical, 0),
    ("siddhartha_gautama", Prophet, Classical, 0),
    ("laozi", Prophet, Classical, 0),
    ("simon_peter", Prophet, Classical, 0),
    ("bodhidharma", Prophet, Medieval, 0),
    ("adi_shankara", Prophet, Medieval, 0),
    ("songtsan_gampo", Prophet, Medieval, 0),
    ("o_no_yasumaro", Prophet, Medieval, 0),
    ("irenaeus", Prophet, Medieval, 0),
    ("martin_luther", Prophet, Renaissance, 0),
    ("francis_of_assisi", Prophet, Renaissance, 0),
    ("madhva_acharya", Prophet, Renaissance, 0),
    ("thomas_aquinas", Prophet, Renaissance, 0),
    ("haji_huud", Prophet, Renaissance, 0),
    ("aryabhata", Scientist, Classical, 1),
    ("euclid", Scientist, Classical, 1),
    ("hypatia", Scientist, Classical, 1),
    ("abu_al_qasim_al_zahrawi", Scientist, Medieval, 1),
    ("hildegard_of_bingen", Scientist, Medieval, 1),
    ("omar_khayyam", Scientist, Medieval, 1),
    ("galileo_galilei", Scientist, Renaissance, 1),
    ("isaac_newton", Scientist, Renaissance, 1),
    ("emilie_du_chatelet", Scientist, Renaissance, 1),
    ("james_young", Scientist, Industrial, 1),
    ("charles_darwin", Scientist, Industrial, 1),
    ("dmitri_mendeleev", Scientist, Industrial, 1),
    ("alan_turing", Scientist, Modern, 1),
    ("albert_einstein", Scientist, Modern, 1),
    ("alfred_nobel", Scientist, Modern, 1),
    ("janaki_ammal", Scientist, Atomic, 1),
    ("mary_leakey", Scientist, Atomic, 1),
    ("erwin_schrodinger", Scientist, Atomic, 1),
    ("abdus_salam", Scientist, Information, 1),
    ("carl_sagan", Scientist, Information, 1),
    ("stephanie_kwolek", Scientist, Information, 1),
    ("bhasa", Writer, Classical, 0),
    ("homer", Writer, Classical, 0),
    ("ovid", Writer, Classical, 0),
    ("qu_yuan", Writer, Classical, 0),
    ("geoffrey_chaucer", Writer, Medieval, 0),
    ("li_bai", Writer, Medieval, 0),
    ("murasaki_shikibu", Writer, Medieval, 0),
    ("margaret_cavendish", Writer, Renaissance, 0),
    ("miguel_de_cervantes", Writer, Renaissance, 0),
    ("niccolo_machiavelli", Writer, Renaissance, 0),
    ("william_shakespeare", Writer, Renaissance, 0),
    ("marie_catherine_d_aulnoy", Writer, Renaissance, 0),
    ("alexander_pushkin", Writer, Industrial, 0),
    ("edgar_allen_poe", Writer, Industrial, 0),
    ("jane_austen", Writer, Industrial, 0),
    ("johann_wolfgang_von_goethe", Writer, Industrial, 0),
    ("mary_shelley", Writer, Industrial, 0),
    ("james_joyce", Writer, Modern, 0),
    ("emily_dickinson", Writer, Modern, 0),
    ("leo_tolstoy", Writer, Modern, 0),
    ("mark_twain", Writer, Modern, 0),
    ("f_scott_fitzgerald", Writer, Modern, 0),
    ("hg_wells", Writer, Atomic, 0),
    ("rabindranath_tagore", Writer, Atomic, 0),
    ("karel_capek", Writer, Information, 0),
    ("ferdinand_magellan", Admiral, Renaissance, 1),
    ("togo_heihachiro", Admiral, Modern, 1),
    ("timur", General, Medieval, 1),
    ("sudirman", General, Atomic, 1),
    ("commandante_jose_de_sucre", Comandante, Ancient, 1),
    ("commandante_paula_santander", Comandante, Ancient, 1),
    ("commandante_antonio_paez", Comandante, Ancient, 1),
    ("commandante_urdaneta", Comandante, Ancient, 1),
    ("commandante_marino", Comandante, Ancient, 1),
    ("commandante_macgregor", Comandante, Ancient, 1),
    ("commandante_piar", Comandante, Ancient, 1),
    ("commandante_narino", Comandante, Ancient, 1),
    ("commandante_montilla", Comandante, Ancient, 1),
    ("commandante_ribas", Comandante, Ancient, 1),
    babylon:
    ("matthew_perry", Admiral, Modern, 1),
    ("himerios", Admiral, Medieval, 1),
    ("hanno_the_navigator", Admiral, Classical, 1),
    ("kamal_ud_din_behzad", Artist, Renaissance, 0),
    ("hasegawa_tohaku", Artist, Industrial, 0),
    ("wassily_kandinsky", Artist, Information, 0),
    ("imhotep", Engineer, Medieval, 2),
    ("shah_jahan", Engineer, Modern, 1),
    ("kenzo_tange", Engineer, Information, 1),
    ("dandara", General, Industrial, 2),
    ("trung_trac", General, Classical, 1),
    ("tupac_amaru", General, Modern, 1),
    ("zhou_daguan", Merchant, Renaissance, 1),
    ("ibn_fadlan", Merchant, Medieval, 1),
    ("stamford_raffles", Merchant, Modern, 1),
    ("dimitrie_cantemir", Musician, Industrial, 0),
    ("scott_joplin", Musician, Modern, 0),
    ("zhang_heng", Scientist, Classical, 1),
    ("ibn_khaldun", Scientist, Renaissance, 1),
    ("margaret_mead", Scientist, Atomic, 1),
    ("valmiki", Writer, Classical, 0),
    ("rumi", Writer, Medieval, 0),
    ("beatrix_potter", Writer, Modern, 0),
    ("gabriela_mistral", Writer, Information, 0),
}

impl GreatPersonClass {
    /// GreatPersonClasses collection order for random draws and point settlement.
    // Guaranteed Comandantes never enter the public points market.
    pub const TIMELINE: [Self; 9] = [
        Self::General,
        Self::Admiral,
        Self::Engineer,
        Self::Merchant,
        Self::Prophet,
        Self::Scientist,
        Self::Writer,
        Self::Artist,
        Self::Musician,
    ];

    pub(crate) fn unit(self, rules: &crate::Ruleset) -> Option<c6_core::UnitKind> {
        use GreatPersonClass::*;
        let key = match self {
            General => "great_general",
            Comandante => "comandante_general",
            Admiral => "great_admiral",
            Engineer => "great_engineer",
            Merchant => "great_merchant",
            Prophet => "great_prophet",
            Scientist => "great_scientist",
            Writer => "great_writer",
            Artist => "great_artist",
            Musician => "great_musician",
        };
        rules.units.iter().find(|u| u.key == key).map(|u| u.kind)
    }

    pub fn district_role(self) -> crate::DistrictRole {
        use crate::DistrictRole as D;
        use GreatPersonClass::*;
        match self {
            General | Comandante => D::Encampment,
            Admiral => D::Harbor,
            Engineer => D::IndustrialZone,
            Merchant => D::CommercialHub,
            Prophet => D::HolySite,
            Scientist => D::Campus,
            Writer | Artist | Musician => D::TheaterSquare,
        }
    }
}
