//! Python's `str()` of the value RDFLib converts a literal to, for pySHACL's
//! `Literal("lexical" = value, ...)` report text.
//!
//! pySHACL prints ` = <str(literal.value)>` whenever RDFLib converted the
//! lexical form and the result differs from it. Scalar numbers and booleans are
//! rendered in `display`; this module covers date-times, durations, binary
//! values and the XML/HTML document types.

use bigdecimal::num_bigint::BigInt;
use bigdecimal::{BigDecimal, RoundingMode};
use oxigraph::model::Literal;

use crate::graph::{RDF, XSD};
use crate::html_fragment::HtmlFragment;

const MICROS_PER_DAY: i64 = 86_400_000_000;

/// The Python rendering of one converted literal value.
pub(crate) struct PythonValue;

impl PythonValue {
    /// `str(literal.value)`, when RDFLib converts this datatype and the lexical form is valid.
    pub(crate) fn render(literal: &Literal) -> Option<String> {
        let datatype = literal.datatype();
        let lexical = literal.value();
        if let Some(local) = datatype.as_str().strip_prefix(XSD) {
            return match local {
                "dateTime" => DateTime::parse(lexical).map(|value| value.to_string()),
                "duration" | "dayTimeDuration" | "yearMonthDuration" => {
                    Duration::parse(lexical).and_then(|value| value.render())
                }
                "hexBinary" => Bytes::hex(lexical).map(|value| value.repr()),
                "base64Binary" => Bytes::base64(lexical).map(|value| value.repr()),
                _ => None,
            };
        }
        match datatype.as_str().strip_prefix(RDF) {
            // RDFLib keeps a minidom node; its str() is the object repr, which
            // pySHACL truncates before " object at 0x".
            Some("XMLLiteral") => {
                XmlFragment::is_well_formed(lexical).then(|| "<xml.dom.minidom.Document".to_owned())
            }
            // pySHACL always installs html5rdf; RDFLib keeps its fragment only
            // when strict parsing raises no error.
            Some("HTML") => HtmlFragment::parses_strictly(lexical)
                .then(|| "<xml.dom.minidom.DocumentFragment".to_owned()),
            _ => None,
        }
    }
}

/// Python `datetime` text: `YYYY-MM-DD HH:MM:SS[.ffffff][+HH:MM]`.
struct DateTime {
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    micros: u32,
    offset: Option<String>,
}

impl DateTime {
    fn parse(lexical: &str) -> Option<Self> {
        let (date, time) = lexical.split_once('T')?;
        let mut date_parts = date.split('-');
        let year = Self::digits(date_parts.next()?, 4)?;
        let month = Self::digits(date_parts.next()?, 2)?;
        let day = Self::digits(date_parts.next()?, 2)?;
        if date_parts.next().is_some() || year == 0 || !(1..=12).contains(&month) {
            return None;
        }
        if day == 0 || day > Self::days_in_month(year, month) {
            return None;
        }
        let (clock, offset) = Self::split_offset(time)?;
        let (whole, fraction) = clock.split_once('.').unwrap_or((clock, ""));
        let mut clock_parts = whole.split(':');
        let hour = Self::digits(clock_parts.next()?, 2)?;
        let minute = Self::digits(clock_parts.next()?, 2)?;
        let second = Self::digits(clock_parts.next()?, 2)?;
        if clock_parts.next().is_some() || minute > 59 || second > 59 {
            return None;
        }
        if !fraction.bytes().all(|byte| byte.is_ascii_digit())
            || (clock.contains('.') && fraction.is_empty())
        {
            return None;
        }
        // Python truncates fractional seconds beyond microseconds.
        let micros = format!("{:0<6}", &fraction[..fraction.len().min(6)])
            .parse::<u32>()
            .ok()?;
        (hour <= 23).then_some(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            micros,
            offset,
        })
    }

    fn digits(text: &str, width: usize) -> Option<u32> {
        (text.len() == width && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
    }

    fn split_offset(time: &str) -> Option<(&str, Option<String>)> {
        if let Some(clock) = time.strip_suffix('Z') {
            return Some((clock, Some("+00:00".to_owned())));
        }
        let Some(index) = time.rfind(['+', '-']) else {
            return Some((time, None));
        };
        let (clock, offset) = time.split_at(index);
        let (hours, minutes) = offset[1..].split_once(':')?;
        let hours = Self::digits(hours, 2)?;
        let minutes = Self::digits(minutes, 2)?;
        if hours > 23 || minutes > 59 {
            return None;
        }
        Some((
            clock,
            Some(format!("{}{hours:02}:{minutes:02}", &offset[..1])),
        ))
    }

    fn days_in_month(year: u32, month: u32) -> u32 {
        match month {
            2 if year.is_multiple_of(4)
                && (!year.is_multiple_of(100) || year.is_multiple_of(400)) =>
            {
                29
            }
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }
}

impl std::fmt::Display for DateTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )?;
        if self.micros != 0 {
            write!(f, ".{:06}", self.micros)?;
        }
        if let Some(offset) = &self.offset {
            f.write_str(offset)?;
        }
        Ok(())
    }
}

