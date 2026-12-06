// dates the way apple's DateFormatter reads them (sources pass unicode patterns like
// "MMM d, yyyy" or "yyyy-MM-dd'T'HH:mm:ssXXX"). fields missing from the pattern default to
// 1 january 2000 midnight, like they do there

use chrono::{Local, NaiveDate, Offset, TimeZone};

#[derive(Debug, PartialEq)]
enum Token {
    Literal(String),
    Field(char, usize),
}

fn tokens(format: &str) -> Vec<Token> {
    let chars: Vec<char> = format.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            let mut text = String::new();
            i += 1;
            if chars.get(i) == Some(&'\'') {
                out.push(Token::Literal("'".into()));
                i += 1;
                continue;
            }
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        text.push('\'');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                text.push(chars[i]);
                i += 1;
            }
            out.push(Token::Literal(text));
        } else if c.is_ascii_alphabetic() {
            let mut count = 0;
            while chars.get(i) == Some(&c) {
                count += 1;
                i += 1;
            }
            out.push(Token::Field(c, count));
        } else {
            let mut text = String::new();
            while i < chars.len() && chars[i] != '\'' && !chars[i].is_ascii_alphabetic() {
                text.push(chars[i]);
                i += 1;
            }
            out.push(Token::Literal(text));
        }
    }
    out
}

fn is_numeric(token: Option<&Token>) -> bool {
    matches!(token, Some(Token::Field(c, n)) if matches!(c, 'y' | 'u' | 'd' | 'H' | 'h' | 'k' | 'K' | 'm' | 's' | 'S') || (matches!(c, 'M' | 'L') && *n <= 2))
}

// month names by language: full names, short names are found by their start
fn months(language: &str) -> [&'static str; 12] {
    match language {
        "es" => ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
        "pt" => ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"],
        "fr" => ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"],
        "it" => ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
        "de" => ["januar", "februar", "märz", "april", "mai", "juni", "juli", "august", "september", "oktober", "november", "dezember"],
        "tr" => ["ocak", "şubat", "mart", "nisan", "mayıs", "haziran", "temmuz", "ağustos", "eylül", "ekim", "kasım", "aralık"],
        "id" => ["januari", "februari", "maret", "april", "mei", "juni", "juli", "agustus", "september", "oktober", "november", "desember"],
        "nl" => ["januari", "februari", "maart", "april", "mei", "juni", "juli", "augustus", "september", "oktober", "november", "december"],
        "pl" => ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"],
        "ru" => ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"],
        "vi" => ["tháng 1", "tháng 2", "tháng 3", "tháng 4", "tháng 5", "tháng 6", "tháng 7", "tháng 8", "tháng 9", "tháng 10", "tháng 11", "tháng 12"],
        _ => ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"],
    }
}

// fixed offsets of the zones sources ask for, in minutes
fn zone_offset(name: &str) -> Option<i32> {
    let upper = name.trim().to_ascii_uppercase();
    if upper.is_empty() || upper == "UTC" || upper == "GMT" || upper == "Z" || upper == "ETC/UTC" {
        return Some(0);
    }
    if let Some(rest) = upper.strip_prefix("GMT").or_else(|| upper.strip_prefix("UTC")) {
        return offset_text(rest);
    }
    let known = [
        ("ASIA/TOKYO", 540), ("ASIA/SEOUL", 540), ("ASIA/SHANGHAI", 480), ("ASIA/TAIPEI", 480), ("ASIA/HONG_KONG", 480),
        ("ASIA/MANILA", 480), ("ASIA/SINGAPORE", 480), ("ASIA/KUALA_LUMPUR", 480), ("ASIA/JAKARTA", 420),
        ("ASIA/BANGKOK", 420), ("ASIA/HO_CHI_MINH", 420), ("ASIA/SAIGON", 420), ("ASIA/KOLKATA", 330),
        ("EUROPE/ISTANBUL", 180), ("EUROPE/MOSCOW", 180), ("ASIA/RIYADH", 180), ("AFRICA/CAIRO", 120),
        ("EUROPE/PARIS", 60), ("EUROPE/BERLIN", 60), ("EUROPE/MADRID", 60), ("EUROPE/ROME", 60), ("EUROPE/LONDON", 0),
        ("AMERICA/SAO_PAULO", -180), ("AMERICA/ARGENTINA/BUENOS_AIRES", -180), ("AMERICA/MEXICO_CITY", -360),
        ("AMERICA/NEW_YORK", -300), ("AMERICA/CHICAGO", -360), ("AMERICA/LOS_ANGELES", -480), ("AMERICA/LIMA", -300),
        ("AMERICA/BOGOTA", -300), ("PST", -480), ("PDT", -420), ("EST", -300), ("EDT", -240), ("CST", -360),
        ("JST", 540), ("KST", 540), ("WIB", 420), ("ICT", 420), ("CET", 60), ("CEST", 120), ("BST", 60), ("MSK", 180),
    ];
    known.iter().find(|(k, _)| *k == upper).map(|(_, v)| *v)
}

