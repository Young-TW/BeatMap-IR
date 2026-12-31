use std::collections::BTreeSet;

use bmir_core::Chart;
use bmir_target::{
    Emission, EmitFailure, EmitOptions, OsuOptions, QuaverOptions, Target, TargetBackend,
    TargetDescriptor, TargetOptions,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
/// A game format this workspace can produce.
pub enum BuiltinTarget {
    OsuManiaV14,
    OsuManiaDualV14,
    QuaverV1,
    OverKeyOsuV1,
    OverKeyQuaV1,
}

impl BuiltinTarget {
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

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|target| target.as_str() == id)
    }

    fn target(self) -> Box<dyn Target> {
        match self {
            Self::OsuManiaV14 => Box::new(bmir_osu::OsuBackend::new()),
            Self::OsuManiaDualV14 => Box::new(bmir_osu::OsuBackend::dual_stage()),
            Self::QuaverV1 => Box::new(bmir_quaver::QuaverBackend::new()),
            Self::OverKeyOsuV1 => Box::new(bmir_overkey::OverKeyTarget::new()),
            Self::OverKeyQuaV1 => Box::new(bmir_overkey::OverKeyQuaTarget::new()),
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

    /// # Errors
    ///
    /// Returns every reason why the target cannot represent the chart.
    pub fn emit(self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
        self.target().emit(chart, options)
    }
}

/// Lowercase chart filenames already used in one bundle.
#[derive(Clone, Debug, Default)]
pub struct ChartNames(BTreeSet<String>);

impl ChartNames {
    /// Reserve `name`, or a numbered variant of it. Names such as "Hyper" and
    /// "Hyper+" become equal in safe filenames.
    pub fn reserve(&mut self, name: &str) -> String {
        if self.0.insert(name.to_lowercase()) {
            return name.to_owned();
        }
        let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
        let stem: String = stem.chars().take(110).collect();
        let mut number = 2;
        loop {
            let name = format!("{stem}-{number}.{extension}");
            if self.0.insert(name.to_lowercase()) {
                return name;
            }
            number += 1;
        }
    }

    /// Lower one chart under a filename which is unique in this bundle.
    ///
    /// # Errors
    ///
    /// Returns every reason why the target cannot represent the chart.
    pub fn emit(
        &mut self,
        target: BuiltinTarget,
        chart: &Chart,
        options: &EmitOptions,
    ) -> Result<Emission, EmitFailure> {
        let mut emission = target.emit(chart, options)?;
        let wanted = emission.files[0].path.as_str().to_owned();
        let name = self.reserve(&wanted);
        if name != wanted {
            let stem = name.rsplit_once('.').map_or(&*name, |(stem, _)| stem);
            let options = EmitOptions {
                chart_stem: Some(stem.to_owned()),
                ..options.clone()
            };
            emission = target.emit(chart, &options)?;
        }
        emission.canonicalize();
        Ok(emission)
    }
}
