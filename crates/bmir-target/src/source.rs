use bmir_core::{ObjectId, Time};

/// Identity in the original BMIR, retained throughout target lowering.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SourceRef {
    /// Stable source object identity.
    Object(ObjectId),
    /// Timing is unique by original time, including meter-only points.
    TimingPoint(Time),
    /// Scroll is unique by original time within its own source collection.
    ScrollPoint(Time),
    /// Source metadata/media JSON path.
    Metadata(String),
}

impl SourceRef {
    /// Construct a metadata source identity from a stable JSON path.
    pub fn metadata(path: impl Into<String>) -> Self {
        Self::Metadata(path.into())
    }

    /// Return the original time for timing/scroll identities, or `None` otherwise.
    pub fn original_time(&self) -> Option<Time> {
        match self {
            Self::TimingPoint(time) | Self::ScrollPoint(time) => Some(*time),
            Self::Object(_) | Self::Metadata(_) => None,
        }
    }
}