fn offset_text(text: &str) -> Option<i32> {
    let text = text.trim();
    if text.is_empty() {
        return Some(0);
    }
    let sign = match text.chars().next()? {
        '+' => 1,
        '-' | '−' => -1,
        _ => return None,
    };
    let digits: String = text[1..].chars().filter(|c| c.is_ascii_digit()).collect();
    let (hours, minutes) = match digits.len() {
        1 | 2 => (digits.parse::<i32>().ok()?, 0),
        3 => (digits[..1].parse::<i32>().ok()?, digits[1..].parse::<i32>().ok()?),
        4 => (digits[..2].parse::<i32>().ok()?, digits[2..].parse::<i32>().ok()?),
        _ => return None,
    };
    Some(sign * (hours * 60 + minutes))
}

struct Input {
    chars: Vec<char>,
    at: usize,
}

impl Input {
    fn rest(&self) -> String {
        self.chars[self.at..].iter().collect()
    }

    fn number(&mut self, max: usize) -> Option<i64> {
        let start = self.at;
        if matches!(self.chars.get(self.at), Some('+' | '-')) && max > 4 {
            self.at += 1;
        }
        while self.at < self.chars.len() && self.at - start < max && self.chars[self.at].is_ascii_digit() {
            self.at += 1;
        }
        let text: String = self.chars[start..self.at].iter().collect();
        text.parse().ok()
    }

    fn word(&mut self) -> String {
        let start = self.at;
        while self.at < self.chars.len() && (self.chars[self.at].is_alphabetic() || self.chars[self.at] == '.') {
            self.at += 1;
        }
        self.chars[start..self.at].iter().collect()
    }

    // the longest name in the list the input starts with (short names match by their start)
    fn name(&mut self, names: &[&str], short: bool) -> Option<usize> {
        let rest = self.rest().to_lowercase();
        let mut best: Option<(usize, usize)> = None;
        for (index, name) in names.iter().enumerate() {
            let candidates: Vec<String> = if short {
                let chars: Vec<char> = name.chars().collect();
                vec![name.to_string(), chars.iter().take(3).collect(), chars.iter().take(4).collect()]
            } else {
                vec![name.to_string()]
            };
            for candidate in candidates {
                if rest.starts_with(&candidate) && best.is_none_or(|(_, len)| candidate.chars().count() > len) {
                    best = Some((index, candidate.chars().count()));
                }
            }
        }
        let (index, len) = best?;
        self.at += len;
        if short && self.chars.get(self.at) == Some(&'.') {
            self.at += 1;
        }
        Some(index)
    }
}

