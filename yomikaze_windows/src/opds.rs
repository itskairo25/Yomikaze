// your own manga servers: komga, kavita, calibre-web, suwayomi and anything else that speaks opds 1.x.
// a feed whose entries are books is a series here, and its books are the chapters.
// series and chapter ids look like opds-<server>-<hash>, what they point at is kept in opds.json.
// the servers are in opds_servers.json with their passwords sealed by windows (dpapi), so they
// only open for this windows user on this pc.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::i18n::{t, tf};
use crate::model::{Chapter, MangaDetail, MangaSummary};
use crate::net;

pub const PREFIX: &str = "opds-";
const STREAM_REL: &str = "http://vaemendis.net/opds-pse/stream";
const IMAGE_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "bmp"];

pub fn is_opds(id: &str) -> bool {
    id.starts_with(PREFIX)
}

pub fn server_id_of(id: &str) -> &str {
    let rest = id.strip_prefix(PREFIX).unwrap_or(id);
    rest.split('-').next().unwrap_or(rest)
}

// servers

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub username: String,
    // the password, sealed with dpapi and base64 encoded
    #[serde(default)]
    sealed: String,
}

impl Server {
    pub fn new(name: &str, url: &str, username: &str) -> Self {
        Self { id: new_id(), name: name.to_string(), url: url.to_string(), username: username.to_string(), sealed: String::new() }
    }

    pub fn host(&self) -> String {
        url::Url::parse(self.url.trim()).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| self.url.clone())
    }
}

fn new_id() -> String {
    let seed = format!("{:?}{}", std::time::SystemTime::now(), std::process::id());
    hash(&seed)[..8].to_string()
}

fn servers_file() -> PathBuf {
    crate::store::data_dir().join("opds_servers.json")
}

pub fn servers() -> Vec<Server> {
    fs::read(servers_file()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

pub fn server(id: &str) -> Option<Server> {
    servers().into_iter().find(|s| s.id == id)
}

fn write_servers(list: &[Server]) {
    if let Ok(bytes) = serde_json::to_vec_pretty(list) {
        let _ = fs::write(servers_file(), bytes);
    }
    forget_auth();
}

// a new password replaces the old one, None keeps it
pub fn save(mut server: Server, password: Option<&str>) {
    let mut list = servers();
    let old = list.iter().find(|s| s.id == server.id).cloned();
    server.sealed = match password {
        Some("") => String::new(),
        Some(password) => seal(password).unwrap_or_default(),
        None => old.as_ref().map(|s| s.sealed.clone()).unwrap_or_default(),
    };
    // a new address for the same server keeps its series working
    if let Some(old) = &old {
        if let (Some(from), Some(to)) = (written_origin(&old.url), written_origin(&server.url)) {
            if from != to {
                store().rebase(&server.id, &from, &to);
            }
        }
    }
    match list.iter_mut().find(|s| s.id == server.id) {
        Some(slot) => *slot = server,
        None => list.push(server),
    }
    write_servers(&list);
}

pub fn remove(id: &str) {
    let list: Vec<Server> = servers().into_iter().filter(|s| s.id != id).collect();
    write_servers(&list);
    store().remove_server(id);
}

pub fn password(server: &Server) -> String {
    unseal(&server.sealed).unwrap_or_default()
}

// signing in

fn auth_cache() -> &'static Mutex<Option<HashMap<String, String>>> {
    static CACHE: OnceLock<Mutex<Option<HashMap<String, String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn forget_auth() {
    if let Ok(mut cache) = auth_cache().lock() {
        *cache = None;
    }
}

fn origin(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    Some(format!("{}://{}:{}", parsed.scheme(), parsed.host_str()?, parsed.port_or_known_default()?))
}

// scheme, host and port as they start a link
fn written_origin(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("{}://{}{port}", parsed.scheme(), parsed.host_str()?))
}

pub fn basic(username: &str, password: &str) -> Option<String> {
    if username.is_empty() {
        return None;
    }
    Some(format!("Basic {}", base64(format!("{username}:{password}").as_bytes())))
}

// the sign in of the server the address belongs to, also used for its images
pub fn authorization(url: &str) -> Option<String> {
    if !url.starts_with("http") {
        return None;
    }
    let key = origin(url)?;
    let mut cache = auth_cache().lock().ok()?;
    if cache.is_none() {
        let mut map = HashMap::new();
        for server in servers() {
            if let (Some(origin), Some(header)) = (origin(&server.url), basic(&server.username, &password(&server))) {
                map.insert(origin, header);
            }
        }
        *cache = Some(map);
    }
    cache.as_ref()?.get(&key).cloned()
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn unbase64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        buffer = buffer << 6 | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits & 0xFF) as u8);
        }
    }
    Some(out)
}