/// RDFLib's `parse_xsd_duration`: a `timedelta`, or a `Duration` with years and months.
struct Duration {
    negative: bool,
    years: BigDecimal,
    months: BigDecimal,
    micros: BigInt,
}

impl Duration {
    fn parse(lexical: &str) -> Option<Self> {
        let (negative, rest) = match lexical.as_bytes().first()? {
            b'-' => (true, &lexical[1..]),
            b'+' => (false, &lexical[1..]),
            _ => (false, lexical),
        };
        let rest = rest.strip_prefix('P')?;
        let (date, time) = match rest.split_once('T') {
            Some((date, time)) => (date, Some(time)),
            None => (rest, None),
        };
        let mut fields = [None, None, None, None, None, None, None];
        Self::fields(date, &['Y', 'M', 'W', 'D'], &mut fields[..4])?;
        if let Some(time) = time {
            Self::fields(time, &['H', 'M', 'S'], &mut fields[4..])?;
        }
        if fields.iter().all(Option::is_none) {
            return None;
        }
        let zero = || BigDecimal::from(0);
        let [years, months, weeks, days, hours, minutes, seconds] =
            fields.map(|field| field.unwrap_or_else(zero));
        let total = ((weeks * BigDecimal::from(7) + days) * BigDecimal::from(86_400)
            + hours * BigDecimal::from(3_600)
            + minutes * BigDecimal::from(60)
            + seconds)
            * BigDecimal::from(1_000_000);
        let (micros, _) = total
            .with_scale_round(0, RoundingMode::HalfEven)
            .into_bigint_and_exponent();
        Some(Self {
            negative,
            years,
            months,
            micros,
        })
    }

    /// Parse `<number><designator>` runs in designator order.
    fn fields(text: &str, designators: &[char], into: &mut [Option<BigDecimal>]) -> Option<()> {
        let mut rest = text;
        let mut next = 0;
        while !rest.is_empty() {
            let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))?;
            let (number, tail) = rest.split_at(end);
            let designator = tail.chars().next()?;
            let position = designators[next..].iter().position(|&d| d == designator)? + next;
            if number.is_empty() || !number.starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            into[position] = Some(number.replace(',', ".").parse().ok()?);
            next = position + 1;
            rest = &tail[designator.len_utf8()..];
        }
        Some(())
    }

    fn render(self) -> Option<String> {
        let zero = BigDecimal::from(0);
        let sign = if self.negative { -1 } else { 1 };
        let micros = self.micros * BigInt::from(sign);
        if self.years == zero && self.months == zero {
            return Some(TimeDelta::new(micros).to_string());
        }
        let factor = BigDecimal::from(sign);
        let (mut years, months): (BigDecimal, BigDecimal) =
            (self.years * &factor, self.months * &factor);
        // RDFLib normalises months into [0, 12) with floor division.
        let twelve = BigDecimal::from(12);
        let carry: BigDecimal =
            (months.clone() / twelve.clone()).with_scale_round(0, RoundingMode::Floor);
        let months = months - &carry * &twelve;
        years += carry;
        let delta = TimeDelta::new(micros);
        let mut parts = Vec::new();
        if years != zero {
            parts.push(format!("{} years", Self::truncated(&years)));
        }
        if months != zero {
            let unit = if months <= 1 { "month" } else { "months" };
            parts.push(format!("{} {unit}", Self::truncated(&months)));
        }
        parts.push(delta.to_string());
        Some(parts.join(", "))
    }

    /// Python's `"%d" % Decimal(...)` truncates towards zero.
    fn truncated(value: &BigDecimal) -> BigInt {
        value
            .with_scale_round(0, RoundingMode::Down)
            .into_bigint_and_exponent()
            .0
    }
}

/// Python `timedelta` text, normalised to days, seconds and microseconds.
struct TimeDelta {
    days: BigInt,
    seconds: i64,
    micros: i64,
}

