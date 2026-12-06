// css selectors the way jsoup reads them, since that's what sources are written against:
// besides the usual ones there's :contains(), :containsOwn(), :matches(), :has(), :eq(), :lt(), :gt(),
// attribute values compare without case and [attr~=x] is a regular expression

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use regex::Regex;

use super::dom::{Dom, Id, Kind};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Comb {
    Descendant,
    Child,
    Adjacent,
    Sibling,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Equals,
    NotEquals,
    Prefix,
    Suffix,
    Substring,
    Dash,
    Regex,
}

#[derive(Debug, Clone)]
enum Simple {
    Any,
    Tag(String),
    Id(String),
    Class(String),
    Exists(String),
    StartsWith(String),
    Attr(String, Op, String, Option<Regex>),
    Not(Selector),
    Is(Selector),
    Has(Vec<Complex>),
    Contains(String),
    ContainsOwn(String),
    ContainsData(String),
    ContainsWhole(String),
    Matches(Regex),
    MatchesOwn(Regex),
    MatchesWhole(Regex),
    Eq(usize),
    Lt(usize),
    Gt(usize),
    Nth { a: i64, b: i64, last: bool, of_type: bool },
    OnlyChild,
    OnlyOfType,
    Empty,
    Root,
    Scope,
}

#[derive(Debug, Clone)]
struct Compound(Vec<Simple>);

#[derive(Debug, Clone)]
struct Complex(Vec<(Comb, Compound)>);

#[derive(Debug, Clone)]
pub struct Selector(Vec<Complex>);

// parsing

struct Parser<'a> {
    chars: Vec<char>,
    at: usize,
    _text: &'a str,
}

