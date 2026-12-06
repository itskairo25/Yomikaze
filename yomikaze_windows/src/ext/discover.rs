// the categories search shows for a source: rows like popular, latest and new made from the
// source's own sort filter and listings, and genre tiles from its genre filter.
// a filter value goes to the source in the same postcard form the sources expect.

use std::fs;

use serde_json::Value;

use super::postcard::{Listing, Writer};
use super::Installed;

// one value of a filter, as the source gets it
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FilterValue {
    Sort { id: String, index: i32 },
    Select { id: String, value: String },
    MultiSelect { id: String, included: Vec<String> },
}

pub fn encode(filters: &[FilterValue]) -> Vec<u8> {
    let mut w = Writer::new();
    w.varint(filters.len() as u64);
    for filter in filters {
        match filter {
            FilterValue::Sort { id, index } => {
                w.varint(1).str(id).i32(*index).bool(false);
            }
            FilterValue::Select { id, value } => {
                w.varint(3).str(id).str(value);
            }
            FilterValue::MultiSelect { id, included } => {
                w.varint(4).str(id).strings(included).strings(&[]);
            }
        }
    }
    w.finish()
}

// what one row or tile lists
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    // the source's own catalog, what it lists without a search
    Catalog,
    Listing(Listing),
    Filtered(FilterValue),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shelf {
    // english, translated where it's shown; listings keep the source's own name
    pub title: String,
    pub translate: bool,
    pub icon: &'static str,
    pub pick: Pick,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Genre {
    pub name: &'static str,
    pub pick: Pick,
}

// the genres yomikaze shows, in this order, when the source has them
pub const GENRES: [&str; 22] = [
    "Action", "Adventure", "Comedy", "Drama", "Fantasy", "Historical", "Horror", "Isekai", "Martial Arts", "Mecha", "Mystery",
    "Psychological", "Romance", "School Life", "Sci-fi", "Seinen", "Shoujo", "Shounen", "Slice of Life", "Sports",
    "Supernatural", "Tragedy",
];

fn simple(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn filters(source: &Installed) -> Vec<Value> {
    fs::read(super::source_dir(&source.id).join("filters.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

// a filter without an id is known by its title, or else its type
fn filter_id(filter: &Value) -> String {
    filter["id"]
        .as_str()
        .or_else(|| filter["title"].as_str())
        .or_else(|| filter["type"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().map(|l| l.iter().map(|v| v.as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default()
}

pub fn shelves(source: &Installed) -> Vec<Shelf> {
    let mut found = vec![Shelf { title: "Popular".into(), translate: true, icon: "star", pick: Pick::Catalog }];
    let filters = filters(source);
    if let Some(sort) = filters.iter().find(|f| f["type"] == "sort") {
        let id = filter_id(sort);
        let options = strings(&sort["options"]);
        let wanted: [(&str, &str, &[&str], &[&str]); 4] = [
            ("Popular", "star", &["popular", "views", "viewed", "trending"], &[]),
            ("Latest updates", "clock", &["update", "latest"], &[]),
            ("New", "sparkle", &["added", "newest", "new", "recent", "created", "release"], &["update"]),
            ("Top rated", "trophy", &["rating", "rated", "score"], &[]),
        ];
        for (title, icon, words, not) in wanted {
            let hit = options.iter().position(|o| {
                let o = o.to_lowercase();
                words.iter().any(|w| o.contains(w)) && !not.iter().any(|w| o.contains(w))
            });
            if let Some(index) = hit {
                let shelf = Shelf { title: title.into(), translate: true, icon, pick: Pick::Filtered(FilterValue::Sort { id: id.clone(), index: index as i32 }) };
                if title == "Popular" {
                    found[0] = shelf;
                } else {
                    found.push(shelf);
                }
            }
        }
    }
    // the source's own lists, like hot updates
    for listing in source.listings.iter().take(3) {
        found.insert(1.min(found.len()), Shelf { title: listing.name.clone(), translate: false, icon: "flame", pick: Pick::Listing(listing.clone()) });
    }
    found
}

pub fn genres(source: &Installed) -> Vec<Genre> {
    let filters = filters(source);
    let Some(filter) = filters.iter().find(|f| f["isGenre"] == true || (filter_id(f).to_lowercase().starts_with("genre") && f["type"] != "sort")) else {
        return Vec::new();
    };
    let kind = filter["type"].as_str().unwrap_or_default();
    if kind != "multi-select" && kind != "select" {
        return Vec::new();
    }
    let id = filter_id(filter);
    let options = strings(&filter["options"]);
    let ids = strings(&filter["ids"]);
    GENRES
        .iter()
        .filter_map(|name| {
            let index = options.iter().position(|o| simple(o) == simple(name))?;
            let value = ids.get(index).filter(|v| !v.is_empty()).cloned().unwrap_or_else(|| options[index].clone());
            let pick = if kind == "select" {
                FilterValue::Select { id: id.clone(), value }
            } else {
                FilterValue::MultiSelect { id: id.clone(), included: vec![value] }
            };
            Some(Genre { name, pick: Pick::Filtered(pick) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_like_the_sources_expect() {
        let bytes = encode(&[
            FilterValue::Sort { id: "sort".into(), index: 2 },
            FilterValue::MultiSelect { id: "genre".into(), included: vec!["Romance".into()] },
        ]);
        let mut want = vec![2, 1, 4];
        want.extend_from_slice(b"sort");
        want.extend_from_slice(&[4, 0, 4, 5]);
        want.extend_from_slice(b"genre");
        want.extend_from_slice(&[1, 7]);
        want.extend_from_slice(b"Romance");
        want.push(0);
        assert_eq!(bytes, want);
    }
}