impl TimeDelta {
    fn new(total: BigInt) -> Self {
        let per_day = BigInt::from(MICROS_PER_DAY);
        let mut days = &total / &per_day;
        let mut rest = &total % &per_day;
        if rest < BigInt::from(0) {
            rest += &per_day;
            days -= 1;
        }
        let rest = i64::try_from(rest).expect("a day's microseconds fit in i64");
        Self {
            days,
            seconds: rest / 1_000_000,
            micros: rest % 1_000_000,
        }
    }
}

impl std::fmt::Display for TimeDelta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.days != BigInt::from(0) {
            let plural = if self.days == BigInt::from(1) || self.days == BigInt::from(-1) {
                ""
            } else {
                "s"
            };
            write!(f, "{} day{plural}, ", self.days)?;
        }
        let (hours, minutes, seconds) = (
            self.seconds / 3_600,
            self.seconds / 60 % 60,
            self.seconds % 60,
        );
        write!(f, "{hours}:{minutes:02}:{seconds:02}")?;
        if self.micros != 0 {
            write!(f, ".{:06}", self.micros)?;
        }
        Ok(())
    }
}

/// A decoded binary literal, printed as Python's `repr(bytes)`.
struct Bytes(Vec<u8>);

impl Bytes {
    fn hex(lexical: &str) -> Option<Self> {
        if !lexical.len().is_multiple_of(2) {
            return None;
        }
        (0..lexical.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(lexical.get(index..index + 2)?, 16).ok())
            .collect::<Option<Vec<_>>>()
            .map(Self)
    }

    fn base64(lexical: &str) -> Option<Self> {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        // Python's b64decode discards characters outside the alphabet.
        let symbols: Vec<u8> = lexical
            .bytes()
            .filter(|byte| ALPHABET.contains(byte) || *byte == b'=')
            .collect();
        let padding = symbols
            .iter()
            .rev()
            .take_while(|&&byte| byte == b'=')
            .count();
        let data = &symbols[..symbols.len() - padding];
        if data.contains(&b'=') || !symbols.len().is_multiple_of(4) || padding > 2 {
            return None;
        }
        let mut bytes = Vec::with_capacity(data.len() * 3 / 4);
        let mut buffer = 0u32;
        let mut bits = 0;
        for &symbol in data {
            let value = ALPHABET.iter().position(|&candidate| candidate == symbol)? as u32;
            buffer = (buffer << 6) | value;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                bytes.push((buffer >> bits) as u8);
                buffer &= (1 << bits) - 1;
            }
        }
        Some(Self(bytes))
    }

    fn repr(&self) -> String {
        let quote = if self.0.contains(&b'\'') && !self.0.contains(&b'"') {
            '"'
        } else {
            '\''
        };
        let mut text = format!("b{quote}");
        for &byte in &self.0 {
            match byte {
                b'\\' => text.push_str("\\\\"),
                b'\t' => text.push_str("\\t"),
                b'\n' => text.push_str("\\n"),
                b'\r' => text.push_str("\\r"),
                byte if byte == quote as u8 => {
                    text.push('\\');
                    text.push(quote);
                }
                0x20..=0x7e => text.push(byte as char),
                byte => text.push_str(&format!("\\x{byte:02x}")),
            }
        }
        text.push(quote);
        text
    }
}

/// Well-formedness as RDFLib checks it: minidom (expat with namespaces) parses
/// `<rdflibtoplevelelement>{lexical}</rdflibtoplevelelement>`.
struct XmlFragment<'a> {
    text: &'a [u8],
    at: usize,
    open: Vec<(&'a [u8], Vec<&'a [u8]>)>,
}

impl<'a> XmlFragment<'a> {
    fn is_well_formed(lexical: &'a str) -> bool {
        let mut parser = Self {
            text: lexical.as_bytes(),
            at: 0,
            open: Vec::new(),
        };
        parser.content().is_some() && parser.open.is_empty()
    }

    fn content(&mut self) -> Option<()> {
        while self.at < self.text.len() {
            match self.text[self.at] {
                b'<' if self.starts("<!--") => self.skip_past(4, b"-->")?,
                b'<' if self.starts("<![CDATA[") => self.skip_past(9, b"]]>")?,
                b'<' if self.starts("<?") => self.skip_past(2, b"?>")?,
                b'<' if self.starts("</") => self.end_tag()?,
                b'<' => self.start_tag()?,
                b'&' => self.reference()?,
                b'>' if self.text[..self.at].ends_with(b"]]") => return None,
                _ => self.at += 1,
            }
        }
        Some(())
    }

