use crate::{Diagnostic, LossRecord};

/// Checked counts of values changed by native target quantization.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct QuantizationReport {
    /// Object, hold-tail and preview timestamps whose lowered value differs from the original.
    pub object_time_values_changed: u64,
    /// Timing and effective-scroll timestamps whose native value differs from the original.
    pub control_time_values_changed: u64,
    /// Tempo and retained scroll numeric fields whose native value differs from the exact value.
    pub non_time_numeric_values_changed: u64,
}

impl QuantizationReport {
    /// Return `true` when no retained value changed.
    pub const fn is_empty(self) -> bool {
        self.object_time_values_changed == 0
            && self.control_time_values_changed == 0
            && self.non_time_numeric_values_changed == 0
    }

    /// Sum every changed-field counter, returning `None` on `u64` overflow.
    pub const fn total_changed(self) -> Option<u64> {
        let Some(subtotal) = self
            .object_time_values_changed
            .checked_add(self.control_time_values_changed)
        else {
            return None;
        };
        subtotal.checked_add(self.non_time_numeric_values_changed)
    }

    /// Combine two reports with independently checked counters.
    ///
    /// # Errors
    ///
    /// Returns [`CounterOverflow`] identifying the first counter whose sum overflows `u64`.
    pub fn checked_add(self, other: Self) -> Result<Self, CounterOverflow> {
        Ok(Self {
            object_time_values_changed: add_counter(
                self.object_time_values_changed,
                other.object_time_values_changed,
                CounterKind::ObjectTime,
            )?,
            control_time_values_changed: add_counter(
                self.control_time_values_changed,
                other.control_time_values_changed,
                CounterKind::ControlTime,
            )?,
            non_time_numeric_values_changed: add_counter(
                self.non_time_numeric_values_changed,
                other.non_time_numeric_values_changed,
                CounterKind::NonTimeNumeric,
            )?,
        })
    }

    /// Increment the object-time counter when `changed` is true.
    ///
    /// # Errors
    ///
    /// Returns [`CounterOverflow`] instead of wrapping the object-time counter.
    pub fn record_object_time(&mut self, changed: bool) -> Result<(), CounterOverflow> {
        increment_if(
            &mut self.object_time_values_changed,
            changed,
            CounterKind::ObjectTime,
        )
    }

    /// Increment the control-time counter when `changed` is true.
    ///
    /// # Errors
    ///
    /// Returns [`CounterOverflow`] instead of wrapping the control-time counter.
    pub fn record_control_time(&mut self, changed: bool) -> Result<(), CounterOverflow> {
        increment_if(
            &mut self.control_time_values_changed,
            changed,
            CounterKind::ControlTime,
        )
    }

    /// Increment the non-time numeric counter when `changed` is true.
    ///
    /// # Errors
    ///
    /// Returns [`CounterOverflow`] instead of wrapping the non-time numeric counter.
    pub fn record_numeric(&mut self, changed: bool) -> Result<(), CounterOverflow> {
        increment_if(
            &mut self.non_time_numeric_values_changed,
            changed,
            CounterKind::NonTimeNumeric,
        )
    }

    /// Merge `other` into this report without allowing arithmetic wraparound.
    ///
    /// # Errors
    ///
    /// Returns [`CounterOverflow`] without modifying this report if any sum overflows.
    pub fn merge_assign(&mut self, other: Self) -> Result<(), CounterOverflow> {
        *self = self.checked_add(other)?;
        Ok(())
    }
}

/// Identifies which checked quantization counter overflowed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CounterKind {
    /// Object, hold-tail or preview time values.
    ObjectTime,
    /// Timing or effective-scroll time values.
    ControlTime,
    /// Tempo or retained scroll numeric values.
    NonTimeNumeric,
}

/// Error raised instead of wrapping a quantization counter.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("checked {kind:?} quantization counter overflow")]
pub struct CounterOverflow {
    /// Counter for which checked addition failed.
    pub kind: CounterKind,
}

fn add_counter(left: u64, right: u64, kind: CounterKind) -> Result<u64, CounterOverflow> {
    left.checked_add(right).ok_or(CounterOverflow { kind })
}

fn increment_if(
    counter: &mut u64,
    changed: bool,
    kind: CounterKind,
) -> Result<(), CounterOverflow> {
    if changed {
        *counter = counter.checked_add(1).ok_or(CounterOverflow { kind })?;
    }
    Ok(())
}

/// Complete semantic-loss and numeric-quantization audit for one lowering.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LoweringReport {
    /// Actual losses, canonically merged by category after lowering.
    pub losses: Vec<LossRecord>,
    /// Counts of changed target fields, not one global rounding count.
    pub quantization: QuantizationReport,
}

impl LoweringReport {
    /// Merge records by category, then sort and deduplicate nested collections.
    pub fn canonicalize(&mut self) {
        let mut merged = std::collections::BTreeMap::<crate::LossCategory, LossRecord>::new();
        for mut loss in std::mem::take(&mut self.losses) {
            loss.object_ids.sort();
            loss.object_ids.dedup();
            crate::sort_locations(&mut loss.locations);
            merged
                .entry(loss.category)
                .and_modify(|existing| {
                    existing.object_ids.extend(loss.object_ids.clone());
                    existing.locations.extend(loss.locations.clone());
                })
                .or_insert(loss);
        }
        self.losses = merged
            .into_values()
            .map(|mut loss| {
                loss.object_ids.sort();
                loss.object_ids.dedup();
                crate::sort_locations(&mut loss.locations);
                if loss.category == crate::LossCategory::DropScroll {
                    loss.object_ids.clear();
                }
                loss
            })
            .collect();
    }

    /// Build `W_QUANTIZATION_SUMMARY` when at least one counter is nonzero.
    pub fn quantization_diagnostic(&self, target: bmir_core::TargetId) -> Option<Diagnostic> {
        (!self.quantization.is_empty()).then(|| {
            crate::target_warning(
                target,
                "W_QUANTIZATION_SUMMARY",
                format!(
                    "lowered values changed: {} object time, {} control time, {} non-time numeric",
                    self.quantization.object_time_values_changed,
                    self.quantization.control_time_values_changed,
                    self.quantization.non_time_numeric_values_changed
                ),
            )
        })
    }
}
