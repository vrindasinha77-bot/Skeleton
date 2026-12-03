//! Pillar 3, the Translator, for flight bookings.
//!
//! Incoming booking text is validated and standardized before it reaches the
//! Brain or the WAL: flight numbers ("bm 402" -> "BM402"), routes ("del" ->
//! "DEL"), dates ("5/12/2026" -> "2026-12-05"), seats and passenger names.
//!
//! Old clients send only `passenger_name`, `seat` and `amount`. Those requests
//! are accepted exactly as before (apart from control characters, which would
//! break the one-record-per-line ledger). The strict rules apply as soon as a
//! request carries any flight detail.
//!
//! Errors carry only field names and lengths in their detail, never the
//! values, because the detail is logged.

use crate::error::{AppError, ErrorCode};

/// Longest passenger name accepted in strict mode.
pub const NAME_MAX_CHARS: usize = 60;
/// Largest fare accepted in strict mode.
pub const AMOUNT_MAX: f64 = 1_000_000.0;
/// How far ahead a flight can be booked, in days.
pub const BOOKING_WINDOW_DAYS: i64 = 365;
/// A flight dated one day before today (UTC) is still accepted, so a traveller
/// ahead of UTC can book "today".
pub const PAST_GRACE_DAYS: i64 = 1;

/// A calendar date in the proleptic Gregorian calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

impl Date {
    /// `None` unless the date exists (no 31 April, no 29 February in a common year).
    pub fn new(year: i32, month: u32, day: u32) -> Option<Date> {
        let real = (1..=9999).contains(&year) && (1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month);
        real.then_some(Date { year, month, day })
    }