fn seal(plain: &str) -> Option<String> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData};
    use windows::core::PCWSTR;
    let bytes = plain.as_bytes();
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(&input, PCWSTR::null(), None, None, None, 0, &mut output).ok()?;
        let sealed = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        Some(base64(&sealed))
    }
}

fn unseal(sealed: &str) -> Option<String> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptUnprotectData};
    if sealed.is_empty() {
        return None;
    }
    let bytes = unbase64(sealed)?;
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(&input, None, None, None, None, 0, &mut output).ok()?;
        let plain = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        String::from_utf8(plain).ok()
    }
}

// fetching

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_body(Some(Duration::from_secs(300)))
            .user_agent("Yomikaze")
            .http_status_as_error(false)
            .build()
            .into()
    })
}

fn friendly(error: ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => t("The server took too long to answer.").to_string(),
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => t("Couldn't reach the server. Check the address and that it's running.").to_string(),
        other => format!("{other}"),
    }
}

// auth None uses the saved sign in of the server, Some("") none at all
pub fn fetch(url: &str, auth: Option<&str>) -> Result<Vec<u8>, String> {
    if net::offline_forced() {
        return Err("Offline mode is on.".to_string());
    }
    let result = fetch_once(url, auth);
    if let Err(error) = &result {
        crate::log::warn(format!("opds {}: {error}", origin(url).unwrap_or_default()));
    }
    result
}

fn fetch_once(url: &str, auth: Option<&str>) -> Result<Vec<u8>, String> {
    let header = auth.map(str::to_string).or_else(|| authorization(url)).filter(|h| !h.is_empty());
    let mut request = agent().get(url).header("Accept", "application/atom+xml, application/xml;q=0.9, */*;q=0.8");
    if let Some(header) = &header {
        request = request.header("Authorization", header);
    }
    let mut response = request.call().map_err(friendly)?;
    let status = response.status().as_u16();
    if status == 401 || status == 403 {
        return Err(t("The server didn't accept the username or password.").to_string());
    }
    if !(200..300).contains(&status) {
        return Err(tf("The server answered with an error (HTTP {code}).", &[("code", &status)]));
    }
    response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

pub fn feed(url: &str, auth: Option<&str>) -> Result<Feed, String> {
    let bytes = fetch(url, auth)?;
    parse_feed(&String::from_utf8_lossy(&bytes), url)
}

// the server's search, from an opensearch description or a template link
pub fn search_url(feed: &Feed, query: &str) -> Option<String> {
    let link = feed.links.iter().find(|l| l.rel == "search")?;
    let mut template = link.href.clone();
    if link.kind.contains("opensearchdescription") {
        let bytes = fetch(&link.href, None).ok()?;
        template = search_template(&String::from_utf8_lossy(&bytes), &link.href)?;
    }
    if !template.contains("{searchTerms}") {
        return None;
    }
    let mut filled = template.replace("{searchTerms}", &encode(query));
    // optional parameters like {startPage?} are left out
    while let (Some(start), Some(end)) = (filled.find('{'), filled.find('}')) {
        if end < start {
            break;
        }
        filled.replace_range(start..=end, "");
    }
    Some(filled)
}

fn encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

// feeds

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub rel: String,
    // absolute, stream links keep their {pageNumber}
    pub href: String,
    pub kind: String,
    pub count: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub updated: Option<i64>,
    pub summary: String,
    pub authors: Vec<String>,
    pub links: Vec<Link>,
}

