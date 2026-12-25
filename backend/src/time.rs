//! Lengths of time counted in days.

use jiff::SignedDuration;

/// A length of `count` days of 24 hours.
///
/// jiff leaves this out because a day on the calendar can be longer or shorter. Everything that
/// uses it compares moments in UTC, where it cannot.
pub const fn days(count: i64) -> SignedDuration {
    SignedDuration::from_hours(count * 24)
}