pub fn parse(text: &str, format: &str, locale: Option<&str>, zone: Option<&str>) -> Option<i64> {
    let language = locale.unwrap_or("en").split(['_', '-']).next().unwrap_or("en").to_lowercase();
    let names = months(&language);
    let english = months("en");
    let tokens = tokens(format);
    let mut input = Input { chars: text.trim().chars().collect(), at: 0 };
    let (mut year, mut month, mut day) = (2000i64, 1u32, 1u32);
    let (mut hour, mut minute, mut second, mut nanos) = (0u32, 0u32, 0u32, 0u32);
    let mut pm: Option<bool> = None;
    let mut parsed_offset: Option<i32> = None;

    for (index, token) in tokens.iter().enumerate() {
        let adjacent = is_numeric(tokens.get(index + 1));
        match token {
            Token::Literal(literal) => {
                for c in literal.chars() {
                    if c.is_whitespace() {
                        while input.chars.get(input.at).is_some_and(|x| x.is_whitespace()) {
                            input.at += 1;
                        }
                    } else if input.chars.get(input.at).is_some_and(|x| x.to_lowercase().eq(c.to_lowercase())) {
                        input.at += 1;
                    } else {
                        return None;
                    }
                }
            }
            Token::Field(c, count) => {
                let width = if adjacent { (*count).max(1) } else { 10 };
                match c {
                    'y' | 'u' | 'Y' => {
                        let start = input.at;
                        let value = input.number(if adjacent { *count } else { 4 })?;
                        let digits = input.at - start;
                        year = if *count == 2 && digits <= 2 {
                            let now = chrono::Utc::now().format("%Y").to_string().parse::<i64>().unwrap_or(2026);
                            let century = now / 100 * 100;
                            let candidate = century + value;
                            if candidate > now + 20 { candidate - 100 } else { candidate }
                        } else {
                            value
                        };
                    }
                    'M' | 'L' => {
                        month = if *count <= 2 {
                            input.number(width.min(2).max(if adjacent { *count } else { 2 }))? as u32
                        } else {
                            let found = input.name(&names, *count == 3).or_else(|| input.name(&english, *count == 3))?;
                            found as u32 + 1
                        };
                    }
                    'd' => day = input.number(width.min(2).max(if adjacent { *count } else { 2 }))? as u32,
                    'H' | 'k' => hour = input.number(width.min(2).max(if adjacent { *count } else { 2 }))? as u32 % 24,
                    'h' | 'K' => {
                        hour = input.number(width.min(2).max(if adjacent { *count } else { 2 }))? as u32 % 12;
                        pm.get_or_insert(false);
                    }
                    'm' => minute = input.number(width.min(2).max(if adjacent { *count } else { 2 }))? as u32,
                    's' => second = input.number(width.min(2).max(if adjacent { *count } else { 2 }))? as u32,
                    'S' => {
                        let start = input.at;
                        let fraction = input.number(if adjacent { *count } else { 9 })?;
                        let digits = (input.at - start) as u32;
                        nanos = (fraction as u64 * 10u64.pow(9u32.saturating_sub(digits))).min(999_999_999) as u32;
                    }
                    'a' => {
                        let word = input.word().to_lowercase().replace('.', "");
                        pm = Some(match word.as_str() {
                            "pm" | "p" => true,
                            "am" | "a" => false,
                            _ => return None,
                        });
                    }
                    'E' | 'e' | 'c' | 'G' => {
                        input.word();
                    }
                    'D' | 'w' | 'W' | 'F' | 'Q' | 'q' => {
                        input.number(width)?;
                    }
                    'z' | 'Z' | 'X' | 'x' | 'O' | 'v' | 'V' => {
                        let rest = input.rest();
                        if rest.starts_with('Z') && matches!(c, 'X' | 'Z') {
                            input.at += 1;
                            parsed_offset = Some(0);
                        } else {
                            let word = input.word();
                            let start = input.at;
                            while input.at < input.chars.len() && (input.chars[input.at].is_ascii_digit() || matches!(input.chars[input.at], '+' | '-' | ':' | '−')) {
                                input.at += 1;
                            }
                            let offset: String = input.chars[start..input.at].iter().collect();
                            let base = if word.is_empty() { Some(0) } else { zone_offset(&word) };
                            parsed_offset = Some(base? + offset_text(&offset).unwrap_or(0));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if pm == Some(true) {
        hour = (hour % 12) + 12;
    }
    let date = NaiveDate::from_ymd_opt(year as i32, month, day)?.and_hms_nano_opt(hour, minute, second, nanos)?;
    let offset_minutes = match parsed_offset {
        Some(minutes) => minutes,
        None => match zone.map(str::trim) {
            Some("current") | Some("") => Local.from_local_datetime(&date).earliest().map(|d| d.offset().fix().local_minus_utc() / 60).unwrap_or(0),
            Some(name) => zone_offset(name).unwrap_or(0),
            None => 0,
        },
    };
    Some(date.and_utc().timestamp() - offset_minutes as i64 * 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_patterns() {
        assert_eq!(parse("March 5, 2024", "MMMM dd, yyyy", Some("en_US_POSIX"), Some("UTC")), Some(1709596800));
        assert_eq!(parse("Mar 5, 2024", "MMM d, yyyy", None, Some("UTC")), Some(1709596800));
        assert_eq!(parse("2024-03-05T10:20:30.123+02:00", "yyyy-MM-dd'T'HH:mm:ss.SSSXXX", None, Some("UTC")), Some(1709626830));
        assert_eq!(parse("2024-03-05T10:20:30Z", "yyyy-MM-dd'T'HH:mm:ss'Z'", None, Some("UTC")), Some(1709634030));
        assert_eq!(parse("05.03.2024", "dd.MM.yyyy", None, Some("UTC")), Some(1709596800));
        assert_eq!(parse("20240305", "yyyyMMdd", None, Some("UTC")), Some(1709596800));
        assert_eq!(parse("5 marzo 2024", "d MMMM yyyy", Some("it"), Some("UTC")), Some(1709596800));
        assert_eq!(parse("05 Mar 2024 01:00:00 GMT", "dd MMM yyyy HH:mm:ss zzz", None, Some("Asia/Tokyo")), Some(1709600400));
        assert_eq!(parse("Mar 5, 2024 9:15 PM", "MMM d, yyyy h:mm a", None, Some("UTC")), Some(1709673300));
        assert_eq!(parse("2024-03-05", "yyyy-MM-dd", None, Some("Asia/Tokyo")), Some(1709596800 - 9 * 3600));
        assert_eq!(parse("nope", "yyyy-MM-dd", None, None), None);
    }
}
