//! How a session reading is written: its fields in order, its `bph` the
//! rate set or heard ([`Reading::rate`], null where only guessed, #2566),
//! with the beat rate heard after its measurement.

use super::{Cycle, Measurement, Position, Reading, Reference, ShapeSummary};
use serde::Serialize;

impl Serialize for Reading {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        /// The reading as written: its fields in order, with the beat
        /// rate heard after its measurement.
        #[derive(Serialize)]
        struct Written<'a> {
            label: &'a String,
            position: &'a Position,
            wind_h: &'a Option<f64>,
            date: &'a Option<String>,
            notes: &'a Option<String>,
            duration_s: &'a f64,
            bph: Option<u32>,
            bph_set: &'a Option<u32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            bph_set_from: Option<crate::set_rate::BphFrom>,
            measurement: &'a Measurement,
            #[serde(flatten)]
            measured: Option<crate::timing::MeasuredRate>,
            cycles: &'a Vec<Cycle>,
            shape: &'a Option<ShapeSummary>,
            reference: &'a Option<Reference>,
        }
        // Every field named, so a new one cannot be left unwritten.
        let Reading {
            label,
            position,
            wind_h,
            date,
            notes,
            duration_s,
            bph: _,
            bph_set,
            bph_set_from,
            measurement,
            cycles,
            shape,
            reference,
        } = self;
        Written {
            label,
            position,
            wind_h,
            date,
            notes,
            duration_s,
            bph: self.rate(),
            bph_set,
            bph_set_from: bph_set.and(*bph_set_from),
            measurement,
            measured: self.measured(),
            cycles,
            shape,
            reference,
        }
        .serialize(s)
    }
}

impl Reading {
    /// The beat rate set or heard for this reading, none where it was
    /// only guessed from noise or where the verdict hears no watch
    /// ([`crate::measure::rate_given`], Norm on #2548 and on #2669): what
    /// its JSON's `bph` and a session's header give (#2566).
    pub fn rate(&self) -> Option<u32> {
        let m = &self.measurement;
        crate::measure::rate_given(
            self.bph_set.is_some(),
            m.rate_guessed,
            m.watch_heard,
            m.awaiting,
        )
        .then_some(self.bph)
    }
}
