use super::Era;
use serde::{Deserialize, Serialize};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dedication {
    FreeInquiry,
    PenBrushAndVoice,
    Monumentality,
    ExodusOfTheEvangelists,
    HicSuntDracones,
    ReformTheCoinage,
    HeartbeatOfSteam,
    ToArms,
    WishYouWereHere,
    SkyAndStars,
    BodyguardOfLies,
    AutomatonWarfare,
}

impl Dedication {
    pub const ALL: [Self; 12] = [
        Self::FreeInquiry,
        Self::PenBrushAndVoice,
        Self::Monumentality,
        Self::ExodusOfTheEvangelists,
        Self::HicSuntDracones,
        Self::ReformTheCoinage,
        Self::HeartbeatOfSteam,
        Self::ToArms,
        Self::WishYouWereHere,
        Self::SkyAndStars,
        Self::BodyguardOfLies,
        Self::AutomatonWarfare,
    ];

    pub fn offered(self, era: Era) -> bool {
        use Era::*;
        match self {
            Self::FreeInquiry | Self::PenBrushAndVoice => (Classical..=Medieval).contains(&era),
            Self::Monumentality | Self::ExodusOfTheEvangelists => {
                (Classical..=Renaissance).contains(&era)
            }
            Self::HicSuntDracones | Self::ReformTheCoinage => (Renaissance..=Modern).contains(&era),
            Self::HeartbeatOfSteam | Self::ToArms => (Industrial..=Atomic).contains(&era),
            Self::WishYouWereHere | Self::BodyguardOfLies => era >= Atomic,
            Self::SkyAndStars | Self::AutomatonWarfare => era >= Information,
        }
    }
}
