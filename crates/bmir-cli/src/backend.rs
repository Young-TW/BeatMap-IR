use bmir_core::Chart;
use bmir_target::{Emission, EmitFailure, EmitOptions, Target, TargetDescriptor};
use clap::ValueEnum;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, ValueEnum)]
pub(crate) enum TargetChoice {
    #[value(name = "osu-mania-v14")]
    OsuManiaV14,
    #[value(name = "quaver-v1")]
    QuaverV1,
    #[value(name = "overkey-osu-v1")]
    OverKeyOsuV1,
}

impl TargetChoice {
    pub const ALL: [Self; 3] = [Self::OsuManiaV14, Self::QuaverV1, Self::OverKeyOsuV1];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OsuManiaV14 => "osu-mania-v14",
            Self::QuaverV1 => "quaver-v1",
            Self::OverKeyOsuV1 => "overkey-osu-v1",
        }
    }

    pub fn descriptor(self) -> TargetDescriptor {
        match self {
            Self::OsuManiaV14 => bmir::osu::OsuBackend::new().descriptor().clone(),
            Self::QuaverV1 => bmir::quaver::QuaverBackend::new().descriptor().clone(),
            Self::OverKeyOsuV1 => bmir::overkey::descriptor(),
        }
    }

    pub fn emit(self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
        match self {
            Self::OsuManiaV14 => bmir::osu::OsuBackend::new().emit(chart, options),
            Self::QuaverV1 => bmir::quaver::QuaverBackend::new().emit(chart, options),
            Self::OverKeyOsuV1 => bmir::overkey::emit(chart, options),
        }
    }
}
