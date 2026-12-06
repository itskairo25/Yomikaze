// series imported from cbz or zip files. each file becomes a chapter, its pictures are unpacked
// into %APPDATA%\Yomikaze\Local\<series> so they open like downloaded chapters.
// local series have ids starting with "local-", the site never uses that.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Chapter, MangaDetail, now};

pub const PREFIX: &str = "local-";

const IMAGE_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "bmp"];

pub fn is_local(id: &str) -> bool {
    id.starts_with(PREFIX)
}

fn root() -> PathBuf {
    let dir = crate::store::data_dir().join("Local");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn folder(manga_id: &str) -> PathBuf {
    root().join(manga_id.trim_start_matches(PREFIX))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LocalChapter {
    pub id: String,
    pub name: String,
    // for ordering, None keeps the import order
    pub number: Option<f64>,
    // file names inside the chapter folder, in reading order
    pub pages: Vec<String>,
    pub added_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LocalSeries {
    pub id: String,
    pub title: String,
    pub chapters: Vec<LocalChapter>,
}

fn load(manga_id: &str) -> Option<LocalSeries> {
    let bytes = fs::read(folder(manga_id).join("series.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save(series: &LocalSeries) -> Result<(), String> {
    let dir = folder(&series.id);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(series).map_err(|e| e.to_string())?;
    fs::write(dir.join("series.json"), bytes).map_err(|e| e.to_string())
}

fn page_url(manga_id: &str, chapter: &LocalChapter, page: &str) -> String {
    let path = folder(manga_id).join(chapter.id.trim_start_matches(PREFIX)).join(page);
    format!("file:{}", path.display())
}

// the first page of the first chapter is the cover
pub fn cover_url(manga_id: &str) -> String {
    load(manga_id)
        .and_then(|series| {
            let chapter = sorted(&series).into_iter().last()?;
            let page = chapter.pages.first()?.clone();
            Some(page_url(manga_id, &chapter, &page))
        })
        .unwrap_or_default()
}

// newest first, like the site's chapter lists
fn sorted(series: &LocalSeries) -> Vec<LocalChapter> {
    let mut list = series.chapters.clone();
    list.sort_by(|a, b| match (a.number, b.number) {
        (Some(x), Some(y)) => y.partial_cmp(&x).unwrap_or(std::cmp::Ordering::Equal),
        _ => b.added_at.cmp(&a.added_at).then_with(|| natural_key(&b.name).cmp(&natural_key(&a.name))),
    });
    list
}

pub fn detail(manga_id: &str) -> Result<MangaDetail, String> {
    let series = load(manga_id).ok_or_else(|| "This imported series is missing its files.".to_string())?;
    let count = series.chapters.len();
    Ok(MangaDetail {
        id: series.id.clone(),
        title: series.title.clone(),
        kind: "Local".to_string(),
        summary: crate::i18n::tf("Imported from {n} files on this PC.", &[("n", &count)]),
        ..Default::default()
    })
}

pub fn chapters(manga_id: &str) -> Result<Vec<Chapter>, String> {
    let series = load(manga_id).ok_or_else(|| "This imported series is missing its files.".to_string())?;
    Ok(sorted(&series)
        .into_iter()
        .map(|c| Chapter { id: c.id.clone(), name: c.name.clone(), date: Some(c.added_at) })
        .collect())
}

pub fn pages(chapter_id: &str) -> Result<Vec<String>, String> {
    // chapter ids are local-<series>-<chapter>
    let rest = chapter_id.trim_start_matches(PREFIX);
    let series_slug = rest.rsplit_once('-').map(|(series, _)| series).unwrap_or(rest);
    let manga_id = format!("{PREFIX}{series_slug}");
    let series = load(&manga_id).ok_or_else(|| "This imported series is missing its files.".to_string())?;
    let chapter = series.chapters.iter().find(|c| c.id == chapter_id).ok_or_else(|| "This chapter's files are missing.".to_string())?;
    if chapter.pages.is_empty() {
        return Err("This chapter has no pages.".to_string());
    }
    Ok(chapter.pages.iter().map(|page| page_url(&manga_id, chapter, page)).collect())
}

pub fn delete(manga_id: &str) {
    if is_local(manga_id) {
        let _ = fs::remove_dir_all(folder(manga_id));
    }
}

// what the file name says about the series and the chapter
#[derive(Debug, PartialEq)]
pub struct Guess {
    pub series: String,
    pub chapter: String,
    pub number: Option<f64>,
}

pub fn guess(file_name: &str) -> Guess {
    use regex::Regex;
    use std::sync::OnceLock;
    static MARK: OnceLock<Regex> = OnceLock::new();
    let stem = Path::new(file_name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    // scan groups in brackets don't belong to the title
    let clean = Regex::new(r"[\[\(\{][^\]\)\}]*[\]\)\}]").map(|r| r.replace_all(&stem, " ").to_string()).unwrap_or(stem.clone());
    let clean = clean.replace('_', " ");
    let mark = MARK.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s\-.#])(vol(?:ume)?\.?|v|ch(?:apter)?\.?|c|#)\s*(\d+(?:\.\d+)?)").expect("valid pattern")
    });
    let mut series = clean.trim().to_string();
    let mut chapter = stem.trim().to_string();
    let mut number = None;
    // the last mark wins: "Series v02 c013" is chapter 13
    if let Some(found) = mark.captures_iter(&clean).last() {
        let tag = found[1].to_lowercase();
        let value: f64 = found[2].parse().unwrap_or(0.0);
        let first = mark.find(&clean).map(|m| m.start()).unwrap_or(0);
        series = clean[..first].trim_matches(|c: char| c.is_whitespace() || c == '-' || c == '.').to_string();
        let volume = tag.starts_with('v');
        chapter = format!("{} {}", if volume { "Volume" } else { "Chapter" }, without_zeros(&found[2]));
        // volumes sort after loose chapters
        number = Some(if volume { value * 1000.0 } else { value });
    } else if let Some(found) = Regex::new(r"\s(\d+(?:\.\d+)?)\s*$").ok().and_then(|r| r.captures(&clean)) {
        // "Series 012"
        let start = found.get(0).map_or(0, |m| m.start());
        series = clean[..start].trim().to_string();
        chapter = format!("Chapter {}", without_zeros(&found[1]));
        number = found[1].parse().ok();
    }
    if series.is_empty() {
        series = stem.trim().to_string();
    }
    Guess { series, chapter, number }
}

// "007" reads as 7, "0.5" stays
fn without_zeros(number: &str) -> String {
    let trimmed = number.trim_start_matches('0');
    if trimmed.is_empty() || trimmed.starts_with('.') { format!("0{trimmed}") } else { trimmed.to_string() }
}

// numbers inside names compare by value, so page 10 comes after page 9
pub fn natural_key(name: &str) -> Vec<(u8, u64, String)> {
    let mut key = Vec::new();
    let mut digits = String::new();
    let mut text = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_digit() {
            if !text.is_empty() {
                key.push((1, 0, std::mem::take(&mut text)));
            }
            digits.push(c);
        } else {
            if !digits.is_empty() {
                key.push((0, digits.parse().unwrap_or(u64::MAX), String::new()));
                digits.clear();
            }
            text.push(c);
        }
    }
    if !digits.is_empty() {
        key.push((0, digits.parse().unwrap_or(u64::MAX), String::new()));
    }
    if !text.is_empty() {
        key.push((1, 0, text));
    }
    key
}

// <Series> and <Number> from a ComicInfo.xml, when the archive has one
fn comic_info(xml: &str) -> (Option<String>, Option<String>) {
    let field = |name: &str| {
        let open = format!("<{name}>");
        let close = format!("</{name}>");
        let start = xml.find(&open)? + open.len();
        let end = xml[start..].find(&close)? + start;
        let value = xml[start..end].trim().replace("&amp;", "&").replace("&apos;", "'").replace("&quot;", "\"");
        (!value.is_empty()).then_some(value)
    };
    (field("Series"), field("Number"))
}

fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        if c.is_alphanumeric() && c.is_ascii() {
            out.push(c);
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    let out = out.trim_matches('_').to_string();
    // titles in other scripts get a short hash instead
    if out.len() < 2 {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(title.as_bytes());
        return digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    }
    out.chars().take(48).collect()
}

pub struct Imported {
    pub manga_id: String,
    pub title: String,
    pub chapters: usize,
}

pub struct ImportResult {
    pub series: Vec<Imported>,
    pub failed: Vec<(String, String)>,
}

// imports archives. `title` puts every file into that series, otherwise each file's name or
// ComicInfo.xml decides.
pub fn import(files: Vec<PathBuf>, title: Option<String>) -> ImportResult {
    let mut result = ImportResult { series: Vec::new(), failed: Vec::new() };
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        match import_one(&path, title.as_deref()) {
            Ok((manga_id, series_title)) => {
                crate::log::info(format!("imported {name} into {manga_id}"));
                if let Some(entry) = result.series.iter_mut().find(|s| s.manga_id == manga_id) {
                    entry.chapters += 1;
                } else {
                    result.series.push(Imported { manga_id, title: series_title, chapters: 1 });
                }
            }
            Err(error) => {
                crate::log::warn(format!("import of {name} failed: {error}"));
                result.failed.push((name, error));
            }
        }
    }
    result
}

fn import_one(path: &Path, title: Option<&str>) -> Result<(String, String), String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| "Not a CBZ or ZIP file.".to_string())?;

    let mut images: Vec<(usize, String)> = Vec::new();
    let mut info = String::new();
    for index in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(index) else { continue };
        if entry.is_dir() {
            continue;
        }
        let Ok(name) = entry.name().map(|n| n.to_string()) else { continue };
        let lower = name.to_lowercase();
        // mac archives carry hidden copies of every file
        if lower.contains("__macosx/") || lower.rsplit('/').next().is_some_and(|f| f.starts_with('.')) {
            continue;
        }
        if lower.ends_with("comicinfo.xml") {
            let _ = entry.read_to_string(&mut info);
            continue;
        }
        if IMAGE_EXTENSIONS.iter().any(|ext| lower.ends_with(&format!(".{ext}"))) {
            images.push((index, name));
        }
    }
    if images.is_empty() {
        return Err("No pictures in this file.".to_string());
    }
    images.sort_by(|a, b| natural_key(&a.1).cmp(&natural_key(&b.1)));

    let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let guessed = guess(&file_name);
    let (info_series, info_number) = comic_info(&info);
    let series_title = title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .or(info_series)
        .unwrap_or(guessed.series.clone());
    let (chapter_name, number) = match info_number.as_deref().and_then(|n| n.parse::<f64>().ok().map(|v| (n, v))) {
        Some((text, value)) => (format!("Chapter {text}"), Some(value)),
        None => (guessed.chapter.clone(), guessed.number),
    };

    let manga_id = format!("{PREFIX}{}", slug(&series_title));
    let mut series = load(&manga_id).unwrap_or_else(|| LocalSeries { id: manga_id.clone(), title: series_title.clone(), chapters: Vec::new() });
    // the same chapter imported again replaces the old copy
    let chapter_slug = slug(&chapter_name);
    let chapter_id = format!("{manga_id}-{chapter_slug}");
    let chapter_dir = folder(&manga_id).join(chapter_id.trim_start_matches(PREFIX));
    let _ = fs::remove_dir_all(&chapter_dir);
    fs::create_dir_all(&chapter_dir).map_err(|e| e.to_string())?;

    let mut pages = Vec::new();
    for (number, (index, name)) in images.iter().enumerate() {
        let mut entry = archive.by_index(*index).map_err(|e| e.to_string())?;
        let extension = name.rsplit('.').next().unwrap_or("jpg").to_lowercase();
        let page = format!("{:04}.{extension}", number + 1);
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        fs::write(chapter_dir.join(&page), bytes).map_err(|e| e.to_string())?;
        pages.push(page);
    }

    series.chapters.retain(|c| c.id != chapter_id);
    series.chapters.push(LocalChapter { id: chapter_id, name: chapter_name, number, pages, added_at: now() });
    save(&series)?;
    Ok((manga_id, series.title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_tell_the_series_and_chapter() {
        let g = guess("One Piece - c1095 (v105) [Scans].cbz");
        assert_eq!(g.series, "One Piece");
        assert_eq!(g.chapter, "Chapter 1095");
        assert_eq!(g.number, Some(1095.0));

        let g = guess("Chainsaw_Man_v02.cbz");
        assert_eq!(g.series, "Chainsaw Man");
        assert_eq!(g.chapter, "Volume 2");

        let g = guess("Blue Lock Chapter 12.5.zip");
        assert_eq!(g.series, "Blue Lock");
        assert_eq!(g.chapter, "Chapter 12.5");

        let g = guess("Dandadan 007.cbz");
        assert_eq!(g.series, "Dandadan");
        assert_eq!(g.chapter, "Chapter 7");

        let g = guess("random scans.cbz");
        assert_eq!(g.series, "random scans");
        assert_eq!(g.number, None);
    }

    #[test]
    fn pages_sort_like_people_count() {
        let mut names = vec!["p10.jpg", "p2.jpg", "p1.jpg", "cover.jpg"];
        names.sort_by(|a, b| natural_key(a).cmp(&natural_key(b)));
        assert_eq!(names, vec!["cover.jpg", "p1.jpg", "p2.jpg", "p10.jpg"]);
    }

    #[test]
    fn comic_info_fields_are_read() {
        let xml = "<?xml version=\"1.0\"?><ComicInfo><Series>Frieren</Series><Number>42</Number></ComicInfo>";
        assert_eq!(comic_info(xml), (Some("Frieren".to_string()), Some("42".to_string())));
        assert_eq!(slug("Frieren: Beyond Journey's End"), "frieren_beyond_journey_s_end");
    }

    #[test]
    fn an_archive_imports_as_a_chapter() {
        let dir = std::env::temp_dir().join(format!("yomikaze-local-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        // the data folder of this test, never the user's real one
        unsafe { std::env::set_var("YOMIKAZE_DATA_DIR", &dir) };
        let archive = dir.join("Test Series c003.cbz");
        {
            let file = fs::File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            for name in ["10.png", "2.png", "1.png"] {
                zip.start_file(name, options).unwrap();
                std::io::Write::write_all(&mut zip, b"not really a png").unwrap();
            }
            zip.finish().unwrap();
        }
        let result = import(vec![archive], None);
        assert!(result.failed.is_empty(), "{:?}", result.failed);
        assert_eq!(result.series.len(), 1);
        let id = &result.series[0].manga_id;
        assert_eq!(id, "local-test_series");
        let list = chapters(id).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Chapter 3");
        let urls = pages(&list[0].id).unwrap();
        assert_eq!(urls.len(), 3);
        assert!(urls[0].ends_with("0001.png"));
        assert!(cover_url(id).ends_with("0001.png"));
        delete(id);
        assert!(chapters(id).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
