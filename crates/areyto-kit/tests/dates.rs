//! Written dates as spans of time.

use areyto_api::names::precision;
use areyto_kit::dates::{date, parse};

fn span(text: &str) -> Option<(i64, i64, &'static str)> {
    parse(text).map(|s| (s.start.seconds(), s.end.seconds(), s.precision))
}

#[test]
fn a_day_a_month_and_a_year_span_what_they_name() {
    // 2010-07-16 is day 14_806 since 1970-01-01.
    let day = 14_806 * 86_400;
    assert_eq!(
        span("2010-07-16"),
        Some((day, day + 86_400, precision::DAY))
    );
    assert_eq!(
        span("2010-07"),
        Some((14_791 * 86_400, 14_822 * 86_400, precision::MONTH))
    );
    assert_eq!(
        span("2010"),
        Some((14_610 * 86_400, 14_975 * 86_400, precision::YEAR))
    );
    assert_eq!(span("1970-01-01"), Some((0, 86_400, precision::DAY)));
}

#[test]
fn a_time_of_day_makes_it_a_second() {
    let at = 14_806 * 86_400 + 12 * 3600 + 30 * 60 + 5;
    assert_eq!(
        span("2010-07-16T12:30:05Z"),
        Some((at, at + 1, precision::SECOND))
    );
    assert_eq!(
        span("2010:07:16 12:30:05"),
        Some((at, at + 1, precision::SECOND)),
        "as EXIF writes it"
    );
    assert_eq!(
        span("2010-07-16 12:30"),
        Some((at - 5, at - 4, precision::SECOND))
    );
}

#[test]
fn leap_days_and_month_ends_are_checked() {
    assert!(parse("2000-02-29").is_some());
    assert!(parse("1900-02-29").is_none());
    assert!(parse("2011-04-31").is_none());
    assert_eq!(
        date(2012, Some(12), None).map(|s| s.end.seconds()),
        Some(15_706 * 86_400)
    );
    assert_eq!(date(2012, None, Some(3)), None, "a day without its month");
}

#[test]
fn what_is_not_a_date_is_none() {
    for text in [
        "",
        "10",
        "2010-7-16",
        "2010-13",
        "2010-07-16-01",
        "0000",
        "2010-07-16T25:00",
        "July 2010",
        "2010 12:00",
    ] {
        assert_eq!(parse(text), None, "{text:?}");
    }
}

#[test]
fn a_timestamp_is_written_as_its_day() {
    use areyto_kit::dates::day;
    for text in [
        "1970-01-01",
        "2000-02-29",
        "2010-07-16",
        "2012-12-31",
        "1969-12-31",
        "9999-12-30",
    ] {
        let span = parse(text).expect("a date");
        assert_eq!(day(span.start), text);
    }
    let noon = parse("2010-07-16T12:00").expect("a time");
    assert_eq!(day(noon.start), "2010-07-16");
}