impl Entry {
    pub fn stream(&self) -> Option<&Link> {
        self.links.iter().find(|l| l.rel == STREAM_REL && l.count.unwrap_or(0) > 0)
    }

    pub fn acquisition(&self) -> Option<&Link> {
        let list: Vec<&Link> = self.links.iter().filter(|l| l.rel.starts_with("http://opds-spec.org/acquisition")).collect();
        list.iter().find(|l| is_archive(l)).or(list.first()).copied()
    }

    pub fn cover(&self) -> Option<String> {
        self.links
            .iter()
            .find(|l| l.rel == "http://opds-spec.org/image" || l.rel == "x-stanza-cover-image")
            .or_else(|| self.thumbnail_link())
            .map(|l| l.href.clone())
    }

    pub fn thumbnail(&self) -> Option<String> {
        self.thumbnail_link().map(|l| l.href.clone()).or_else(|| self.cover())
    }

    fn thumbnail_link(&self) -> Option<&Link> {
        self.links.iter().find(|l| l.rel == "http://opds-spec.org/image/thumbnail" || l.rel == "http://opds-spec.org/thumbnail" || l.rel == "x-stanza-cover-image-thumbnail")
    }

    pub fn navigation(&self) -> Option<&Link> {
        self.links.iter().find(|l| l.kind.contains("atom+xml") && !l.rel.contains("acquisition") && !l.rel.contains("image"))
    }

    pub fn is_book(&self) -> bool {
        self.stream().is_some() || self.acquisition().is_some()
    }
}

fn is_archive(link: &Link) -> bool {
    let kind = link.kind.to_lowercase();
    let path = link.href.split('?').next().unwrap_or("").to_lowercase();
    kind.contains("zip") || kind.contains("cbz") || path.ends_with(".cbz") || path.ends_with(".zip")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feed {
    pub title: String,
    pub entries: Vec<Entry>,
    pub links: Vec<Link>,
}

impl Feed {
    pub fn next(&self) -> Option<String> {
        self.links.iter().find(|l| l.rel == "next").map(|l| l.href.clone())
    }

    pub fn has_search(&self) -> bool {
        self.links.iter().any(|l| l.rel == "search")
    }

    pub fn books(&self) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.is_book()).collect()
    }

    pub fn folders(&self) -> usize {
        self.entries.iter().filter(|e| !e.is_book() && e.navigation().is_some()).count()
    }
}

fn not_catalog() -> String {
    t("That address isn't an OPDS catalog. Check the address in Settings.").to_string()
}

// stream templates keep their {placeholders} through resolving
fn resolve(href: &str, base: &str) -> Option<String> {
    let escaped = href.replace('{', "%7B").replace('}', "%7D").replace(' ', "%20");
    let joined = url::Url::parse(base).ok()?.join(&escaped).ok()?;
    Some(joined.to_string().replace("%7B", "{").replace("%7D", "}"))
}

fn text_of(node: roxmltree::Node) -> String {
    node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect::<String>().trim().to_string()
}

fn link_of(node: roxmltree::Node, base: &str) -> Option<Link> {
    let href = resolve(node.attribute("href")?, base)?;
    let mut link = Link { href, ..Default::default() };
    for attribute in node.attributes() {
        match attribute.name() {
            "rel" => link.rel = attribute.value().to_string(),
            "type" => link.kind = attribute.value().to_string(),
            "count" => link.count = attribute.value().trim().parse().ok(),
            _ => {}
        }
    }
    Some(link)
}

fn date(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text.trim()).ok().map(|d| d.timestamp())
}