    /// Days since 1970-01-01 (negative before it).
    pub fn to_days(self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The date `days` after 1970-01-01.
    pub fn from_days(days: i64) -> Date {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Date { year, month, day }
    }

    /// `YYYY-MM-DD`.
    pub fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Today's date in UTC. A clock set before 1970 gives 1970-01-01.
pub fn today_utc() -> Date {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Date::from_days((secs / 86_400) as i64)
}

/// Reads `YYYY-MM-DD`, `DD/MM/YYYY` or `DD-MM-YYYY` into a real date.
pub fn parse_date(text: &str) -> Option<Date> {
    let text = text.trim();
    let digits = |s: &str, min: usize, max: usize| -> Option<u32> {
        (s.len() >= min && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
    };
    let dashed: Vec<&str> = text.split('-').collect();
    if let [a, b, c] = dashed[..] {
        // 2026-12-05 (year first), else 05-12-2026 (day first).
        if a.len() == 4 {
            return Date::new(digits(a, 4, 4)? as i32, digits(b, 1, 2)?, digits(c, 1, 2)?);
        }
        return Date::new(digits(c, 4, 4)? as i32, digits(b, 1, 2)?, digits(a, 1, 2)?);
    }
    let slash: Vec<&str> = text.split('/').collect();
    if let [d, m, y] = slash[..] {
        return Date::new(digits(y, 4, 4)? as i32, digits(m, 1, 2)?, digits(d, 1, 2)?);
    }
    None
}

/// What a client sent, before translation.
pub struct RawBooking<'a> {
    pub passenger_name: &'a str,
    pub seat: &'a str,
    pub amount: f64,
    pub flight_number: Option<&'a str>,
    pub origin: Option<&'a str>,
    pub destination: Option<&'a str>,
    pub date: Option<&'a str>,
}

/// The flight a booking is for, in standard form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlightDetails {
    pub flight_number: String,
    pub origin: String,
    pub destination: String,
    /// `YYYY-MM-DD`.
    pub date: String,
}

/// A booking in the form the ledger stores.
#[derive(Debug, Clone, PartialEq)]
pub struct Booking {
    pub passenger_name: String,
    pub seat: String,
    pub amount: f64,
    pub details: Option<FlightDetails>,
}

impl Booking {
    /// The record data written to the WAL and the Brain.
    ///
    /// Without flight details it is `Asha -> Seat 14A`, as it always was. With
    /// them it is `Asha -> Seat 14A, flight BM402 DEL-BOM on 2026-12-05`.
    pub fn ledger_line(&self) -> String {
        match &self.details {
            None => format!("{} -> Seat {}", self.passenger_name, self.seat),
            Some(d) => format!(
                "{} -> Seat {}, flight {} {}-{} on {}",
                self.passenger_name, self.seat, d.flight_number, d.origin, d.destination, d.date
            ),
        }
    }
}

fn invalid(field: &str, why: &str) -> AppError {
    AppError::new(ErrorCode::BookingInvalid, format!("{} {}", field, why))
}

fn without_controls(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

fn translate_name(raw: &str) -> Result<String, AppError> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars = name.chars().count();
    if chars == 0 || chars > NAME_MAX_CHARS {
        return Err(invalid("passenger_name", &format!("must be 1 to {} characters (chars={})", NAME_MAX_CHARS, chars)));
    }
    if !name.chars().all(|c| c.is_alphabetic() || matches!(c, ' ' | '-' | '\'' | '.')) || !name.chars().any(char::is_alphabetic) {
        return Err(invalid("passenger_name", "may hold only letters, spaces, hyphens, apostrophes and full stops"));
    }
    Ok(name)
}

fn translate_seat(raw: &str) -> Result<String, AppError> {
    let seat = raw.trim().to_ascii_uppercase();
    if !seat.is_ascii() {
        // Also keeps `split_at` below on a character boundary.
        return Err(invalid("seat", &format!("must be a row 1 to 99 and a letter A to K (chars={})", seat.chars().count())));
    }
    let row_len = seat.len().saturating_sub(1);
    let (row, letter) = seat.split_at(row_len);
    let row_ok = (1..=2).contains(&row.len()) && row.bytes().all(|b| b.is_ascii_digit()) && row.parse::<u32>().is_ok_and(|r| r >= 1);
    let letter_ok = letter.len() == 1 && matches!(letter.as_bytes()[0], b'A'..=b'K');
    if !(row_ok && letter_ok) {
        return Err(invalid("seat", &format!("must be a row 1 to 99 and a letter A to K (chars={})", seat.chars().count())));
    }
    Ok(seat)
}

fn translate_amount(amount: f64) -> Result<f64, AppError> {
    if !amount.is_finite() || !(0.0..=AMOUNT_MAX).contains(&amount) {
        return Err(invalid("amount", &format!("must be from 0 to {}", AMOUNT_MAX)));
    }
    Ok(amount)
}

/// "bm 402", "BM-402" -> "BM402": a two-character airline code (letters or
/// digits, at least one letter) and one to four digits.
fn translate_flight_number(raw: &str) -> Result<String, AppError> {
    let number: String = raw.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_ascii_uppercase();
    if !number.is_ascii() {
        // Also keeps `split_at` below on a character boundary.
        return Err(invalid("flight_number", &format!("must be an airline code and 1 to 4 digits (chars={})", number.chars().count())));
    }
    let (code, digits) = number.split_at(number.len().min(2));
    let code_ok = code.len() == 2 && code.bytes().all(|b| b.is_ascii_alphanumeric()) && code.bytes().any(|b| b.is_ascii_alphabetic());
    let digits_ok = (1..=4).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    if !(code_ok && digits_ok) {
        return Err(invalid("flight_number", &format!("must be an airline code and 1 to 4 digits (chars={})", number.chars().count())));
    }
    Ok(number)
}

fn translate_airport(field: &str, raw: &str) -> Result<String, AppError> {
    let code = raw.trim().to_ascii_uppercase();
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(invalid(field, &format!("must be a 3-letter airport code (chars={})", code.chars().count())));
    }
    Ok(code)
}

