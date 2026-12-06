// sources you add from a source list: add yomikaze's own list or paste the address of another one,
// pick sources from it and they're downloaded and run here.
// a source is a small webassembly program (an .aix package) that knows one website; runtime.rs runs it.
// series and chapter ids look like ext-<source>-m<hash> / -c<hash>, what they point at is in extensions.json

pub mod date;
pub mod discover;
pub mod dom;
pub mod postcard;
pub mod runtime;
pub mod select;

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::i18n::t;
use crate::model::{Chapter, MangaDetail, MangaSummary, ResultPage};
use postcard::{Listing, Manga, PageContent};
use runtime::{Runner, Value};

pub const PREFIX: &str = "ext-";

// the list yomikaze offers in settings, kept in the public yomikaze-sources repository
pub const YOMIKAZE_LIST: &str = "https://raw.githubusercontent.com/itskairo25/yomikaze-sources/main/index.min.json";

pub fn is_ext(id: &str) -> bool {
    id.starts_with(PREFIX)
}

fn slug(source: &str) -> String {
    source.replace('-', "_")
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

pub fn series_id(source: &str, key: &str) -> String {
    format!("{PREFIX}{}-m{}", slug(source), hash(key))
}

pub fn chapter_id(source: &str, manga: &str, key: &str) -> String {
    format!("{PREFIX}{}-c{}", slug(source), hash(&format!("{manga}\n{key}")))
}

fn sources_dir() -> PathBuf {
    crate::store::data_dir().join("sources")
}

pub fn source_dir(id: &str) -> PathBuf {
    sources_dir().join(slug(id))
}

// source lists

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Repo {
    // the address of the list itself
    pub url: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Available {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub icon: Option<String>,
    pub download: String,
    pub languages: Vec<String>,
    // 0 safe, 1 some mature content, 2 adult
    pub content_rating: u8,
    pub base_url: Option<String>,
    pub repo: String,
    // made for an older version of the format, which can't run here
    pub legacy: bool,
}

fn repos_file() -> PathBuf {
    crate::store::data_dir().join("source_lists.json")
}

pub fn repos() -> Vec<Repo> {
    fs::read(repos_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_repos(list: &[Repo]) {
    if let Ok(bytes) = serde_json::to_vec_pretty(list) {
        let _ = fs::write(repos_file(), bytes);
    }
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(40)))
            .user_agent(crate::source::USER_AGENT)
            .http_status_as_error(false)
            .build()
            .into()
    })
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    if crate::net::offline_forced() {
        return Err(t("Offline mode is on.").to_string());
    }
    let mut response = agent().get(url).call().map_err(|e| match e {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => t("Couldn't reach the server. Check the address and your connection.").to_string(),
        ureq::Error::Timeout(_) => t("The server took too long to answer.").to_string(),
        other => other.to_string(),
    })?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    response.body_mut().with_config().limit(64 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
}

// the addresses a list could be at: what was typed, or its index file
fn candidates(url: &str) -> Vec<String> {
    let url = url.trim();
    let url = if url.contains("://") { url.to_string() } else { format!("https://{url}") };
    let lower = url.to_lowercase();
    if lower.ends_with(".json") || lower.contains(".json?") {
        return vec![url];
    }
    // a github repository page: its list is the index file on the main branch
    if let Some(rest) = lower.strip_prefix("https://github.com/") {
        let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
        if parts.len() == 2 {
            let path = &url["https://github.com/".len()..].trim_end_matches('/');
            return ["main", "master"]
                .iter()
                .flat_map(|branch| {
                    [
                        format!("https://raw.githubusercontent.com/{path}/{branch}/index.min.json"),
                        format!("https://raw.githubusercontent.com/{path}/{branch}/index.json"),
                    ]
                })
                .collect();
        }
    }
    let base = if url.ends_with('/') { url.clone() } else { format!("{url}/") };
    vec![format!("{base}index.min.json"), format!("{base}index.json"), url]
}

fn resolve(base: &str, path: &str) -> String {
    url::Url::parse(base).and_then(|b| b.join(path)).map(|u| u.to_string()).unwrap_or_else(|_| path.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListEntry {
    id: String,
    name: String,
    #[serde(default)]
    version: u32,
    #[serde(rename = "iconURL")]
    icon_url: Option<String>,
    #[serde(rename = "downloadURL")]
    download_url: Option<String>,
    #[serde(default)]
    languages: Vec<String>,
    #[serde(default)]
    content_rating: u8,
    #[serde(rename = "baseURL")]
    base_url: Option<String>,
    // the old format
    lang: Option<String>,
    file: Option<String>,
    icon: Option<String>,
    #[serde(default)]
    nsfw: u8,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ListFile {
    New { name: Option<String>, sources: Vec<ListEntry> },
    Old(Vec<ListEntry>),
}

pub fn parse_list(text: &[u8], url: &str) -> Result<(String, Vec<Available>), String> {
    let list: ListFile = serde_json::from_slice(text).map_err(|_| t("That address isn't a source list.").to_string())?;
    let (name, entries, legacy) = match list {
        ListFile::New { name, sources } => (name, sources, false),
        ListFile::Old(sources) => (None, sources, true),
    };
    let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
    let available = entries
        .into_iter()
        .filter_map(|e| {
            let old = e.download_url.is_none();
            let download = match (&e.download_url, &e.file) {
                (Some(path), _) => resolve(url, path),
                (None, Some(file)) => resolve(url, &format!("sources/{file}")),
                _ => return None,
            };
            let icon = e.icon_url.as_ref().map(|p| resolve(url, p)).or_else(|| e.icon.as_ref().map(|i| resolve(url, &format!("icons/{i}"))));
            let mut languages = e.languages;
            if languages.is_empty() {
                languages.extend(e.lang);
            }
            Some(Available {
                id: e.id,
                name: e.name,
                version: e.version,
                icon,
                download,
                languages,
                content_rating: if old { e.nsfw } else { e.content_rating },
                base_url: e.base_url,
                repo: url.to_string(),
                legacy: legacy || old,
            })
        })
        .collect();
    Ok((name.filter(|n| !n.trim().is_empty()).unwrap_or(host), available))
}

pub fn fetch_list(url: &str) -> Result<(Repo, Vec<Available>), String> {
    let mut last = t("That address isn't a source list.").to_string();
    for candidate in candidates(url) {
        match download(&candidate).and_then(|bytes| parse_list(&bytes, &candidate)) {
            Ok((name, sources)) => return Ok((Repo { url: candidate, name }, sources)),
            Err(error) => last = error,
        }
    }
    Err(last)
}

pub fn add_repo(url: &str) -> Result<(Repo, Vec<Available>), String> {
    let (repo, sources) = fetch_list(url)?;
    let mut list = repos();
    list.retain(|r| r.url != repo.url);
    list.push(repo.clone());
    write_repos(&list);
    Ok((repo, sources))
}

pub fn remove_repo(url: &str) {
    let mut list = repos();
    list.retain(|r| r.url != url);
    write_repos(&list);
}

// every source of every list, the newest version where a source is in several
pub fn available() -> (Vec<Available>, Vec<String>) {
    let mut found: HashMap<String, Available> = HashMap::new();
    let mut errors = Vec::new();
    for repo in repos() {
        match fetch_list(&repo.url) {
            Ok((_, sources)) => {
                for source in sources {
                    if found.get(&source.id).is_none_or(|s| s.version < source.version || (s.legacy && !source.legacy)) {
                        found.insert(source.id.clone(), source);
                    }
                }
            }
            Err(error) => errors.push(format!("{}: {error}", repo.name)),
        }
    }
    let mut list: Vec<Available> = found.into_values().collect();
    list.sort_by_key(|s| s.name.to_lowercase());
    (list, errors)
}

// installed sources

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub languages: Vec<String>,
    pub url: String,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub content_rating: u8,
    #[serde(default)]
    pub listings: Vec<Listing>,
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub single_language: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceFile {
    info: SourceInfo,
    #[serde(default)]
    listings: Vec<SourceListing>,
    #[serde(default)]
    config: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourceInfo {
    id: String,
    name: String,
    #[serde(default)]
    version: u32,
    url: Option<String>,
    #[serde(default)]
    urls: Vec<String>,
    #[serde(default)]
    languages: Vec<String>,
    #[serde(default)]
    content_rating: u8,
}

#[derive(Deserialize)]
struct SourceListing {
    id: String,
    name: Option<String>,
    #[serde(default)]
    kind: u8,
}

fn installed_cache() -> &'static Mutex<Option<Vec<Installed>>> {
    static CACHE: OnceLock<Mutex<Option<Vec<Installed>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub fn installed() -> Vec<Installed> {
    let mut cache = installed_cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(list) = cache.as_ref() {
        return list.clone();
    }
    let mut list: Vec<Installed> = fs::read_dir(sources_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| fs::read(entry.path().join("meta.json")).ok())
        .filter_map(|bytes| serde_json::from_slice::<Installed>(&bytes).ok())
        .collect();
    list.sort_by_key(|s| s.name.to_lowercase());
    *cache = Some(list.clone());
    list
}

pub fn source(id: &str) -> Option<Installed> {
    installed().into_iter().find(|s| s.id == id)
}

pub fn source_of(series_or_chapter: &str) -> Option<Installed> {
    let rest = series_or_chapter.strip_prefix(PREFIX)?;
    let wanted = rest.rsplit_once('-')?.0;
    installed().into_iter().find(|s| slug(&s.id) == wanted)
}

fn forget_installed() {
    *installed_cache().lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// reads a downloaded package: source.json says what it is, main.wasm is the program
pub fn unpack(package: &[u8], repo: Option<&str>) -> Result<Installed, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).map_err(|_| t("That file isn't a source.").to_string())?;
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    for index in 0..zip.len() {
        let mut file = zip.by_index(index).map_err(|e| e.to_string())?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().map(|n| n.rsplit('/').next().unwrap_or_default().to_string()).unwrap_or_default();
        if !["main.wasm", "source.json", "settings.json", "filters.json", "icon.png"].contains(&name.as_str()) {
            continue;
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        files.insert(name, bytes);
    }
    let info: SourceFile = files
        .get("source.json")
        .and_then(|b| serde_json::from_slice(b).ok())
        .ok_or_else(|| t("That file isn't a source.").to_string())?;
    if !files.contains_key("main.wasm") {
        return Err(t("That file isn't a source.").to_string());
    }
    let single = info.config.as_ref().and_then(|c| c.get("languageSelectType")).and_then(|v| v.as_str()) != Some("multi");
    let url = info.info.url.clone().or_else(|| info.info.urls.first().cloned()).unwrap_or_default();
    let installed = Installed {
        id: info.info.id.clone(),
        name: info.info.name.clone(),
        version: info.info.version,
        languages: info.info.languages.clone(),
        url,
        urls: info.info.urls.clone(),
        content_rating: info.info.content_rating,
        listings: info
            .listings
            .iter()
            .map(|l| Listing { id: l.id.clone(), name: l.name.clone().unwrap_or_else(|| l.id.clone()), kind: l.kind })
            .collect(),
        repo: repo.map(str::to_string),
        single_language: single,
    };
    let dir = source_dir(&installed.id);
    let staging = sources_dir().join(format!(".{}-new", slug(&installed.id)));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    for (name, bytes) in &files {
        fs::write(staging.join(name), bytes).map_err(|e| e.to_string())?;
    }
    fs::write(staging.join("meta.json"), serde_json::to_vec_pretty(&installed).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    // what the source remembered (settings, logins) carries over to the new version
    if let Ok(saved) = fs::read(dir.join("defaults.json")) {
        let _ = fs::write(staging.join("defaults.json"), saved);
    }
    let _ = fs::remove_dir_all(&dir);
    fs::rename(&staging, &dir).map_err(|e| e.to_string())?;
    runtime::forget_module(&installed.id);
    forget_installed();
    // a source that can't even start is no use, better to say so now
    if let Err(error) = Runner::new(&installed) {
        let _ = fs::remove_dir_all(&dir);
        forget_installed();
        return Err(error);
    }
    Ok(installed)
}

pub fn install(available: &Available) -> Result<Installed, String> {
    if available.legacy {
        return Err(t("This source was made for an older version of the format and can't run here.").to_string());
    }
    let package = download(&available.download)?;
    let installed = unpack(&package, Some(&available.repo))?;
    crate::log::info(format!("installed source {} v{}", installed.id, installed.version));
    Ok(installed)
}

// the source the app suggests first, from Yomikaze's own list
pub const RECOMMENDED: &str = "en.weebcentral";
pub const RECOMMENDED_NAME: &str = "Weeb Central";
pub const RECOMMENDED_ICON: &str = "https://raw.githubusercontent.com/itskairo25/yomikaze-sources/main/icons/en.weebcentral-v8.png";

// adds Yomikaze's list when it's missing and installs the recommended source from it
pub fn install_recommended() -> Result<Installed, String> {
    let (_, sources) = if repos().iter().any(|r| r.url == YOMIKAZE_LIST) { fetch_list(YOMIKAZE_LIST)? } else { add_repo(YOMIKAZE_LIST)? };
    let wanted = sources
        .iter()
        .filter(|s| s.id == RECOMMENDED && !s.legacy)
        .max_by_key(|s| s.version)
        .ok_or_else(|| t("The recommended source isn't in the list right now.").to_string())?;
    install(wanted)
}

pub fn uninstall(id: &str) {
    let _ = fs::remove_dir_all(source_dir(id));
    runtime::forget_module(id);
    forget_installed();
}

pub fn icon_path(id: &str) -> PathBuf {
    source_dir(id).join("icon.png")
}

// settings.json's defaults, plus the languages and address every source can ask for
pub fn declared_defaults(source: &Installed) -> HashMap<String, Value> {
    let mut values = HashMap::new();
    let languages = if source.single_language { source.languages.iter().take(1).cloned().collect() } else { source.languages.clone() };
    values.insert("languages".to_string(), Value::List(languages));
    values.insert("url".to_string(), Value::Text(source.url.clone()));
    fn walk(items: &[serde_json::Value], values: &mut HashMap<String, Value>) {
        for item in items {
            if let Some(children) = item.get("items").and_then(|i| i.as_array()) {
                walk(children, values);
            }
            let (Some(key), Some(default)) = (item.get("key").and_then(|k| k.as_str()), item.get("default")) else { continue };
            let kind = item.get("type").and_then(|t| t.as_str()).unwrap_or_default();
            let value = match (kind, default) {
                ("stepper", serde_json::Value::Number(n)) => n.as_f64().map(|f| Value::Float(f as f32)),
                _ => Value::from_json(default),
            };
            if let Some(value) = value {
                values.insert(key.to_string(), value);
            }
        }
    }
    if let Some(items) = fs::read(source_dir(&source.id).join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.as_array().cloned())
    {
        walk(&items, &mut values);
    }
    values
}

// the series and chapters sources hand out

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SeriesRecord {
    source: String,
    manga: Manga,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ChapterRecord {
    series: String,
    chapter: postcard::Chapter,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    series: HashMap<String, SeriesRecord>,
    chapters: HashMap<String, ChapterRecord>,
}

struct Store {
    saved: Mutex<Saved>,
    // image address -> the source and what it said to fetch it with
    images: Mutex<HashMap<String, (String, Option<Vec<(String, String)>>)>>,
}

fn store() -> &'static Store {
    static STORE: OnceLock<Store> = OnceLock::new();
    STORE.get_or_init(|| {
        let saved: Saved = fs::read(store_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let images = saved
            .series
            .values()
            .filter_map(|r| r.manga.cover.clone().map(|c| (c, (r.source.clone(), None))))
            .collect();
        Store { saved: Mutex::new(saved), images: Mutex::new(images) }
    })
}

fn store_file() -> PathBuf {
    crate::store::data_dir().join("extensions.json")
}

impl Store {
    fn series(&self, id: &str) -> Option<SeriesRecord> {
        self.saved.lock().ok()?.series.get(id).cloned()
    }

    fn chapter(&self, id: &str) -> Option<ChapterRecord> {
        self.saved.lock().ok()?.chapters.get(id).cloned()
    }

    fn update(&self, series: Vec<(String, SeriesRecord)>, chapters: Vec<(String, ChapterRecord)>) {
        if let Ok(mut images) = self.images.lock() {
            for (_, record) in &series {
                if let Some(cover) = &record.manga.cover {
                    images.entry(cover.clone()).or_insert((record.source.clone(), None));
                }
            }
        }
        let Ok(mut saved) = self.saved.lock() else { return };
        saved.series.extend(series);
        saved.chapters.extend(chapters);
        if let Ok(bytes) = serde_json::to_vec(&*saved) {
            let _ = fs::write(store_file(), bytes);
        }
    }

    fn remember_image(&self, url: &str, source: &str, context: Option<Vec<(String, String)>>) {
        if let Ok(mut images) = self.images.lock() {
            images.insert(url.to_string(), (source.to_string(), context));
        }
    }
}

fn status_text(status: u8) -> &'static str {
    match status {
        1 => "Ongoing",
        2 => "Completed",
        3 => "Cancelled",
        4 => "Hiatus",
        _ => "",
    }
}

fn summary(source: &Installed, manga: &Manga) -> (String, MangaSummary) {
    let id = series_id(&source.id, &manga.key);
    let summary = MangaSummary {
        id: id.clone(),
        title: manga.title.clone(),
        status: Some(status_text(manga.status).to_string()).filter(|s| !s.is_empty()).map(|s| t(&s).to_string()),
        kind: Some(source.name.clone()),
        ..Default::default()
    };
    (id, summary)
}

// remembers what a source found, so it can be opened, saved and read
fn register(source: &Installed, page: postcard::MangaPage) -> ResultPage {
    let mut records = Vec::new();
    let mut items = Vec::new();
    for mut manga in page.entries {
        let (id, summary) = summary(source, &manga);
        // what was already known stays when a list only gives the title and cover
        if let Some(old) = store().series(&id) {
            let fresh = manga.clone();
            manga = old.manga;
            manga.title = fresh.title;
            if fresh.cover.is_some() {
                manga.cover = fresh.cover;
            }
        }
        manga.chapters = None;
        records.push((id, SeriesRecord { source: source.id.clone(), manga }));
        items.push(summary);
    }
    store().update(records, Vec::new());
    ResultPage { items, has_more: page.has_next_page }
}

pub fn search(source_id: &str, query: Option<&str>, page: i32) -> Result<ResultPage, String> {
    let source = source(source_id).ok_or_else(|| t("This source was removed.").to_string())?;
    let mut runner = Runner::new(&source)?;
    let mut found = runner.search(query, page)?;
    // some sources list nothing without a search, their own first listing is the catalog then
    let empty = query.is_none_or(|q| q.trim().is_empty());
    if empty && found.entries.is_empty() && runner.exports("get_manga_list") {
        if let Some(listing) = source.listings.first() {
            found = runner.listing(listing, page)?;
        }
    }
    Ok(register(&source, found))
}

// one row or tile of the search page: the catalog, a listing, or a sort or genre filter
pub fn browse(source_id: &str, pick: &discover::Pick, page: i32) -> Result<ResultPage, String> {
    match pick {
        discover::Pick::Catalog => search(source_id, None, page),
        discover::Pick::Listing(listing) => self::listing(source_id, listing, page),
        discover::Pick::Filtered(filter) => {
            let source = source(source_id).ok_or_else(|| t("This source was removed.").to_string())?;
            let mut runner = Runner::new(&source)?;
            let found = runner.search_with(None, page, &discover::encode(std::slice::from_ref(filter)))?;
            Ok(register(&source, found))
        }
    }
}

pub fn listing(source_id: &str, listing: &Listing, page: i32) -> Result<ResultPage, String> {
    let source = source(source_id).ok_or_else(|| t("This source was removed.").to_string())?;
    let mut runner = Runner::new(&source)?;
    let found = if runner.exports("get_manga_list") { runner.listing(listing, page)? } else { runner.search(None, page)? };
    Ok(register(&source, found))
}

fn record(manga_id: &str) -> Result<(Installed, SeriesRecord), String> {
    let record = store().series(manga_id).ok_or_else(|| t("This source was removed.").to_string())?;
    let source = source(&record.source).or_else(|| source_of(manga_id)).ok_or_else(|| t("This source was removed.").to_string())?;
    Ok((source, record))
}

pub fn cover_url(manga_id: &str) -> String {
    store().series(manga_id).and_then(|r| r.manga.cover).unwrap_or_default()
}

pub fn series_url(manga_id: &str) -> Option<String> {
    store().series(manga_id).and_then(|r| r.manga.url).filter(|u| u.starts_with("http"))
}

fn merge(into: &mut Manga, from: Manga) {
    into.title = if from.title.is_empty() { into.title.clone() } else { from.title };
    macro_rules! keep {
        ($($field:ident),*) => {$(if from.$field.is_some() { into.$field = from.$field; })*};
    }
    keep!(cover, artists, authors, description, url, tags, next_update_time);
    into.status = from.status;
    into.content_rating = from.content_rating;
    into.viewer = from.viewer;
    into.update_strategy = from.update_strategy;
}

pub fn detail(manga_id: &str) -> Result<MangaDetail, String> {
    let (source, mut record) = record(manga_id)?;
    match Runner::new(&source).and_then(|mut r| r.update(&record.manga, true, false)) {
        Ok(fresh) => {
            merge(&mut record.manga, fresh);
            record.manga.chapters = None;
            store().update(vec![(manga_id.to_string(), record.clone())], Vec::new());
        }
        // what's known is still worth showing
        Err(error) if record.manga.description.is_some() => crate::log::warn(format!("{manga_id}: {error}")),
        Err(error) => return Err(error),
    }
    let manga = &record.manga;
    let mut authors = manga.authors.clone().unwrap_or_default();
    for artist in manga.artists.clone().unwrap_or_default() {
        if !authors.contains(&artist) {
            authors.push(artist);
        }
    }
    Ok(MangaDetail {
        id: manga_id.to_string(),
        title: manga.title.clone(),
        authors,
        tags: manga.tags.clone().unwrap_or_default(),
        kind: source.name.clone(),
        status: t(status_text(manga.status)).to_string(),
        adult: manga.content_rating == 3,
        summary: manga.description.clone().map(|d| crate::opds::plain(&d)).unwrap_or_default(),
        ..Default::default()
    })
}

fn number(value: f32) -> String {
    if value.fract() == 0.0 { format!("{}", value as i64) } else { format!("{value}") }
}

pub fn chapter_name(chapter: &postcard::Chapter) -> String {
    let mut parts = Vec::new();
    if let Some(volume) = chapter.volume_number {
        parts.push(format!("{} {}", t("Vol."), number(volume)));
    }
    if let Some(number_) = chapter.chapter_number {
        parts.push(format!("{} {}", t("Chapter"), number(number_)));
    }
    let title = chapter.title.clone().filter(|t| !t.trim().is_empty());
    match (parts.is_empty(), title) {
        (true, Some(title)) => title,
        (true, None) => t("Chapter").to_string(),
        (false, Some(title)) if !parts.iter().any(|p| title.contains(p.as_str())) => format!("{}: {title}", parts.join(" ")),
        (false, _) => parts.join(" "),
    }
}

pub fn chapters(manga_id: &str) -> Result<Vec<Chapter>, String> {
    let (source, mut record) = record(manga_id)?;
    let fresh = Runner::new(&source)?.update(&record.manga, false, true)?;
    let list = fresh.chapters.clone().unwrap_or_default();
    merge(&mut record.manga, fresh);
    record.manga.chapters = None;
    let mut chapters = Vec::new();
    let mut records = Vec::new();
    for chapter in list.into_iter().filter(|c| !c.locked) {
        let id = chapter_id(&source.id, &record.manga.key, &chapter.key);
        chapters.push(Chapter { id: id.clone(), name: chapter_name(&chapter), date: chapter.date_uploaded });
        records.push((id, ChapterRecord { series: manga_id.to_string(), chapter }));
    }
    store().update(vec![(manga_id.to_string(), record)], records);
    Ok(chapters)
}

pub fn pages(chapter_id: &str) -> Result<Vec<String>, String> {
    let chapter = store().chapter(chapter_id).ok_or_else(|| t("This source was removed.").to_string())?;
    let (source, record) = record(&chapter.series)?;
    let pages = Runner::new(&source)?.pages(&record.manga, &chapter.chapter)?;
    let mut urls = Vec::new();
    for page in pages {
        if let PageContent::Url(url, context) = page.content {
            store().remember_image(&url, &source.id, context);
            urls.push(url);
        }
    }
    if urls.is_empty() {
        return Err(t("This chapter's pages can't be shown here yet.").to_string());
    }
    Ok(urls)
}

// images of source series are fetched the way their source says, None for other images
pub fn fetch_image(url: &str) -> Option<Result<Vec<u8>, String>> {
    let (source_id, context) = store().images.lock().ok()?.get(url).cloned()?;
    let source = source(&source_id)?;
    Some(fetch_with(&source, url, context.as_deref()))
}

fn fetch_with(source: &Installed, url: &str, context: Option<&[(String, String)]>) -> Result<Vec<u8>, String> {
    let mut request = runtime::Request::get(url);
    let mut asked = false;
    if let Ok(mut runner) = Runner::new(source) {
        if runner.exports("get_image_request") {
            if let Ok(wanted) = runner.image_request(url, context) {
                request = wanted;
                asked = true;
            }
        }
    }
    if !asked && !source.url.is_empty() {
        request.headers.push(("Referer".into(), format!("{}/", source.url.trim_end_matches('/'))));
    }
    if request.url.is_none() {
        request.url = Some(url.to_string());
    }
    let (status, _, _, data) = runtime::perform(source, &request)?;
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    if data.is_empty() {
        return Err("Empty image".to_string());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    // live: adds Yomikaze's list and installs the recommended source into YOMIKAZE_DATA_DIR
    #[test]
    #[ignore]
    fn recommended_installs() {
        assert!(std::env::var_os("YOMIKAZE_DATA_DIR").is_some(), "set YOMIKAZE_DATA_DIR");
        let installed = install_recommended().expect("install");
        assert_eq!(installed.id, RECOMMENDED);
        assert!(repos().iter().any(|r| r.url == YOMIKAZE_LIST));
        let found = search(RECOMMENDED, Some("one piece"), 1).expect("search");
        assert!(!found.items.is_empty());
    }

    // live: the rows and genres search shows, for the sources given in YOMIKAZE_DISCOVER
    #[test]
    #[ignore]
    fn discover_rows() {
        assert!(std::env::var_os("YOMIKAZE_DATA_DIR").is_some(), "set YOMIKAZE_DATA_DIR");
        let wanted = std::env::var("YOMIKAZE_DISCOVER").unwrap_or_else(|_| RECOMMENDED.to_string());
        for id in wanted.split(',') {
            let source = source(id).expect("installed");
            let shelves = discover::shelves(&source);
            let genres = discover::genres(&source);
            println!("== {id}: {} rows, {} genres", shelves.len(), genres.len());
            for shelf in &shelves {
                let found = browse(id, &shelf.pick, 1);
                println!("  {} -> {:?}", shelf.title, found.map(|p| p.items.iter().take(3).map(|m| m.title.clone()).collect::<Vec<_>>()));
            }
            for genre in genres.iter().take(3) {
                let found = browse(id, &genre.pick, 1);
                println!("  [{}] -> {:?}", genre.name, found.map(|p| p.items.iter().take(3).map(|m| m.title.clone()).collect::<Vec<_>>()));
            }
        }
    }

    #[test]
    fn lists_old_and_new() {
        let new = br#"{"name":"Community","sources":[{"id":"en.a","name":"A","version":3,"iconURL":"icons/a.png","downloadURL":"sources/a-v3.aix","languages":["en"],"contentRating":1}]}"#;
        let (name, list) = parse_list(new, "https://x.github.io/sources/index.min.json").unwrap();
        assert_eq!(name, "Community");
        assert_eq!(list[0].download, "https://x.github.io/sources/sources/a-v3.aix");
        assert_eq!(list[0].icon.as_deref(), Some("https://x.github.io/sources/icons/a.png"));
        assert!(!list[0].legacy);
        let old = br#"[{"id":"en.b","lang":"en","name":"B","version":1,"file":"b.aix","icon":"b.png","nsfw":0}]"#;
        let (_, list) = parse_list(old, "https://y.com/list/index.min.json").unwrap();
        assert_eq!(list[0].download, "https://y.com/list/sources/b.aix");
        assert!(list[0].legacy);
        assert!(parse_list(b"<html>", "https://z.com/").is_err());
    }

    #[test]
    fn list_addresses() {
        assert_eq!(candidates("example.github.io/sources")[0], "https://example.github.io/sources/index.min.json");
        assert_eq!(candidates("https://github.com/someone/list")[0], "https://raw.githubusercontent.com/someone/list/main/index.min.json");
        assert_eq!(candidates("https://x.com/index.json"), vec!["https://x.com/index.json"]);
    }

    #[test]
    fn chapter_names() {
        let c = |v: Option<f32>, n: Option<f32>, title: Option<&str>| postcard::Chapter { volume_number: v, chapter_number: n, title: title.map(str::to_string), ..Default::default() };
        assert_eq!(chapter_name(&c(None, Some(12.0), None)), "Chapter 12");
        assert_eq!(chapter_name(&c(Some(2.0), Some(12.5), Some("The end"))), "Vol. 2 Chapter 12.5: The end");
        assert_eq!(chapter_name(&c(None, None, Some("Oneshot"))), "Oneshot");
        assert_eq!(chapter_name(&c(None, Some(3.0), Some("Chapter 3"))), "Chapter 3");
    }
}

// runs real packages end to end: YK_AIX_DIR is a folder of .aix files, YK_AIX_ONLY picks some
#[cfg(test)]
mod live {
    use super::*;

    #[test]
    #[ignore]
    fn real_sources() {
        let dir = std::env::var("YK_AIX_DIR").expect("YK_AIX_DIR");
        let only: Vec<String> = std::env::var("YK_AIX_ONLY").unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
        let mut report = Vec::new();
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !only.is_empty() && !only.iter().any(|o| name.starts_with(o.as_str())) {
                continue;
            }
            let started = std::time::Instant::now();
            let outcome = (|| -> Result<String, String> {
                let source = unpack(&fs::read(entry.path()).unwrap(), None).map_err(|e| format!("install: {e}"))?;
                let found = search(&source.id, None, 1).map_err(|e| format!("browse: {e}"))?;
                let first = found.items.first().ok_or("browse: nothing")?.clone();
                let searched = search(&source.id, Some(&first.title.chars().take(6).collect::<String>()), 1).map(|p| p.items.len()).unwrap_or(0);
                let detail = detail(&first.id).map_err(|e| format!("detail: {e}"))?;
                let list = chapters(&first.id).map_err(|e| format!("chapters: {e}"))?;
                let chapter = list.last().ok_or("chapters: none")?;
                let pages = pages(&chapter.id).map_err(|e| format!("pages: {e}"))?;
                let image = crate::source::fetch_bytes(&pages[0]).map_err(|e| format!("image: {e}"))?;
                let format = image::guess_format(&image).map_err(|_| format!("image: not an image ({} bytes)", image.len()))?;
                let cover = crate::source::fetch_bytes(&cover_url(&first.id)).map(|b| b.len()).unwrap_or(0);
                Ok(format!(
                    "{} found, search {searched}, \"{}\" by {:?}, {} tags, {} chapters ({}), {} pages, {:?}, cover {cover}b",
                    found.items.len(),
                    detail.title,
                    detail.authors.first(),
                    detail.tags.len(),
                    list.len(),
                    chapter.name,
                    pages.len(),
                    format
                ))
            })();
            let line = match outcome {
                Ok(text) => format!("OK   {name} [{:.1}s] {text}", started.elapsed().as_secs_f32()),
                Err(error) => format!("FAIL {name} [{:.1}s] {}", started.elapsed().as_secs_f32(), error.chars().take(160).collect::<String>()),
            };
            println!("{line}");
            report.push(line);
        }
        let ok = report.iter().filter(|l| l.starts_with("OK")).count();
        println!("\n{ok} of {} work", report.len());
    }
}