pub fn parse_feed(text: &str, base: &str) -> Result<Feed, String> {
    let document = roxmltree::Document::parse(text).map_err(|_| not_catalog())?;
    let root = document.root_element();
    if root.tag_name().name() != "feed" {
        return Err(not_catalog());
    }
    let mut feed = Feed::default();
    for child in root.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "title" => feed.title = text_of(child),
            "link" => feed.links.extend(link_of(child, base)),
            "entry" => {
                let mut entry = Entry::default();
                for part in child.children().filter(|n| n.is_element()) {
                    match part.tag_name().name() {
                        "title" => entry.title = text_of(part),
                        "id" => entry.id = text_of(part),
                        "updated" => entry.updated = date(&text_of(part)),
                        "author" => {
                            if let Some(name) = part.children().find(|n| n.tag_name().name() == "name") {
                                let name = text_of(name);
                                if !name.is_empty() {
                                    entry.authors.push(name);
                                }
                            }
                        }
                        "summary" | "content" if entry.summary.is_empty() => entry.summary = plain(&text_of(part)),
                        "link" => entry.links.extend(link_of(part, base)),
                        _ => {}
                    }
                }
                feed.entries.push(entry);
            }
            _ => {}
        }
    }
    Ok(feed)
}

fn search_template(text: &str, base: &str) -> Option<String> {
    let document = roxmltree::Document::parse(text).ok()?;
    let node = document
        .descendants()
        .find(|n| n.tag_name().name() == "Url" && n.attribute("type").is_some_and(|t| t.contains("atom")))?;
    resolve(node.attribute("template")?, base)
}

// summaries are often html
pub fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut tag = String::new();
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let name = tag.trim_start_matches('/').split_whitespace().next().unwrap_or("").to_lowercase();
                if name == "br" || name == "br/" || (tag.starts_with('/') && name == "p") {
                    out.push('\n');
                }
            }
            _ if in_tag => tag.push(c),
            _ => out.push(c),
        }
    }
    for (entity, character) in [("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&apos;", "'"), ("&nbsp;", " ")] {
        out = out.replace(entity, character);
    }
    let lines: Vec<String> = out.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let mut joined = lines.join("\n");
    while joined.contains("\n\n\n") {
        joined = joined.replace("\n\n\n", "\n\n");
    }
    joined.trim().to_string()
}

// series and books

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

pub fn series_id(server: &str, feed_url: &str) -> String {
    format!("{PREFIX}{server}-s{}", hash(feed_url))
}

