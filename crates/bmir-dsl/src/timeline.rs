use std::collections::BTreeMap;

use bmir_core::{Rational, Time};

/// Exact conversion from beats to microseconds.
pub(crate) struct Timeline {
    /// Beat, exact time, and beat length of every tempo section.
    sections: Vec<(Rational, Rational, Rational)>,
}

impl Timeline {
    /// `offset` is the time of beat zero in microseconds.
    pub fn new(tempo: &BTreeMap<Rational, Rational>, offset: Rational) -> Option<Self> {
        let mut sections: Vec<(Rational, Rational, Rational)> = Vec::new();
        for (beat, beat_length) in tempo {
            let time = match sections.last() {
                Some(section) => position(*section, *beat)?,
                None => Rational::zero(),
            };
            sections.push((*beat, time, *beat_length));
        }
        let mut timeline = Self { sections };
        let zero = timeline.exact(Rational::zero())?;
        let shift = offset.checked_sub(zero).ok()?;
        for section in &mut timeline.sections {
            section.1 = section.1.checked_add(shift).ok()?;
        }
        Some(timeline)
    }

    fn exact(&self, beat: Rational) -> Option<Rational> {
        let index = self
            .sections
            .partition_point(|(start, _, _)| *start <= beat)
            .saturating_sub(1);
        position(*self.sections.get(index)?, beat)
    }

    /// Rounded once, half up, from the exact position.
    pub fn time(&self, beat: Rational) -> Option<Time> {
        let half = Rational::new(1, 2).ok()?;
        let value = self.exact(beat)?.checked_add(half).ok()?;
        i64::try_from(value.numerator().div_euclid(value.denominator()))
            .ok()
            .map(Time)
    }
}

fn position(section: (Rational, Rational, Rational), beat: Rational) -> Option<Rational> {
    let (start, time, beat_length) = section;
    beat.checked_sub(start)
        .and_then(|beats| beats.checked_mul(beat_length))
        .and_then(|elapsed| elapsed.checked_add(time))
        .ok()
}
