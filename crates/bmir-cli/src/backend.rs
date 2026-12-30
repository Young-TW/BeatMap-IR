use bmir_core::Chart;
use bmir_target::{
    Emission, EmitFailure, EmitOptions, OsuOptions, QuaverOptions, Target, TargetBackend,
    TargetDescriptor, TargetOptions,
};
use clap::ValueEnum;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, ValueEnum)]
pub(crate) enum TargetChoice {
    #[value(name = "osu-mania-v14")]
    OsuManiaV14,
    #[value(name = "osu-mania-dual-v14")]
    OsuManiaDualV14,
    #[value(name = "quaver-v1")]
    QuaverV1,
    #[value(name = "overkey-osu-v1")]
    OverKeyOsuV1,
    #[value(name = "overkey-qua-v1")]
    OverKeyQuaV1,
}

impl TargetChoice {
    pub const ALL: [Self; 5] = [
        Self::OsuManiaV14,
        Self::OsuManiaDualV14,
        Self::QuaverV1,
        Self::OverKeyOsuV1,
        Self::OverKeyQuaV1,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OsuManiaV14 => "osu-mania-v14",
            Self::OsuManiaDualV14 => "osu-mania-dual-v14",
            Self::QuaverV1 => "quaver-v1",
            Self::OverKeyOsuV1 => "overkey-osu-v1",
            Self::OverKeyQuaV1 => "overkey-qua-v1",
        }
    }

    fn target(self) -> Box<dyn Target> {
        match self {
            Self::OsuManiaV14 => Box::new(bmir::osu::OsuBackend::new()),
            Self::OsuManiaDualV14 => Box::new(bmir::osu::OsuBackend::dual_stage()),
            Self::QuaverV1 => Box::new(bmir::quaver::QuaverBackend::new()),
            Self::OverKeyOsuV1 => Box::new(bmir::overkey::OverKeyTarget::new()),
            Self::OverKeyQuaV1 => Box::new(bmir::overkey::OverKeyQuaTarget::new()),
        }
    }

    pub fn descriptor(self) -> TargetDescriptor {
        self.target().descriptor().clone()
    }

    /// Options for this target, or `None` when it has no difficulty settings.
    pub fn options(self, osu: OsuOptions) -> Option<TargetOptions> {
        match self.descriptor().backend {
            TargetBackend::Osu => Some(TargetOptions::Osu(osu)),
            TargetBackend::OverKey => Some(TargetOptions::OverKey(osu)),
            TargetBackend::Quaver => {
                (osu == OsuOptions::default()).then_some(TargetOptions::Quaver(QuaverOptions))
            }
        }
    }

    /// File extension of the game's map-set archive.
    pub fn archive_extension(self) -> &'static str {
        if self.descriptor().extension == "qua" {
            "qp"
        } else {
            "osz"
        }
    }

    pub fn emit(self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
        self.target().emit(chart, options)
    }
}