pub fn book_id(server: &str, entry: &Entry) -> String {
    let key = if entry.id.is_empty() {
        entry.stream().or(entry.acquisition()).map(|l| l.href.clone()).unwrap_or_else(|| entry.title.clone())
    } else {
        entry.id.clone()
    };
    format!("{PREFIX}{server}-b{}", hash(&key))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SeriesRecord {
    pub server: String,
    pub feed: String,
    pub title: String,
    pub cover: Option<String>,
    pub summary: String,
    pub authors: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BookRecord {
    pub series: String,
    pub title: String,
    pub stream: Option<String>,
    pub count: Option<usize>,
    pub acquisition: Option<String>,
    pub updated: Option<i64>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    series: HashMap<String, SeriesRecord>,
    books: HashMap<String, BookRecord>,
}

pub struct Store {
    saved: Mutex<Saved>,
}

pub fn store() -> &'static Store {
    static STORE: OnceLock<Store> = OnceLock::new();
    STORE.get_or_init(|| {
        let saved = fs::read(store_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Store { saved: Mutex::new(saved) }
    })
}

fn store_file() -> PathBuf {
    crate::store::data_dir().join("opds.json")
}

impl Store {
    pub fn series(&self, id: &str) -> Option<SeriesRecord> {
        self.saved.lock().ok()?.series.get(id).cloned()
    }

    pub fn book(&self, id: &str) -> Option<BookRecord> {
        self.saved.lock().ok()?.books.get(id).cloned()
    }

    fn update(&self, series: Vec<(String, SeriesRecord)>, books: Vec<(String, BookRecord)>) {
        let Ok(mut saved) = self.saved.lock() else { return };
        saved.series.extend(series);
        saved.books.extend(books);
        Self::write(&saved);
    }

    fn rebase(&self, server: &str, from: &str, to: &str) {
        let start = format!("{PREFIX}{server}-");
        let moved = |link: &mut Option<String>| {
            if let Some(value) = link.as_mut() {
                if let Some(rest) = value.strip_prefix(from) {
                    *value = format!("{to}{rest}");
                }
            }
        };
        let Ok(mut saved) = self.saved.lock() else { return };
        for (id, series) in saved.series.iter_mut() {
            if id.starts_with(&start) {
                let mut feed = Some(series.feed.clone());
                moved(&mut feed);
                series.feed = feed.unwrap_or_default();
                moved(&mut series.cover);
            }
        }
        for (id, book) in saved.books.iter_mut() {
            if id.starts_with(&start) {
                moved(&mut book.stream);
                moved(&mut book.acquisition);
            }
        }
        Self::write(&saved);
    }

    fn remove_server(&self, server: &str) {
        let start = format!("{PREFIX}{server}-");
        let Ok(mut saved) = self.saved.lock() else { return };
        saved.series.retain(|id, _| !id.starts_with(&start));
        saved.books.retain(|id, _| !id.starts_with(&start));
        Self::write(&saved);
    }

    fn write(saved: &Saved) {
        if let Ok(bytes) = serde_json::to_vec(saved) {
            let _ = fs::write(store_file(), bytes);
        }
    }
}

fn book_records(books: &[&Entry], series: &str, server: &str) -> Vec<(String, BookRecord)> {
    books
        .iter()
        .map(|entry| {
            let stream = entry.stream();
            (
                book_id(server, entry),
                BookRecord {
                    series: series.to_string(),
                    title: entry.title.clone(),
                    stream: stream.map(|l| l.href.clone()),
                    count: stream.and_then(|l| l.count),
                    acquisition: entry.acquisition().map(|l| l.href.clone()),
                    updated: entry.updated,
                },
            )
        })
        .collect()
}

// remembers a feed of books as a series, so it can be opened, saved and read
pub fn register(feed: &Feed, url: &str, server: &Server, info: Option<&Entry>) -> MangaSummary {
    let id = series_id(&server.id, url);
    let old = store().series(&id);
    let books = feed.books();
    let title = info
        .map(|e| e.title.clone())
        .filter(|t| !t.is_empty())
        .or_else(|| Some(feed.title.clone()).filter(|t| !t.is_empty()))
        .or_else(|| old.as_ref().map(|s| s.title.clone()))
        .unwrap_or_else(|| server.name.clone());
    let record = SeriesRecord {
        server: server.id.clone(),
        feed: url.to_string(),
        title: title.clone(),
        cover: info.and_then(|e| e.cover()).or_else(|| old.as_ref().and_then(|s| s.cover.clone())).or_else(|| books.first().and_then(|e| e.cover())),
        summary: info.map(|e| e.summary.clone()).or_else(|| old.as_ref().map(|s| s.summary.clone())).unwrap_or_default(),
        authors: info
            .map(|e| e.authors.clone())
            .or_else(|| old.as_ref().map(|s| s.authors.clone()))
            .or_else(|| books.first().map(|e| e.authors.clone()))
            .unwrap_or_default(),
    };
    store().update(vec![(id.clone(), record)], book_records(&books, &id, &server.id));
    MangaSummary {
        id,
        title,
        kind: Some(server.name.clone()),
        latest_chapter: books.last().map(|e| e.title.clone()),
        ..Default::default()
    }
}

// the reader's chapter list for a page of books, newest first
pub fn chapters_of(feed: &Feed, server: &str) -> Vec<Chapter> {
    feed.books().iter().rev().map(|e| Chapter { id: book_id(server, e), name: e.title.clone(), date: e.updated }).collect()
}

pub fn cover_url(manga_id: &str) -> String {
    store().series(manga_id).and_then(|s| s.cover).unwrap_or_default()
}

pub fn detail(manga_id: &str) -> Result<MangaDetail, String> {
    let series = store().series(manga_id).ok_or_else(|| t("This source was removed from Settings.").to_string())?;
    Ok(MangaDetail {
        id: manga_id.to_string(),
        title: series.title.clone(),
        authors: series.authors.clone(),
        kind: server(&series.server).map(|s| s.name).unwrap_or_else(|| "OPDS".to_string()),
        summary: series.summary.clone(),
        ..Default::default()
    })
}

pub fn chapters(manga_id: &str) -> Result<Vec<Chapter>, String> {
    let series = store().series(manga_id).ok_or_else(|| t("This source was removed from Settings.").to_string())?;
    let source = server(&series.server).ok_or_else(|| t("This source was removed from Settings.").to_string())?;
    let mut next = series.feed.clone();
    let mut seen = HashSet::new();
    let mut books: Vec<Entry> = Vec::new();
    for _ in 0..60 {
        seen.insert(next.clone());
        let page = feed(&next, None)?;
        books.extend(page.books().into_iter().cloned());
        match page.next() {
            Some(following) if !seen.contains(&following) => next = following,
            _ => break,
        }
    }
    let refs: Vec<&Entry> = books.iter().collect();
    store().update(Vec::new(), book_records(&refs, manga_id, &source.id));
    Ok(books.iter().rev().map(|e| Chapter { id: book_id(&source.id, e), name: e.title.clone(), date: e.updated }).collect())
}

pub fn pages(chapter_id: &str) -> Result<Vec<String>, String> {
    let book = store().book(chapter_id).ok_or_else(|| t("This source was removed from Settings.").to_string())?;
    if server(server_id_of(chapter_id)).is_none() {
        return Err(t("This source was removed from Settings.").to_string());
    }
    // page by page when the server streams them
    if let (Some(stream), Some(count)) = (&book.stream, book.count) {
        if count > 0 {
            let template = stream.replace("{maxWidth}", "1600");
            return Ok((0..count).map(|n| template.replace("{pageNumber}", &n.to_string())).collect());
        }
    }
    let link = book.acquisition.ok_or_else(|| t("This book's format can't be read here, only CBZ and ZIP.").to_string())?;
    book_pages(chapter_id, &link)
}

// books without page streaming are fetched whole and unpacked into the cache folder
fn books_folder() -> PathBuf {
    crate::store::cache_dir().join("OPDSBooks")
}

fn book_pages(chapter_id: &str, link: &str) -> Result<Vec<String>, String> {
    let folder = books_folder().join(chapter_id);
    let page_url = |name: &str| format!("file:{}", folder.join(name).display());
    if folder.join(".done").exists() {
        let mut names: Vec<String> = fs::read_dir(&folder)
            .map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
            .unwrap_or_default();
        names.retain(|n| IMAGE_EXTENSIONS.iter().any(|ext| n.to_lowercase().ends_with(&format!(".{ext}"))));
        names.sort();
        if !names.is_empty() {
            return Ok(names.iter().map(|n| page_url(n)).collect());
        }
    }
    let bytes = fetch(link, None)?;
    let unsupported = || t("This book's format can't be read here, only CBZ and ZIP.").to_string();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| unsupported())?;
    let mut images: Vec<(usize, String)> = Vec::new();
    for index in 0..archive.len() {
        let Ok(entry) = archive.by_index(index) else { continue };
        if entry.is_dir() {
            continue;
        }
        let Ok(name) = entry.name().map(|n| n.to_string()) else { continue };
        let lower = name.to_lowercase();
        if lower.contains("__macosx/") || lower.rsplit('/').next().is_some_and(|f| f.starts_with('.')) {
            continue;
        }
        if IMAGE_EXTENSIONS.iter().any(|ext| lower.ends_with(&format!(".{ext}"))) {
            images.push((index, name));
        }
    }
    if images.is_empty() {
        return Err(unsupported());
    }
    images.sort_by(|a, b| crate::local::natural_key(&a.1).cmp(&crate::local::natural_key(&b.1)));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let mut pages = Vec::new();
    for (number, (index, name)) in images.iter().enumerate() {
        let mut entry = archive.by_index(*index).map_err(|e| e.to_string())?;
        let extension = name.rsplit('.').next().unwrap_or("jpg").to_lowercase();
        let page = format!("{:04}.{extension}", number + 1);
        let mut data = Vec::new();
        entry.read_to_end(&mut data).map_err(|e| e.to_string())?;
        fs::write(folder.join(&page), data).map_err(|e| e.to_string())?;
        pages.push(page_url(&page));
    }
    let _ = fs::write(folder.join(".done"), b"");
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KOMGA: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:pse="http://vaemendis.net/opds-pse/namespace" xmlns:opds="http://opds-spec.org/2010/catalog">
  <id>series-1</id>
  <title>Blue &amp; Red</title>
  <link rel="search" type="application/opensearchdescription+xml" href="/opds/v1.2/search"/>
  <link rel="next" href="?page=1"/>
  <entry>
    <title>Volume 1</title>
    <id>book-1</id>
    <updated>2024-05-01T10:00:00Z</updated>
    <author><name>Someone</name></author>
    <content type="text">First &lt;b&gt;book&lt;/b&gt;</content>
    <link rel="http://opds-spec.org/image/thumbnail" type="image/jpeg" href="/api/v1/books/1/thumbnail"/>
    <link rel="http://opds-spec.org/acquisition" type="application/zip" href="/api/v1/books/1/file"/>
    <link rel="http://vaemendis.net/opds-pse/stream" type="image/jpeg" pse:count="24" href="/api/v1/books/1/pages/{pageNumber}?zero_based=true"/>
  </entry>
  <entry>
    <title>Folder</title>
    <id>nav</id>
    <link rel="subsection" type="application/atom+xml;profile=opds-catalog;kind=acquisition" href="../series/2"/>
  </entry>
</feed>"#;

    #[test]
    fn a_komga_feed_reads() {
        let feed = parse_feed(KOMGA, "http://nas:25600/opds/v1.2/series/1").unwrap();
        assert_eq!(feed.title, "Blue & Red");
        assert_eq!(feed.entries.len(), 2);
        let book = &feed.entries[0];
        assert!(book.is_book());
        assert_eq!(book.authors, vec!["Someone".to_string()]);
        assert_eq!(book.summary, "First book");
        let stream = book.stream().unwrap();
        assert_eq!(stream.count, Some(24));
        assert_eq!(stream.href, "http://nas:25600/api/v1/books/1/pages/{pageNumber}?zero_based=true");
        assert_eq!(book.thumbnail().unwrap(), "http://nas:25600/api/v1/books/1/thumbnail");
        assert_eq!(feed.next().unwrap(), "http://nas:25600/opds/v1.2/series/1?page=1");
        let folder = &feed.entries[1];
        assert!(!folder.is_book());
        assert_eq!(folder.navigation().unwrap().href, "http://nas:25600/opds/v1.2/series/2");
        assert_eq!(feed.folders(), 1);
    }

    // talks to a real public catalog: cargo test live_catalog -- --ignored
    #[test]
    #[ignore]
    fn live_catalog() {
        let root = feed("https://manybooks.net/opds/", Some("")).unwrap();
        assert!(!root.entries.is_empty());
        let folder = root.entries.iter().find_map(|e| e.navigation()).unwrap().href.clone();
        let page = feed(&folder, Some("")).unwrap();
        println!("root {} entries, folder {} has {} entries, {} books, search {:?}", root.entries.len(), page.title, page.entries.len(), page.books().len(), search_url(&root, "manga"));
    }

    #[test]
    fn not_a_feed_is_refused() {
        assert!(parse_feed("<html><body>hi</body></html>", "http://x/").is_err());
    }

    #[test]
    fn base64_round_trips() {
        for text in ["", "a", "ab", "abc", "user:pässword!"] {
            assert_eq!(unbase64(&base64(text.as_bytes())).unwrap(), text.as_bytes());
        }
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
    }

    #[test]
    fn ids_name_their_server() {
        let id = series_id("ab12cd34", "http://x/feed");
        assert!(is_opds(&id));
        assert_eq!(server_id_of(&id), "ab12cd34");
    }
}
