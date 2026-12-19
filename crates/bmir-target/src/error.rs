use bmir_core::TargetId;

/// Structured target-option error convertible to `E_TARGET_OPTIONS`.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct EmitOptionsError {
    /// Target whose options failed validation.
    pub target: TargetId,
    /// Human-readable validation detail.
    pub message: String,
}

impl EmitOptionsError {
    /// Construct an option error associated with a stable target identity.
    pub fn new(target: TargetId, message: impl Into<String>) -> Self {
        Self {
            target,
            message: message.into(),
        }
    }
}