fn translate_date(raw: &str, today: Date) -> Result<String, AppError> {
    let date = parse_date(raw).ok_or_else(|| invalid("date", &format!("is not a real date (chars={})", raw.trim().chars().count())))?;
    let ahead = date.to_days() - today.to_days();
    if ahead < -PAST_GRACE_DAYS {
        return Err(invalid("date", "is in the past"));
    }
    if ahead > BOOKING_WINDOW_DAYS {
        return Err(invalid("date", &format!("is more than {} days ahead", BOOKING_WINDOW_DAYS)));
    }
    Ok(date.iso())
}

/// Validates and standardizes a booking. `today` is passed in so the date
/// window can be tested.
pub fn translate(raw: &RawBooking, today: Date) -> Result<Booking, AppError> {
    let given = [raw.flight_number, raw.origin, raw.destination, raw.date];
    if given.iter().all(Option::is_none) {
        // An old-style request: accepted as it always was.
        return Ok(Booking {
            passenger_name: without_controls(raw.passenger_name),
            seat: without_controls(raw.seat),
            amount: raw.amount,
            details: None,
        });
    }
    let [Some(flight_number), Some(origin), Some(destination), Some(date)] = given else {
        return Err(invalid("flight details", "must give flight_number, origin, destination and date together"));
    };
    let passenger_name = translate_name(raw.passenger_name)?;
    let seat = translate_seat(raw.seat)?;
    let amount = translate_amount(raw.amount)?;
    let flight_number = translate_flight_number(flight_number)?;
    let origin = translate_airport("origin", origin)?;
    let destination = translate_airport("destination", destination)?;
    if origin == destination {
        return Err(invalid("route", "must have different origin and destination"));
    }
    let date = translate_date(date, today)?;
    Ok(Booking { passenger_name, seat, amount, details: Some(FlightDetails { flight_number, origin, destination, date }) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: Date = Date { year: 2026, month: 12, day: 3 };

    fn raw<'a>() -> RawBooking<'a> {
        RawBooking {
            passenger_name: "Asha Rao",
            seat: "14a",
            amount: 199.5,
            flight_number: Some("bm 402"),
            origin: Some(" del "),
            destination: Some("bom"),
            date: Some("2026-12-05"),
        }
    }

    fn code(result: Result<Booking, AppError>) -> ErrorCode {
        result.expect_err("should be rejected").code
    }

    #[test]
    fn dates_round_trip_through_day_numbers() {
        for (y, m, d) in [(1970, 1, 1), (2000, 2, 29), (2024, 2, 29), (2026, 12, 3), (1969, 12, 31), (2100, 3, 1)] {
            let date = Date::new(y, m, d).unwrap();
            assert_eq!(Date::from_days(date.to_days()), date);
        }
        assert_eq!(Date::new(1970, 1, 1).unwrap().to_days(), 0);
        assert_eq!(Date::new(2026, 12, 3).unwrap().to_days() - Date::new(2026, 12, 2).unwrap().to_days(), 1);
    }

    #[test]
    fn only_real_dates_exist() {
        assert!(Date::new(2024, 2, 29).is_some());
        assert!(Date::new(2026, 2, 29).is_none());
        assert!(Date::new(2100, 2, 29).is_none(), "2100 is not a leap year");
        assert!(Date::new(2000, 2, 29).is_some());
        assert!(Date::new(2026, 4, 31).is_none());
        assert!(Date::new(2026, 13, 1).is_none());
        assert!(Date::new(2026, 0, 1).is_none());
        assert!(Date::new(2026, 1, 0).is_none());
    }

    #[test]
    fn dates_are_read_in_three_shapes_and_standardized() {
        for text in ["2026-12-05", "5/12/2026", "05/12/2026", "05-12-2026", " 2026-12-05 "] {
            assert_eq!(parse_date(text).map(Date::iso).as_deref(), Some("2026-12-05"), "{:?}", text);
        }
        for text in ["", "tomorrow", "2026-12", "2026-12-05-01", "12/05", "2026/12/05", "2026-1x-05", "99-99-9999", "2026-02-30"] {
            assert_eq!(parse_date(text), None, "{:?}", text);
        }
    }

    #[test]
    fn a_good_booking_is_standardized() {
        let booking = translate(&raw(), TODAY).unwrap();
        assert_eq!(booking.seat, "14A");
        assert_eq!(booking.details.as_ref().unwrap().flight_number, "BM402");
        assert_eq!(booking.details.as_ref().unwrap().origin, "DEL");
        assert_eq!(booking.ledger_line(), "Asha Rao -> Seat 14A, flight BM402 DEL-BOM on 2026-12-05");
    }

    #[test]
    fn old_style_requests_are_unchanged() {
        for (name, seat) in [("Asha", "14A"), ("A", "1A"), ("  ", "7Z"), ("Zephyrine-Quill", "7Z"), ("x y", "whatever")] {
            let booking = translate(&RawBooking { passenger_name: name, seat, amount: -5.0, flight_number: None, origin: None, destination: None, date: None }, TODAY).unwrap();
            assert_eq!((booking.passenger_name.as_str(), booking.seat.as_str(), booking.amount), (name, seat, -5.0));
            assert_eq!(booking.ledger_line(), format!("{} -> Seat {}", name, seat));
        }
    }

    #[test]
    fn an_old_style_request_cannot_break_the_one_line_per_record_ledger() {
        let booking = translate(&RawBooking { passenger_name: "A\nB\r\u{7}C", seat: "1\t2", amount: 0.0, flight_number: None, origin: None, destination: None, date: None }, TODAY).unwrap();
        assert!(!booking.ledger_line().contains(['\n', '\r', '\t', '\u{7}']));
    }

    #[test]
    fn flight_details_must_come_together() {
        for missing in 0..4 {
            let mut r = raw();
            match missing {
                0 => r.flight_number = None,
                1 => r.origin = None,
                2 => r.destination = None,
                _ => r.date = None,
            }
            assert_eq!(code(translate(&r, TODAY)), ErrorCode::BookingInvalid, "missing field {}", missing);
        }
    }

    #[test]
    fn flight_numbers_are_an_airline_code_and_one_to_four_digits() {
        for (typed, standard) in [("bm402", "BM402"), ("BM 402", "BM402"), ("bm-402", "BM402"), ("6e201", "6E201"), ("AI1", "AI1"), ("ai 1234", "AI1234")] {
            let mut r = raw();
            r.flight_number = Some(typed);
            assert_eq!(translate(&r, TODAY).unwrap().details.unwrap().flight_number, standard, "{:?}", typed);
        }
        for typed in ["", "BMX402", "BM", "BM12345", "12345", "11402", "BM4O2", "BM 40 2 9 9", "--", "B\u{e9}402", "\u{e9}\u{e9}1"] {
            let mut r = raw();
            r.flight_number = Some(typed);
            assert_eq!(code(translate(&r, TODAY)), ErrorCode::BookingInvalid, "{:?}", typed);
        }
    }

    #[test]
    fn routes_need_two_different_three_letter_airport_codes() {
        let mut same = raw();
        same.destination = Some("DEL");
        assert_eq!(code(translate(&same, TODAY)), ErrorCode::BookingInvalid);
        for bad in ["", "DE", "DELH", "D3L", "D L", "12", "\u{e9}\u{e9}\u{e9}"] {
            let mut r = raw();
            r.origin = Some(bad);
            assert_eq!(code(translate(&r, TODAY)), ErrorCode::BookingInvalid, "origin {:?}", bad);
            let mut r = raw();
            r.destination = Some(bad);
            assert_eq!(code(translate(&r, TODAY)), ErrorCode::BookingInvalid, "destination {:?}", bad);
        }
    }

    #[test]
    fn dates_must_be_real_and_inside_the_booking_window() {
        let at = |text: &'static str| {
            let mut r = raw();
            r.date = Some(text);
            translate(&r, TODAY)
        };
        assert!(at("2026-12-03").is_ok(), "today");
        assert!(at("2026-12-02").is_ok(), "yesterday UTC is allowed for travellers ahead of UTC");
        assert!(at("2027-12-03").is_ok(), "exactly 365 days ahead");
        assert_eq!(code(at("2026-12-01")), ErrorCode::BookingInvalid, "two days ago");
        assert_eq!(code(at("2027-12-04")), ErrorCode::BookingInvalid, "366 days ahead");
        assert_eq!(code(at("2027-02-29")), ErrorCode::BookingInvalid, "not a leap year");
        assert_eq!(code(at("next friday")), ErrorCode::BookingInvalid);
        assert_eq!(at("5/12/2026").unwrap().details.unwrap().date, "2026-12-05");
    }

    #[test]
    fn passenger_names_hold_only_name_characters() {
        for (typed, standard) in [("  Asha   Rao ", "Asha Rao"), ("A\nB", "A B"), ("Mary-Jane O'Neil", "Mary-Jane O'Neil"), ("Dr. Who", "Dr. Who"), ("Jos\u{e9} \u{c5}ngstr\u{f6}m", "Jos\u{e9} \u{c5}ngstr\u{f6}m")] {
            let mut r = raw();
            r.passenger_name = typed;
            assert_eq!(translate(&r, TODAY).unwrap().passenger_name, standard);
        }
        for typed in ["", "   ", "R2D2", "Robert'); DROP", "<b>x</b>", "...", "-", &"a".repeat(NAME_MAX_CHARS + 1)] {
            let mut r = raw();
            r.passenger_name = typed;
            assert_eq!(code(translate(&r, TODAY)), ErrorCode::BookingInvalid, "{:?}", typed);
        }
        let mut longest = raw();
        let name = "a".repeat(NAME_MAX_CHARS);
        longest.passenger_name = &name;
        assert!(translate(&longest, TODAY).is_ok());
    }

    #[test]
    fn seats_are_a_row_and_a_letter() {
        for (typed, standard) in [("1a", "1A"), (" 14A ", "14A"), ("99K", "99K"), ("7f", "7F")] {
            let mut r = raw();
            r.seat = typed;
            assert_eq!(translate(&r, TODAY).unwrap().seat, standard);
        }
        for typed in ["", "A", "14", "0A", "100A", "14AA", "A14", "14L", "14Z", "1 4A", "-1A", "14\u{e9}", "\u{e9}"] {
            let mut r = raw();
            r.seat = typed;
            assert_eq!(code(translate(&r, TODAY)), ErrorCode::BookingInvalid, "{:?}", typed);
        }
    }

    #[test]
    fn amounts_are_finite_and_within_range() {
        for ok in [0.0, 0.01, 199.5, AMOUNT_MAX] {
            let mut r = raw();
            r.amount = ok;
            assert_eq!(translate(&r, TODAY).unwrap().amount, ok);
        }
        for bad in [-0.01, AMOUNT_MAX + 1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut r = raw();
            r.amount = bad;
            assert_eq!(code(translate(&r, TODAY)), ErrorCode::BookingInvalid, "{}", bad);
        }
    }

    #[test]
    fn rejection_details_never_contain_what_the_user_typed() {
        let mut r = raw();
        r.passenger_name = "Leakme-Value-123";
        let err = translate(&r, TODAY).unwrap_err();
        assert!(!err.detail.contains("Leakme"), "{}", err.detail);
        let mut r = raw();
        r.flight_number = Some("ZZZsecretZZZ");
        assert!(!translate(&r, TODAY).unwrap_err().detail.contains("secret"));
    }

    #[test]
    fn today_is_a_plausible_date() {
        let today = today_utc();
        assert!(today.year >= 2025 && Date::new(today.year, today.month, today.day).is_some());
    }
}