type Parsed<T> = Result<T, String>;

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Self { chars: text.chars().collect(), at: 0, _text: text }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn done(&self) -> bool {
        self.at >= self.chars.len()
    }

    fn skip_space(&mut self) -> bool {
        let start = self.at;
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
        self.at > start
    }

    fn ident(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c == '\\' {
                self.at += 1;
                if let Some(next) = self.peek() {
                    out.push(next);
                    self.at += 1;
                }
            } else if c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii() {
                out.push(c);
                self.at += 1;
            } else {
                break;
            }
        }
        out
    }

    // the text between balanced parentheses, quotes respected
    fn argument(&mut self) -> Parsed<String> {
        if self.peek() != Some('(') {
            return Err("missing (".into());
        }
        self.at += 1;
        let mut depth = 1;
        let mut quote: Option<char> = None;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.at += 1;
            if let Some(q) = quote {
                if c == '\\' {
                    if let Some(next) = self.peek() {
                        out.push(c);
                        out.push(next);
                        self.at += 1;
                    }
                    continue;
                }
                if c == q {
                    quote = None;
                }
                out.push(c);
                continue;
            }
            match c {
                '"' | '\'' => {
                    quote = Some(c);
                    out.push(c);
                }
                '(' => {
                    depth += 1;
                    out.push(c);
                }
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(out);
                    }
                    out.push(c);
                }
                _ => out.push(c),
            }
        }
        Err("unbalanced (".into())
    }

    fn group(&mut self, relative: bool) -> Parsed<Vec<Complex>> {
        let mut list = Vec::new();
        loop {
            list.push(self.complex(relative)?);
            self.skip_space();
            match self.peek() {
                Some(',') => {
                    self.at += 1;
                }
                None => return Ok(list),
                Some(c) => return Err(format!("unexpected {c}")),
            }
        }
    }

    fn combinator(&mut self) -> Option<Comb> {
        let spaced = self.skip_space();
        let comb = match self.peek() {
            Some('>') => Comb::Child,
            Some('+') => Comb::Adjacent,
            Some('~') => Comb::Sibling,
            Some(',') | None => return None,
            _ => return spaced.then_some(Comb::Descendant),
        };
        self.at += 1;
        self.skip_space();
        Some(comb)
    }

    fn complex(&mut self, relative: bool) -> Parsed<Complex> {
        self.skip_space();
        let mut parts = Vec::new();
        if relative {
            let comb = match self.peek() {
                Some('>') => Comb::Child,
                Some('+') => Comb::Adjacent,
                Some('~') => Comb::Sibling,
                _ => Comb::Descendant,
            };
            if comb != Comb::Descendant {
                self.at += 1;
                self.skip_space();
            }
            parts.push((Comb::Descendant, Compound(vec![Simple::Scope])));
            parts.push((comb, self.compound()?));
        } else {
            parts.push((Comb::Descendant, self.compound()?));
        }
        while let Some(comb) = self.combinator() {
            if self.done() || self.peek() == Some(',') {
                break;
            }
            parts.push((comb, self.compound()?));
        }
        Ok(Complex(parts))
    }

    fn compound(&mut self) -> Parsed<Compound> {
        let mut simple = Vec::new();
        match self.peek() {
            Some('*') => {
                self.at += 1;
                simple.push(Simple::Any);
            }
            Some(c) if c.is_alphanumeric() || c == '_' || c == '\\' || !c.is_ascii() => {
                let mut name = self.ident();
                if self.peek() == Some('|') {
                    self.at += 1;
                    name = self.ident();
                }
                simple.push(Simple::Tag(name.to_lowercase()));
            }
            _ => {}
        }
        loop {
            match self.peek() {
                Some('#') => {
                    self.at += 1;
                    simple.push(Simple::Id(self.ident()));
                }
                Some('.') => {
                    self.at += 1;
                    simple.push(Simple::Class(self.ident()));
                }
                Some('[') => {
                    self.at += 1;
                    simple.push(self.attribute()?);
                }
                Some(':') => {
                    self.at += 1;
                    if self.peek() == Some(':') {
                        self.at += 1;
                    }
                    simple.push(self.pseudo()?);
                }
                _ => break,
            }
        }
        if simple.is_empty() {
            return Err(format!("expected a selector at {}", self.at));
        }
        Ok(Compound(simple))
    }

    fn attribute(&mut self) -> Parsed<Simple> {
        self.skip_space();
        let prefix = self.peek() == Some('^');
        if prefix {
            self.at += 1;
        }
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if c == ']' || c == '=' || c.is_whitespace() || (matches!(c, '~' | '|' | '^' | '$' | '*' | '!') && self.chars.get(self.at + 1) == Some(&'=')) {
                break;
            }
            name.push(c);
            self.at += 1;
        }
        let name = name.trim().to_lowercase();
        self.skip_space();
        if prefix {
            self.expect(']')?;
            return Ok(Simple::StartsWith(name));
        }
        let op = match self.peek() {
            Some(']') => {
                self.at += 1;
                return Ok(Simple::Exists(name));
            }
            Some('=') => {
                self.at += 1;
                Op::Equals
            }
            Some(c) => {
                self.at += 2;
                match c {
                    '!' => Op::NotEquals,
                    '^' => Op::Prefix,
                    '$' => Op::Suffix,
                    '*' => Op::Substring,
                    '|' => Op::Dash,
                    '~' => Op::Regex,
                    _ => return Err("bad attribute operator".into()),
                }
            }
            None => return Err("unclosed [".into()),
        };
        self.skip_space();
        let mut value = String::new();
        if let Some(q @ ('"' | '\'')) = self.peek() {
            self.at += 1;
            while let Some(c) = self.peek() {
                self.at += 1;
                if c == '\\' {
                    if let Some(next) = self.peek() {
                        value.push(next);
                        self.at += 1;
                    }
                } else if c == q {
                    break;
                } else {
                    value.push(c);
                }
            }
        } else {
            while let Some(c) = self.peek() {
                if c == ']' || (c.is_whitespace() && op != Op::Regex) {
                    break;
                }
                value.push(c);
                self.at += 1;
            }
            if op == Op::Regex {
                value = value.trim().to_string();
            }
        }
        self.skip_space();
        // a trailing i or s flag
        if matches!(self.peek(), Some('i' | 'I' | 's' | 'S')) && self.chars.get(self.at + 1).is_some_and(|c| *c == ']' || c.is_whitespace()) {
            self.at += 1;
            self.skip_space();
        }
        self.expect(']')?;
        let regex = if op == Op::Regex { Regex::new(&value).ok() } else { None };
        Ok(Simple::Attr(name, op, value, regex))
    }

    fn expect(&mut self, c: char) -> Parsed<()> {
        if self.peek() == Some(c) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!("expected {c}"))
        }
    }

    fn pseudo(&mut self) -> Parsed<Simple> {
        let name = self.ident().to_lowercase();
        let simple = match name.as_str() {
            "first-child" => Simple::Nth { a: 0, b: 1, last: false, of_type: false },
            "last-child" => Simple::Nth { a: 0, b: 1, last: true, of_type: false },
            "first-of-type" => Simple::Nth { a: 0, b: 1, last: false, of_type: true },
            "last-of-type" => Simple::Nth { a: 0, b: 1, last: true, of_type: true },
            "only-child" => Simple::OnlyChild,
            "only-of-type" => Simple::OnlyOfType,
            "empty" => Simple::Empty,
            "root" => Simple::Root,
            "scope" => Simple::Scope,
            "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                let (a, b) = nth(&self.argument()?)?;
                Simple::Nth { a, b, last: name.contains("last"), of_type: name.contains("type") }
            }
            "not" => Simple::Not(Selector(Parser::new(&self.argument()?).group(false)?)),
            "is" | "matches-any" | "where" => Simple::Is(Selector(Parser::new(&self.argument()?).group(false)?)),
            "has" => Simple::Has(Parser::new(&self.argument()?).group(true)?),
            "contains" => Simple::Contains(search_text(&self.argument()?)),
            "containsown" => Simple::ContainsOwn(search_text(&self.argument()?)),
            "containsdata" => Simple::ContainsData(search_text(&self.argument()?)),
            "containswholetext" | "containswholeowntext" => Simple::ContainsWhole(unquote(&self.argument()?)),
            "matches" => Simple::Matches(regex(&self.argument()?)?),
            "matchesown" => Simple::MatchesOwn(regex(&self.argument()?)?),
            "matcheswholetext" | "matcheswholeowntext" => Simple::MatchesWhole(regex(&self.argument()?)?),
            "eq" => Simple::Eq(index(&self.argument()?)?),
            "lt" => Simple::Lt(index(&self.argument()?)?),
            "gt" => Simple::Gt(index(&self.argument()?)?),
            "matchtext" | "first-line" => Simple::Any,
            other => return Err(format!("unknown pseudo :{other}")),
        };
        Ok(simple)
    }
}

