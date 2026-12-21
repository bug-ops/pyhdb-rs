//! Offline check of the `DAYDATE` read rule: the label that `hdbconnect` renders for every raw
//! value parses to that raw value's day, with raw 0 to 2 saturated to 0001-01-01.
//!
//! The expected value is computed here from the raw number alone, so the test needs neither
//! the Lean oracle nor the temporal kernel's own inverse.

use hdbconnect_arrow::formal::parse_date;
use hdbconnect_formal_tests::upstream_render::{DAYDATE_RAW_MAX, render_daydate};

/// Days from 1970-01-01 to 0001-01-01.
const FIRST_DAY: i32 = -719_162;
/// Raw `DAYDATE` of 1970-01-01.
const EPOCH_RAW: i32 = 719_165;

#[test]
fn parse_date_inverts_the_rendered_label_for_every_raw_value() {
    for raw in 0..=DAYDATE_RAW_MAX {
        let label = render_daydate(raw);
        let expected = (raw - EPOCH_RAW).max(FIRST_DAY);
        assert_eq!(parse_date(&label), Ok(expected), "raw {raw}, label {label}");
    }
}

#[test]
fn parse_date_reads_pre_gregorian_labels_as_the_day_hana_counts() {
    assert_eq!(render_daydate(547_560), "1500-02-20");
    assert_eq!(parse_date("1500-02-20"), Ok(547_560 - EPOCH_RAW));
    assert_eq!(render_daydate(738_886), "2023-12-30");
}