    fn starts(&self, prefix: &str) -> bool {
        self.text[self.at..].starts_with(prefix.as_bytes())
    }

    fn skip_past(&mut self, opening: usize, closing: &[u8]) -> Option<()> {
        let start = self.at + opening;
        let found = self.text[start..]
            .windows(closing.len())
            .position(|window| window == closing)?;
        self.at = start + found + closing.len();
        Some(())
    }

    fn name(&mut self) -> Option<&'a [u8]> {
        let start = self.at;
        while self.at < self.text.len()
            && !matches!(
                self.text[self.at],
                b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>' | b'='
            )
        {
            self.at += 1;
        }
        let name = &self.text[start..self.at];
        let first = *name.first()?;
        (first.is_ascii_alphabetic() || first == b'_' || first == b':' || first >= 0x80)
            .then_some(name)
    }

    fn spaces(&mut self) -> bool {
        let start = self.at;
        while self.at < self.text.len()
            && matches!(self.text[self.at], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.at += 1;
        }
        self.at > start
    }

    fn start_tag(&mut self) -> Option<()> {
        self.at += 1;
        let name = self.name()?;
        let mut declared = Vec::new();
        let mut attributes: Vec<&[u8]> = Vec::new();
        loop {
            let spaced = self.spaces();
            match self.text.get(self.at)? {
                b'>' => {
                    self.at += 1;
                    self.open.push((name, declared));
                    return self.check_prefixes(name, &attributes);
                }
                b'/' if self.text.get(self.at + 1) == Some(&b'>') => {
                    self.at += 2;
                    self.open.push((name, declared));
                    let checked = self.check_prefixes(name, &attributes);
                    self.open.pop();
                    return checked;
                }
                _ if spaced => {
                    let attribute = self.name()?;
                    if attributes.contains(&attribute) {
                        return None;
                    }
                    self.spaces();
                    (self.text.get(self.at)? == &b'=').then_some(())?;
                    self.at += 1;
                    self.spaces();
                    let quote = *self.text.get(self.at)?;
                    (quote == b'"' || quote == b'\'').then_some(())?;
                    self.at += 1;
                    while *self.text.get(self.at)? != quote {
                        match self.text[self.at] {
                            b'<' => return None,
                            b'&' => self.reference()?,
                            _ => self.at += 1,
                        }
                    }
                    self.at += 1;
                    if let Some(prefix) = attribute.strip_prefix(b"xmlns:") {
                        declared.push(prefix);
                    }
                    attributes.push(attribute);
                }
                _ => return None,
            }
        }
    }

    fn check_prefixes(&self, name: &[u8], attributes: &[&[u8]]) -> Option<()> {
        let bound = |prefix: &[u8]| {
            prefix == b"xml"
                || self
                    .open
                    .iter()
                    .any(|(_, declared)| declared.contains(&prefix))
        };
        fn prefix_of(qualified: &[u8]) -> Option<&[u8]> {
            qualified
                .iter()
                .position(|&byte| byte == b':')
                .map(|index| &qualified[..index])
        }
        let element = prefix_of(name).is_none_or(bound);
        let attributes = attributes
            .iter()
            .filter_map(|attribute| prefix_of(attribute))
            .filter(|prefix| *prefix != b"xmlns")
            .all(bound);
        (element && attributes).then_some(())
    }

    fn end_tag(&mut self) -> Option<()> {
        self.at += 2;
        let name = self.name()?;
        self.spaces();
        (self.text.get(self.at)? == &b'>').then_some(())?;
        self.at += 1;
        let (open, _) = self.open.pop()?;
        (open == name).then_some(())
    }

    fn reference(&mut self) -> Option<()> {
        let end = self.text[self.at..].iter().position(|&byte| byte == b';')? + self.at;
        let name = &self.text[self.at + 1..end];
        let valid = match name {
            b"amp" | b"lt" | b"gt" | b"quot" | b"apos" => true,
            [b'#', b'x', digits @ ..] => {
                !digits.is_empty() && digits.iter().all(u8::is_ascii_hexdigit)
            }
            [b'#', digits @ ..] => !digits.is_empty() && digits.iter().all(u8::is_ascii_digit),
            _ => false,
        };
        self.at = end + 1;
        valid.then_some(())
    }
}

#[cfg(test)]
#[path = "python_values_tests.rs"]
mod tests;