fn unquote(text: &str) -> String {
    let text = text.trim();
    let quoted = text.len() >= 2 && ((text.starts_with('"') && text.ends_with('"')) || (text.starts_with('\'') && text.ends_with('\'')));
    if quoted { text[1..text.len() - 1].to_string() } else { text.to_string() }
}

fn search_text(text: &str) -> String {
    normalise(&unquote(text).replace('\\', "")).to_lowercase()
}

fn normalise(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn regex(text: &str) -> Parsed<Regex> {
    Regex::new(&unquote(text)).map_err(|e| e.to_string())
}

fn index(text: &str) -> Parsed<usize> {
    text.trim().parse().map_err(|_| format!("bad index {text}"))
}

fn nth(text: &str) -> Parsed<(i64, i64)> {
    let text = text.trim().to_lowercase().replace(' ', "");
    match text.as_str() {
        "odd" => return Ok((2, 1)),
        "even" => return Ok((2, 0)),
        _ => {}
    }
    if let Some(at) = text.find('n') {
        let a = match &text[..at] {
            "" | "+" => 1,
            "-" => -1,
            a => a.parse().map_err(|_| "bad nth".to_string())?,
        };
        let rest = &text[at + 1..];
        let b = if rest.is_empty() { 0 } else { rest.trim_start_matches('+').parse().map_err(|_| "bad nth".to_string())? };
        Ok((a, b))
    } else {
        Ok((0, text.parse().map_err(|_| "bad nth".to_string())?))
    }
}

pub fn parse(text: &str) -> Result<Rc<Selector>, String> {
    thread_local! {
        static CACHE: RefCell<HashMap<String, Rc<Selector>>> = RefCell::new(HashMap::new());
    }
    if let Some(found) = CACHE.with(|c| c.borrow().get(text).cloned()) {
        return Ok(found);
    }
    let selector = Rc::new(Selector(Parser::new(text.trim()).group(false)?));
    CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if cache.len() > 500 {
            cache.clear();
        }
        cache.insert(text.to_string(), selector.clone());
    });
    Ok(selector)
}

// matching

