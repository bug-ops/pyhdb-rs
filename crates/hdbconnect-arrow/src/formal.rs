//! Re-export of the numeric and temporal kernels for the formal differential tests (#411).
//!
//! The `hdbconnect-formal-tests` crate and the acceptance tests compare these exact
//! functions with the Lean model in `formal/`. The module exists only under the
//! `test-utils` feature and is not part of the public API.

pub use crate::kernels::decimal::{
    Inexact, rescale_i128, rescale_to_i128, rescale_to_i256, round_half_even,
};
pub use crate::kernels::decimal_parameter::{
    DecimalBindError, DecimalFit, Layout, check, fit_fixed, fit_floating, shortened,
};
pub use crate::kernels::temporal::{
    CivilDate, TemporalError, TimeOfDay, days_from_civil, parse_date, parse_datetime,
    parse_datetime_label, parse_datetime_micros, parse_time,
};