fn matches_simple(dom: &Dom, id: Id, simple: &Simple, scope: Id) -> bool {
    if let Simple::Scope = simple {
        return id == scope;
    }
    if !dom.is_element(id) {
        return false;
    }
    match simple {
        Simple::Any => true,
        Simple::Tag(name) => dom.name(id) == Some(name.as_str()),
        Simple::Id(value) => dom.attr_raw(id, "id") == Some(value.as_str()),
        Simple::Class(value) => dom.has_class(id, value),
        Simple::Exists(name) => dom.attr_raw(id, name).is_some(),
        Simple::StartsWith(prefix) => match &dom.nodes[id].kind {
            Kind::Element { attrs, .. } => attrs.iter().any(|(k, _)| k.starts_with(prefix.as_str())),
            _ => false,
        },
        Simple::Attr(name, op, value, regex) => {
            let Some(actual) = dom.attr_raw(id, name) else {
                return *op == Op::NotEquals;
            };
            let (actual_l, value_l) = (actual.to_lowercase(), value.to_lowercase());
            match op {
                Op::Equals => actual_l.trim() == value_l,
                Op::NotEquals => actual_l != value_l,
                Op::Prefix => !value_l.is_empty() && actual_l.starts_with(&value_l),
                Op::Suffix => !value_l.is_empty() && actual_l.ends_with(&value_l),
                Op::Substring => !value_l.is_empty() && actual_l.contains(&value_l),
                Op::Dash => actual_l == value_l || actual_l.starts_with(&format!("{value_l}-")),
                Op::Regex => match regex {
                    Some(regex) => regex.is_match(actual),
                    None => actual_l.split_whitespace().any(|w| w == value_l),
                },
            }
        }
        Simple::Not(selector) => !matches(dom, id, selector, scope),
        Simple::Is(selector) => matches(dom, id, selector, scope),
        Simple::Has(list) => {
            // the scope stays this element, candidates are below it or next to it
            let area = dom.parent(id).unwrap_or(id);
            dom.descendants(area)
                .into_iter()
                .filter(|&n| n != id && dom.is_element(n))
                .any(|n| list.iter().any(|c| matches_complex(dom, n, c, c.0.len() - 1, id)))
        }
        Simple::Contains(text) => dom.text(id).to_lowercase().contains(text.as_str()),
        Simple::ContainsOwn(text) => dom.own_text(id).to_lowercase().contains(text.as_str()),
        Simple::ContainsData(text) => dom.data(id).to_lowercase().contains(text.as_str()),
        Simple::ContainsWhole(text) => dom.untrimmed_text(id).contains(text.as_str()),
        Simple::Matches(regex) => regex.is_match(&dom.text(id)),
        Simple::MatchesOwn(regex) => regex.is_match(&dom.own_text(id)),
        Simple::MatchesWhole(regex) => regex.is_match(&dom.untrimmed_text(id)),
        Simple::Eq(n) => dom.parent(id).is_some() && dom.element_index(id) == *n,
        Simple::Lt(n) => dom.parent(id).is_some() && dom.element_index(id) < *n,
        Simple::Gt(n) => dom.parent(id).is_some() && dom.element_index(id) > *n,
        Simple::Nth { a, b, last, of_type } => {
            let Some(parent) = dom.parent(id) else { return false };
            if !dom.is_element(parent) {
                return false;
            }
            let mut siblings = dom.element_children(parent);
            if *of_type {
                let name = dom.name(id);
                siblings.retain(|&s| dom.name(s) == name);
            }
            if *last {
                siblings.reverse();
            }
            let position = siblings.iter().position(|&s| s == id).map(|p| p as i64 + 1).unwrap_or(0);
            if *a == 0 {
                position == *b
            } else {
                let diff = position - b;
                diff % a == 0 && diff / a >= 0
            }
        }
        Simple::OnlyChild => dom.parent(id).is_some_and(|p| dom.is_element(p) && dom.element_children(p).len() == 1),
        Simple::OnlyOfType => dom.parent(id).is_some_and(|p| {
            let name = dom.name(id);
            dom.is_element(p) && dom.element_children(p).iter().filter(|&&s| dom.name(s) == name).count() == 1
        }),
        Simple::Empty => dom.nodes[id].children.iter().all(|&c| match &dom.nodes[c].kind {
            Kind::Text(t) => t.is_empty(),
            Kind::Comment(_) => true,
            _ => false,
        }),
        Simple::Root => dom.parent(id).is_some_and(|p| matches!(dom.nodes[p].kind, Kind::Document)),
        Simple::Scope => unreachable!(),
    }
}

fn matches_compound(dom: &Dom, id: Id, compound: &Compound, scope: Id) -> bool {
    compound.0.iter().all(|s| matches_simple(dom, id, s, scope))
}

fn matches_complex(dom: &Dom, id: Id, complex: &Complex, index: usize, scope: Id) -> bool {
    let (comb, compound) = &complex.0[index];
    if !matches_compound(dom, id, compound, scope) {
        return false;
    }
    if index == 0 {
        return true;
    }
    match comb {
        Comb::Child => dom.parent(id).is_some_and(|p| matches_complex(dom, p, complex, index - 1, scope)),
        Comb::Descendant => {
            let mut at = dom.parent(id);
            while let Some(ancestor) = at {
                if matches_complex(dom, ancestor, complex, index - 1, scope) {
                    return true;
                }
                at = dom.parent(ancestor);
            }
            false
        }
        Comb::Adjacent => previous_element(dom, id).is_some_and(|p| matches_complex(dom, p, complex, index - 1, scope)),
        Comb::Sibling => {
            let mut at = previous_element(dom, id);
            while let Some(sibling) = at {
                if matches_complex(dom, sibling, complex, index - 1, scope) {
                    return true;
                }
                at = previous_element(dom, sibling);
            }
            false
        }
    }
}

fn previous_element(dom: &Dom, id: Id) -> Option<Id> {
    let parent = dom.parent(id)?;
    let siblings = &dom.nodes[parent].children;
    let at = siblings.iter().position(|&c| c == id)?;
    siblings[..at].iter().rev().copied().find(|&c| dom.is_element(c))
}

fn matches(dom: &Dom, id: Id, selector: &Selector, scope: Id) -> bool {
    selector.0.iter().any(|c| matches_complex(dom, id, c, c.0.len() - 1, scope))
}

// the elements under root (root included) that match, in document order
pub fn select(dom: &Dom, root: Id, selector: &Selector) -> Vec<Id> {
    dom.descendants(root).into_iter().filter(|&n| dom.is_element(n) && matches(dom, n, selector, root)).collect()
}

pub fn select_in(dom: &Dom, roots: &[Id], selector: &Selector) -> Vec<Id> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for &root in roots {
        for id in select(dom, root, selector) {
            if seen.insert(id) {
                out.push(id);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::dom::ROOT;
    use super::*;

    fn texts(dom: &Dom, query: &str) -> Vec<String> {
        let selector = parse(query).unwrap();
        select(dom, ROOT, &selector).into_iter().map(|n| dom.text(n)).collect()
    }

    const PAGE: &str = r#"
        <div class="info"><ul>
          <li class="row"><strong>Author</strong> <span>Oda</span></li>
          <li class="row status"><strong>Status:</strong> <span>Ongoing</span></li>
          <li class="row"><b>Type</b> <a href="/t/manga">Manga</a></li>
        </ul></div>
        <div class="text-[#D9D9D9]">odd class</div>
        <div id="chapters"><a href="/c/2" data-num="2">Ch 2</a><a href="/c/1" data-num="1">Ch 1</a></div>
    "#;

    #[test]
    fn jsoup_pseudo_classes() {
        let dom = Dom::parse(PAGE, "https://x.com/");
        assert_eq!(texts(&dom, "li:has(strong:contains(author)) > span"), vec!["Oda"]);
        assert_eq!(texts(&dom, "li:contains(Status) span"), vec!["Ongoing"]);
        assert_eq!(texts(&dom, "ul > li:eq(2) a"), vec!["Manga"]);
        assert_eq!(texts(&dom, "li:gt(0) span, li:lt(1) span"), vec!["Oda", "Ongoing"]);
        assert_eq!(texts(&dom, "li:not(:has(strong)) a"), vec!["Manga"]);
        assert_eq!(texts(&dom, "li:has(> b)"), vec!["Type Manga"]);
        assert_eq!(texts(&dom, r"div.text-\[\#D9D9D9\]"), vec!["odd class"]);
        assert_eq!(texts(&dom, "#chapters a:last-child"), vec!["Ch 1"]);
        assert_eq!(texts(&dom, "a[href^=/C/]:nth-child(1)"), vec!["Ch 2"]);
        assert_eq!(texts(&dom, "a[data-num~=^\\d$]"), vec!["Ch 2", "Ch 1"]);
        assert_eq!(texts(&dom, "strong + span"), vec!["Oda", "Ongoing"]);
        assert_eq!(texts(&dom, "li.status ~ li a"), vec!["Manga"]);
        assert_eq!(texts(&dom, "a:contains('Ch 1')"), vec!["Ch 1"]);
        assert_eq!(texts(&dom, "span:matches(^O)"), vec!["Oda", "Ongoing"]);
    }

    #[test]
    fn bad_selectors_are_errors() {
        assert!(parse("div:unknown-thing").is_err());
        assert!(parse("a[href").is_err());
    }
}
