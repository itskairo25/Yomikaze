// runs a source: its main.wasm is interpreted by wasmi and gets the functions sources expect
// from the app (std, env, net, html, defaults; canvas and js only answer with errors).
// values cross over as descriptors: numbers that stand for a buffer, a request or html nodes,
// kept here until the source drops them. a fresh instance runs every call, so calls can run
// side by side on any thread.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use wasmi::{Caller, Engine, Extern, Instance, Linker, Memory, Module, Store};

use super::Installed;
use super::dom::{self, Dom, Id};
use super::postcard::{self, Chapter, Listing, Manga, MangaPage, Page, Reader};
use super::{date, select};

// settings sources keep

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
pub enum Value {
    Bool(bool),
    Int(i32),
    Float(f32),
    Text(String),
    List(Vec<String>),
    Data(Vec<u8>),
}

impl Value {
    fn encode(&self) -> Vec<u8> {
        let mut w = postcard::Writer::new();
        match self {
            Value::Bool(v) => {
                w.bool(*v);
            }
            Value::Int(v) => {
                w.i32(*v);
            }
            Value::Float(v) => {
                w.f32(*v);
            }
            Value::Text(v) => {
                w.str(v);
            }
            Value::List(v) => {
                w.strings(v);
            }
            Value::Data(v) => return v.clone(),
        }
        w.finish()
    }

    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        Some(match value {
            serde_json::Value::Bool(b) => Value::Bool(*b),
            serde_json::Value::Number(n) => match n.as_i64() {
                Some(i) => Value::Int(i as i32),
                None => Value::Float(n.as_f64()? as f32),
            },
            serde_json::Value::String(s) => Value::Text(s.clone()),
            serde_json::Value::Array(items) => Value::List(items.iter().filter_map(|i| i.as_str().map(str::to_string)).collect()),
            _ => return None,
        })
    }
}

fn defaults_cache() -> &'static Mutex<HashMap<String, HashMap<String, Value>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, HashMap<String, Value>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn defaults_file(source: &Installed) -> std::path::PathBuf {
    super::source_dir(&source.id).join("defaults.json")
}

// the stored settings of a source, its own defaults filled in for what was never set
pub fn defaults(source: &Installed) -> HashMap<String, Value> {
    let mut cache = defaults_cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = cache.get(&source.id) {
        return found.clone();
    }
    let mut values: HashMap<String, Value> = super::declared_defaults(source);
    if let Some(saved) = std::fs::read(defaults_file(source)).ok().and_then(|b| serde_json::from_slice::<HashMap<String, Value>>(&b).ok()) {
        values.extend(saved);
    }
    cache.insert(source.id.clone(), values.clone());
    values
}

pub fn set_default(source: &Installed, key: &str, value: Option<Value>) {
    let mut values = defaults(source);
    match value {
        Some(value) => values.insert(key.to_string(), value),
        None => values.remove(key),
    };
    if let Ok(bytes) = serde_json::to_vec_pretty(&values) {
        let _ = std::fs::write(defaults_file(source), bytes);
    }
    defaults_cache().lock().unwrap_or_else(|e| e.into_inner()).insert(source.id.clone(), values);
}

pub fn forget_defaults(id: &str) {
    defaults_cache().lock().unwrap_or_else(|e| e.into_inner()).remove(id);
}

// what descriptors stand for

#[derive(Clone, Debug)]
pub struct Request {
    pub method: &'static str,
    pub url: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    response: Option<Response>,
}

impl Default for Request {
    fn default() -> Self {
        Self { method: "GET", url: None, headers: Vec::new(), body: None, response: None }
    }
}

impl Request {
    pub fn get(url: &str) -> Self {
        Self { url: Some(url.to_string()), ..Default::default() }
    }
}

#[derive(Clone, Debug)]
struct Response {
    status: u16,
    url: String,
    headers: Vec<(String, String)>,
    data: Vec<u8>,
}

type Doc = Rc<RefCell<Dom>>;

enum Item {
    Bytes(Vec<u8>),
    Request(Box<Request>),
    Node(Doc, Id),
    List(Doc, Vec<Id>),
}

pub struct Host {
    source: Installed,
    items: HashMap<i32, Item>,
    next: i32,
    last_message: Option<String>,
}

impl Host {
    fn put(&mut self, item: Item) -> i32 {
        self.next += 1;
        self.items.insert(self.next, item);
        self.next
    }

    fn bytes(&mut self, bytes: impl Into<Vec<u8>>) -> i32 {
        self.put(Item::Bytes(bytes.into()))
    }

    fn text(&mut self, text: Option<String>) -> i32 {
        match text {
            Some(text) => self.bytes(text.into_bytes()),
            None => HTML_NO_RESULT,
        }
    }
}

// error codes the sdk understands
const INVALID_DESCRIPTOR: i32 = -1;
const INVALID_STRING: i32 = -2;
const NET_INVALID_URL: i32 = -4;
const NET_INVALID_HTML: i32 = -5;
const NET_MISSING_RESPONSE: i32 = -8;
const NET_MISSING_URL: i32 = -9;
const NET_REQUEST_ERROR: i32 = -10;
const NET_NOT_AN_IMAGE: i32 = -12;
const HTML_INVALID_QUERY: i32 = -4;
const HTML_NO_RESULT: i32 = -5;
const STD_INVALID_BUFFER: i32 = -2;
const STD_FAILED_WRITE: i32 = -3;
const STD_INVALID_DATE: f64 = -5.0;

// memory

fn memory(caller: &Caller<'_, Host>) -> Option<Memory> {
    caller.get_export("memory").and_then(Extern::into_memory)
}

fn read_bytes(caller: &Caller<'_, Host>, ptr: i32, len: i32) -> Option<Vec<u8>> {
    if ptr < 0 || len < 0 {
        return None;
    }
    let memory = memory(caller)?;
    let data = memory.data(caller);
    data.get(ptr as usize..ptr as usize + len as usize).map(|s| s.to_vec())
}

fn read_text(caller: &Caller<'_, Host>, ptr: i32, len: i32) -> Option<String> {
    if len == 0 {
        return Some(String::new());
    }
    String::from_utf8(read_bytes(caller, ptr, len)?).ok()
}

fn write_bytes(caller: &mut Caller<'_, Host>, ptr: i32, bytes: &[u8]) -> bool {
    let Some(memory) = memory(caller) else { return false };
    ptr >= 0 && memory.write(caller, ptr as usize, bytes).is_ok()
}

// network

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .build()
            .into()
    })
}

// permits per period, and when the last requests went out
type Limit = (usize, Duration, VecDeque<Instant>);

fn limits() -> &'static Mutex<HashMap<String, Limit>> {
    static LIMITS: OnceLock<Mutex<HashMap<String, Limit>>> = OnceLock::new();
    LIMITS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn wait_for_turn(source: &str) {
    loop {
        let wait = {
            let mut all = limits().lock().unwrap_or_else(|e| e.into_inner());
            let Some((permits, period, sent)) = all.get_mut(source) else { return };
            let now = Instant::now();
            while sent.front().is_some_and(|t| now.duration_since(*t) >= *period) {
                sent.pop_front();
            }
            if sent.len() < *permits {
                sent.push_back(now);
                return;
            }
            *period - now.duration_since(*sent.front().unwrap())
        };
        std::thread::sleep(wait.min(Duration::from_secs(5)));
    }
}

pub fn perform(source: &Installed, request: &Request) -> Result<(u16, String, Vec<(String, String)>, Vec<u8>), String> {
    if crate::net::offline_forced() {
        return Err("Offline mode is on.".to_string());
    }
    let url = request.url.clone().ok_or("no url")?;
    wait_for_turn(&source.id);
    let mut builder = ureq::http::Request::builder().method(request.method).uri(&url);
    let has = |name: &str| request.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    for (key, value) in &request.headers {
        builder = builder.header(key.as_str(), value.as_str());
    }
    if !has("user-agent") {
        builder = builder.header("User-Agent", crate::source::USER_AGENT);
    }
    if !has("accept-language") {
        builder = builder.header("Accept-Language", "en-US,en;q=0.9");
    }
    let result = match &request.body {
        Some(body) => builder.body(body.clone()).map_err(|e| e.to_string()).and_then(|r| agent().run(r).map_err(|e| e.to_string())),
        None => builder.body(()).map_err(|e| e.to_string()).and_then(|r| agent().run(r).map_err(|e| e.to_string())),
    };
    let mut response = result.map_err(|e| {
        crate::log::warn(format!("{}: {url}: {e}", source.id));
        e
    })?;
    use ureq::ResponseExt;
    let status = response.status().as_u16();
    let final_url = response.get_uri().to_string();
    let headers = response
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let data = response.body_mut().with_config().limit(64 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())?;
    Ok((status, final_url, headers, data))
}

fn send(source: &Installed, request: &mut Request) -> i32 {
    if request.url.is_none() {
        return NET_MISSING_URL;
    }
    match perform(source, request) {
        Ok((status, url, headers, data)) => {
            request.response = Some(Response { status, url, headers, data });
            0
        }
        Err(_) => NET_REQUEST_ERROR,
    }
}

fn method(code: i32) -> &'static str {
    ["GET", "POST", "PUT", "HEAD", "DELETE", "PATCH", "OPTIONS", "CONNECT", "TRACE"].get(code.max(0) as usize).copied().unwrap_or("GET")
}

// the functions sources import

fn link(linker: &mut Linker<Host>) -> Result<(), wasmi::Error> {
    // std
    linker.func_wrap("std", "destroy", |mut c: Caller<'_, Host>, rid: i32| {
        c.data_mut().items.remove(&rid);
    })?;
    linker.func_wrap("std", "buffer_len", |c: Caller<'_, Host>, rid: i32| -> i32 {
        match c.data().items.get(&rid) {
            Some(Item::Bytes(bytes)) => bytes.len() as i32,
            _ => INVALID_DESCRIPTOR,
        }
    })?;
    linker.func_wrap("std", "read_buffer", |mut c: Caller<'_, Host>, rid: i32, ptr: i32, len: i32| -> i32 {
        let bytes = match c.data().items.get(&rid) {
            Some(Item::Bytes(bytes)) => bytes.clone(),
            _ => return INVALID_DESCRIPTOR,
        };
        if len < 0 || len as usize > bytes.len() {
            return STD_INVALID_BUFFER;
        }
        if write_bytes(&mut c, ptr, &bytes[..len as usize]) { 0 } else { STD_FAILED_WRITE }
    })?;
    linker.func_wrap("std", "current_date", || -> f64 { chrono::Utc::now().timestamp_millis() as f64 / 1000.0 })?;
    linker.func_wrap("std", "utc_offset", || -> i64 { chrono::Local::now().offset().local_minus_utc() as i64 })?;
    linker.func_wrap(
        "std",
        "parse_date",
        |c: Caller<'_, Host>, sp: i32, sl: i32, fp: i32, fl: i32, lp: i32, ll: i32, tp: i32, tl: i32| -> f64 {
            let (Some(text), Some(format)) = (read_text(&c, sp, sl), read_text(&c, fp, fl)) else {
                return STD_INVALID_DATE;
            };
            let locale = if ll > 0 { read_text(&c, lp, ll) } else { None };
            let zone = if tl > 0 { read_text(&c, tp, tl) } else { None };
            date::parse(&text, &format, locale.as_deref(), zone.as_deref()).map(|t| t as f64).unwrap_or(STD_INVALID_DATE)
        },
    )?;

    // env
    linker.func_wrap("env", "abort", |mut c: Caller<'_, Host>| {
        let message = c.data_mut().last_message.clone().unwrap_or_default();
        crate::log::warn(format!("{} stopped: {message}", c.data().source.id));
    })?;
    linker.func_wrap("env", "print", |mut c: Caller<'_, Host>, ptr: i32, len: i32| {
        if let Some(text) = read_bytes(&c, ptr, len) {
            let text = String::from_utf8_lossy(&text).into_owned();
            crate::log::info(format!("[{}] {text}", c.data().source.id));
            c.data_mut().last_message = Some(text);
        }
    })?;
    linker.func_wrap("env", "sleep", |seconds: i32| {
        std::thread::sleep(Duration::from_secs(seconds.clamp(0, 30) as u64));
    })?;
    linker.func_wrap("env", "send_partial_result", |_: i32| {})?;

    // net
    linker.func_wrap("net", "init", |mut c: Caller<'_, Host>, code: i32| -> i32 {
        c.data_mut().put(Item::Request(Box::new(Request { method: method(code), ..Default::default() })))
    })?;
    linker.func_wrap("net", "set_url", |mut c: Caller<'_, Host>, rid: i32, ptr: i32, len: i32| -> i32 {
        let Some(text) = read_text(&c, ptr, len) else { return INVALID_STRING };
        let Ok(url) = url::Url::parse(text.trim()) else { return NET_INVALID_URL };
        match c.data_mut().items.get_mut(&rid) {
            Some(Item::Request(request)) => {
                request.url = Some(url.to_string());
                0
            }
            _ => INVALID_DESCRIPTOR,
        }
    })?;
    linker.func_wrap("net", "set_header", |mut c: Caller<'_, Host>, rid: i32, kp: i32, kl: i32, vp: i32, vl: i32| -> i32 {
        let (Some(key), Some(value)) = (read_text(&c, kp, kl), read_text(&c, vp, vl)) else { return INVALID_STRING };
        match c.data_mut().items.get_mut(&rid) {
            Some(Item::Request(request)) => {
                request.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(&key));
                request.headers.push((key, value));
                0
            }
            _ => INVALID_DESCRIPTOR,
        }
    })?;
    linker.func_wrap("net", "set_body", |mut c: Caller<'_, Host>, rid: i32, ptr: i32, len: i32| -> i32 {
        let Some(body) = read_bytes(&c, ptr, len) else { return INVALID_STRING };
        match c.data_mut().items.get_mut(&rid) {
            Some(Item::Request(request)) => {
                request.body = Some(body);
                0
            }
            _ => INVALID_DESCRIPTOR,
        }
    })?;
    linker.func_wrap("net", "set_timeout", |c: Caller<'_, Host>, rid: i32, _seconds: f64| -> i32 {
        if matches!(c.data().items.get(&rid), Some(Item::Request(_))) { 0 } else { INVALID_DESCRIPTOR }
    })?;
    linker.func_wrap("net", "set_rate_limit", |c: Caller<'_, Host>, permits: i32, period: i32, unit: i32| {
        let seconds = period.max(1) as u64 * match unit {
            1 => 60,
            2 => 3600,
            _ => 1,
        };
        limits().lock().unwrap_or_else(|e| e.into_inner()).insert(
            c.data().source.id.clone(),
            (permits.max(1) as usize, Duration::from_secs(seconds), VecDeque::new()),
        );
    })?;
    linker.func_wrap("net", "send", |mut c: Caller<'_, Host>, rid: i32| -> i32 {
        let Some(Item::Request(request)) = c.data_mut().items.remove(&rid) else { return INVALID_DESCRIPTOR };
        let mut request = request;
        let result = send(&c.data().source, &mut request);
        c.data_mut().items.insert(rid, Item::Request(request));
        result
    })?;
    linker.func_wrap("net", "send_all", |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> i32 {
        let Some(raw) = read_bytes(&c, ptr, len.max(0) * 4) else { return INVALID_DESCRIPTOR };
        let rids: Vec<i32> = raw.chunks_exact(4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let mut requests: Vec<(i32, Option<Box<Request>>)> = rids
            .iter()
            .map(|rid| match c.data_mut().items.remove(rid) {
                Some(Item::Request(request)) => (*rid, Some(request)),
                Some(other) => {
                    c.data_mut().items.insert(*rid, other);
                    (*rid, None)
                }
                None => (*rid, None),
            })
            .collect();
        let source = c.data().source.clone();
        let source = &source;
        let codes: Vec<i32> = std::thread::scope(|scope| {
            let handles: Vec<_> = requests
                .iter_mut()
                .map(|(_, request)| {
                    scope.spawn(move || match request {
                        Some(request) => send(source, request),
                        None => INVALID_DESCRIPTOR,
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap_or(NET_REQUEST_ERROR)).collect()
        });
        for (rid, request) in requests {
            if let Some(request) = request {
                c.data_mut().items.insert(rid, Item::Request(request));
            }
        }
        if codes.iter().all(|&code| code == 0) {
            return 0;
        }
        let out: Vec<u8> = rids.iter().zip(&codes).flat_map(|(rid, code)| if *code == 0 { *rid } else { *code }.to_le_bytes()).collect();
        write_bytes(&mut c, ptr, &out);
        NET_REQUEST_ERROR
    })?;
    fn response<'a>(c: &'a Caller<'_, Host>, rid: i32) -> Result<&'a Response, i32> {
        match c.data().items.get(&rid) {
            Some(Item::Request(request)) => request.response.as_ref().ok_or(NET_MISSING_RESPONSE),
            _ => Err(INVALID_DESCRIPTOR),
        }
    }
    linker.func_wrap("net", "data_len", |c: Caller<'_, Host>, rid: i32| -> i32 {
        response(&c, rid).map(|r| r.data.len() as i32).unwrap_or_else(|e| e)
    })?;
    linker.func_wrap("net", "read_data", |mut c: Caller<'_, Host>, rid: i32, ptr: i32, size: i32| -> i32 {
        let data = match response(&c, rid) {
            Ok(r) => r.data.clone(),
            Err(e) => return e,
        };
        let size = (size.max(0) as usize).min(data.len());
        if write_bytes(&mut c, ptr, &data[..size]) { 0 } else { -11 }
    })?;
    linker.func_wrap("net", "get_image", |_: i32| -> i32 { NET_NOT_AN_IMAGE })?;
    linker.func_wrap("net", "get_status_code", |c: Caller<'_, Host>, rid: i32| -> i32 {
        response(&c, rid).map(|r| r.status as i32).unwrap_or_else(|e| e)
    })?;
    linker.func_wrap("net", "get_url", |mut c: Caller<'_, Host>, rid: i32| -> i32 {
        let url = match c.data().items.get(&rid) {
            Some(Item::Request(request)) => request.response.as_ref().map(|r| r.url.clone()).or_else(|| request.url.clone()),
            _ => return INVALID_DESCRIPTOR,
        };
        match url {
            Some(url) => c.data_mut().bytes(url),
            None => NET_MISSING_URL,
        }
    })?;
    linker.func_wrap("net", "get_header", |mut c: Caller<'_, Host>, rid: i32, kp: i32, kl: i32| -> i32 {
        let Some(key) = read_text(&c, kp, kl) else { return INVALID_STRING };
        let value = match response(&c, rid) {
            Ok(r) => r.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case(&key)).map(|(_, v)| v.clone()).collect::<Vec<_>>(),
            Err(e) => return e,
        };
        if value.is_empty() { -7 } else { c.data_mut().bytes(value.join(", ")) }
    })?;
    linker.func_wrap("net", "html", |mut c: Caller<'_, Host>, rid: i32| -> i32 {
        let (text, url) = match response(&c, rid) {
            Ok(r) => (String::from_utf8_lossy(&r.data).into_owned(), r.url.clone()),
            Err(e) => return e,
        };
        if text.is_empty() {
            return NET_INVALID_HTML;
        }
        let doc = Rc::new(RefCell::new(Dom::parse(&text, &url)));
        c.data_mut().put(Item::Node(doc, dom::ROOT))
    })?;

    link_html(linker)?;

    // defaults
    linker.func_wrap("defaults", "get", |mut c: Caller<'_, Host>, kp: i32, kl: i32| -> i32 {
        let Some(key) = read_text(&c, kp, kl) else { return -1 };
        let value = defaults(&c.data().source).get(&key).cloned();
        match value {
            Some(value) => c.data_mut().bytes(value.encode()),
            None => -2,
        }
    })?;
    linker.func_wrap("defaults", "set", |c: Caller<'_, Host>, kp: i32, kl: i32, kind: i32, ptr: i32| -> i32 {
        let Some(key) = read_text(&c, kp, kl) else { return -1 };
        if kind == 6 {
            set_default(&c.data().source, &key, None);
            return 0;
        }
        let Some(head) = read_bytes(&c, ptr, 4) else { return -2 };
        let total = i32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let Some(data) = read_bytes(&c, ptr + 8, total - 8) else { return -2 };
        let mut r = Reader::new(&data);
        let value = match kind {
            0 => Some(Value::Data(data.clone())),
            1 => r.bool().map(Value::Bool),
            2 => r.i32().map(Value::Int),
            3 => r.f32().map(Value::Float),
            4 => r.str().map(Value::Text),
            5 => r.list(|r| r.str()).map(Value::List),
            _ => None,
        };
        match value {
            Some(value) => {
                set_default(&c.data().source, &key, Some(value));
                0
            }
            None => -4,
        }
    })?;

    // drawing and javascript aren't available here: the calls fail and the source carries on without them
    linker.func_wrap("canvas", "new_context", |_: f32, _: f32| -> i32 { -1 })?;
    linker.func_wrap("canvas", "set_transform", |_: i32, _: f32, _: f32, _: f32, _: f32, _: f32| -> i32 { -1 })?;
    linker.func_wrap("canvas", "copy_image", |_: i32, _: i32, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32| -> i32 { -1 })?;
    linker.func_wrap("canvas", "draw_image", |_: i32, _: i32, _: f32, _: f32, _: f32, _: f32| -> i32 { -1 })?;
    linker.func_wrap("canvas", "fill", |_: i32, _: i32, _: f32, _: f32, _: f32, _: f32| -> i32 { -1 })?;
    linker.func_wrap("canvas", "stroke", |_: i32, _: i32, _: i32| -> i32 { -1 })?;
    linker.func_wrap("canvas", "draw_text", |_: i32, _: i32, _: i32, _: f32, _: f32, _: f32, _: i32, _: f32, _: f32, _: f32, _: f32| -> i32 { -1 })?;
    linker.func_wrap("canvas", "get_image", |_: i32| -> i32 { -1 })?;
    linker.func_wrap("canvas", "new_image", |_: i32, _: i32| -> i32 { -1 })?;
    linker.func_wrap("canvas", "get_image_data", |_: i32| -> i32 { -1 })?;
    linker.func_wrap("canvas", "get_image_width", |_: i32| -> f32 { 0.0 })?;
    linker.func_wrap("canvas", "get_image_height", |_: i32| -> f32 { 0.0 })?;
    linker.func_wrap("canvas", "system_font", |_: i32| -> i32 { -1 })?;
    linker.func_wrap("js", "context_create", || -> i32 { -1 })?;
    linker.func_wrap("js", "context_eval", |_: i32, _: i32, _: i32| -> i32 { -1 })?;
    linker.func_wrap("js", "webview_create", || -> i32 { -1 })?;
    linker.func_wrap("js", "webview_load", |_: i32, _: i32| -> i32 { -1 })?;
    linker.func_wrap("js", "webview_load_html", |_: i32, _: i32, _: i32, _: i32, _: i32| -> i32 { -1 })?;
    linker.func_wrap("js", "webview_wait_for_load", |_: i32| -> i32 { -1 })?;
    linker.func_wrap("js", "webview_eval", |_: i32, _: i32, _: i32| -> i32 { -1 })?;
    linker.func_wrap("js", "webview_add_user_script", |_: i32, _: i32, _: i32, _: i32, _: i32| -> i32 { -1 })?;
    Ok(())
}

// the node or the nodes a descriptor stands for
fn nodes(c: &Caller<'_, Host>, rid: i32) -> Option<(Doc, Vec<Id>, bool)> {
    match c.data().items.get(&rid)? {
        Item::Node(doc, id) => Some((doc.clone(), vec![*id], false)),
        Item::List(doc, ids) => Some((doc.clone(), ids.clone(), true)),
        _ => None,
    }
}

fn node(c: &Caller<'_, Host>, rid: i32) -> Option<(Doc, Id)> {
    match c.data().items.get(&rid)? {
        Item::Node(doc, id) => Some((doc.clone(), *id)),
        Item::List(doc, ids) => ids.first().map(|id| (doc.clone(), *id)),
        _ => None,
    }
}

fn link_html(linker: &mut Linker<Host>) -> Result<(), wasmi::Error> {
    fn parse(mut c: Caller<'_, Host>, hp: i32, hl: i32, bp: i32, bl: i32, fragment: bool) -> i32 {
        let Some(html) = read_bytes(&c, hp, hl) else { return INVALID_STRING };
        let base = if bl > 0 { read_text(&c, bp, bl).unwrap_or_default() } else { String::new() };
        let html = String::from_utf8_lossy(&html);
        let dom = if fragment { Dom::parse_fragment(&html, &base) } else { Dom::parse(&html, &base) };
        c.data_mut().put(Item::Node(Rc::new(RefCell::new(dom)), dom::ROOT))
    }
    linker.func_wrap("html", "parse", |c: Caller<'_, Host>, hp: i32, hl: i32, bp: i32, bl: i32| -> i32 { parse(c, hp, hl, bp, bl, false) })?;
    linker.func_wrap("html", "parse_fragment", |c: Caller<'_, Host>, hp: i32, hl: i32, bp: i32, bl: i32| -> i32 {
        parse(c, hp, hl, bp, bl, true)
    })?;
    linker.func_wrap("html", "escape", |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> i32 {
        let Some(text) = read_text(&c, ptr, len) else { return INVALID_STRING };
        c.data_mut().bytes(dom::escape(&text, false))
    })?;
    linker.func_wrap("html", "unescape", |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> i32 {
        let Some(text) = read_text(&c, ptr, len) else { return INVALID_STRING };
        c.data_mut().bytes(dom::unescape(&text))
    })?;
    linker.func_wrap("html", "kind", |c: Caller<'_, Host>, rid: i32| -> i32 {
        match c.data().items.get(&rid) {
            Some(Item::Node(doc, id)) => match doc.borrow().nodes[*id].kind {
                dom::Kind::Document => 7,
                dom::Kind::Element { .. } => 5,
                dom::Kind::Text(_) => 2,
                dom::Kind::Data(_) => 3,
                dom::Kind::Comment(_) => 4,
            },
            Some(Item::List(..)) => 6,
            Some(_) => 0,
            None => INVALID_DESCRIPTOR,
        }
    })?;

    // lists
    linker.func_wrap("html", "size", |c: Caller<'_, Host>, rid: i32| -> i32 {
        match c.data().items.get(&rid) {
            Some(Item::List(_, ids)) => ids.len() as i32,
            Some(Item::Node(..)) => 1,
            _ => INVALID_DESCRIPTOR,
        }
    })?;
    linker.func_wrap("html", "get", |mut c: Caller<'_, Host>, rid: i32, index: i32| -> i32 {
        let Some((doc, ids, _)) = nodes(&c, rid) else { return INVALID_DESCRIPTOR };
        match ids.get(index.max(0) as usize) {
            Some(&id) if index >= 0 => c.data_mut().put(Item::Node(doc, id)),
            _ => HTML_NO_RESULT,
        }
    })?;
    linker.func_wrap("html", "first", |mut c: Caller<'_, Host>, rid: i32| -> i32 {
        let Some((doc, ids, _)) = nodes(&c, rid) else { return INVALID_DESCRIPTOR };
        match ids.first() {
            Some(&id) => c.data_mut().put(Item::Node(doc, id)),
            None => HTML_NO_RESULT,
        }
    })?;
    linker.func_wrap("html", "last", |mut c: Caller<'_, Host>, rid: i32| -> i32 {
        let Some((doc, ids, _)) = nodes(&c, rid) else { return INVALID_DESCRIPTOR };
        match ids.last() {
            Some(&id) => c.data_mut().put(Item::Node(doc, id)),
            None => HTML_NO_RESULT,
        }
    })?;

    // finding
    fn select_into(mut c: Caller<'_, Host>, rid: i32, qp: i32, ql: i32, first: bool) -> i32 {
        let Some(query) = read_text(&c, qp, ql) else { return INVALID_STRING };
        let Some((doc, ids, _)) = nodes(&c, rid) else { return INVALID_DESCRIPTOR };
        let selector = match select::parse(&query) {
            Ok(s) => s,
            Err(error) => {
                crate::log::warn(format!("[{}] selector {query:?}: {error}", c.data().source.id));
                return HTML_INVALID_QUERY;
            }
        };
        let found = select::select_in(&doc.borrow(), &ids, &selector);
        if first {
            match found.first() {
                Some(&id) => c.data_mut().put(Item::Node(doc, id)),
                None => HTML_NO_RESULT,
            }
        } else {
            c.data_mut().put(Item::List(doc, found))
        }
    }
    linker.func_wrap("html", "select", |c: Caller<'_, Host>, rid: i32, qp: i32, ql: i32| -> i32 { select_into(c, rid, qp, ql, false) })?;
    linker.func_wrap("html", "select_first", |c: Caller<'_, Host>, rid: i32, qp: i32, ql: i32| -> i32 {
        select_into(c, rid, qp, ql, true)
    })?;

    // moving around
    fn relative(mut c: Caller<'_, Host>, rid: i32, step: fn(&Dom, Id) -> Option<Id>) -> i32 {
        let Some((doc, id)) = node(&c, rid) else { return INVALID_DESCRIPTOR };
        let found = step(&doc.borrow(), id);
        match found {
            Some(found) => c.data_mut().put(Item::Node(doc, found)),
            None => HTML_NO_RESULT,
        }
    }
    linker.func_wrap("html", "parent", |c: Caller<'_, Host>, rid: i32| -> i32 { relative(c, rid, Dom::parent) })?;
    linker.func_wrap("html", "next", |c: Caller<'_, Host>, rid: i32| -> i32 { relative(c, rid, Dom::next) })?;
    linker.func_wrap("html", "previous", |c: Caller<'_, Host>, rid: i32| -> i32 { relative(c, rid, Dom::previous) })?;
    fn list(mut c: Caller<'_, Host>, rid: i32, step: fn(&Dom, Id) -> Vec<Id>) -> i32 {
        let Some((doc, id)) = node(&c, rid) else { return INVALID_DESCRIPTOR };
        let found = step(&doc.borrow(), id);
        c.data_mut().put(Item::List(doc, found))
    }
    linker.func_wrap("html", "children", |c: Caller<'_, Host>, rid: i32| -> i32 { list(c, rid, Dom::element_children) })?;
    linker.func_wrap("html", "siblings", |c: Caller<'_, Host>, rid: i32| -> i32 { list(c, rid, Dom::element_siblings) })?;
    linker.func_wrap("html", "child_nodes", |c: Caller<'_, Host>, rid: i32| -> i32 {
        list(c, rid, |dom, id| dom.nodes[id].children.clone())
    })?;

    // reading
    fn joined(mut c: Caller<'_, Host>, rid: i32, separator: &str, read: fn(&Dom, Id) -> String) -> i32 {
        let Some((doc, ids, _)) = nodes(&c, rid) else { return INVALID_DESCRIPTOR };
        let text = ids.iter().map(|&id| read(&doc.borrow(), id)).collect::<Vec<_>>().join(separator);
        c.data_mut().bytes(text)
    }
    linker.func_wrap("html", "text", |c: Caller<'_, Host>, rid: i32| -> i32 {
        joined(c, rid, " ", |dom, id| match &dom.nodes[id].kind {
            dom::Kind::Text(t) => t.split_whitespace().collect::<Vec<_>>().join(" "),
            _ => dom.text(id),
        })
    })?;
    linker.func_wrap("html", "untrimmed_text", |c: Caller<'_, Host>, rid: i32| -> i32 { joined(c, rid, " ", Dom::untrimmed_text) })?;
    linker.func_wrap("html", "html", |c: Caller<'_, Host>, rid: i32| -> i32 { joined(c, rid, "\n", Dom::inner_html) })?;
    linker.func_wrap("html", "outer_html", |c: Caller<'_, Host>, rid: i32| -> i32 { joined(c, rid, "\n", Dom::outer_html) })?;
    linker.func_wrap("html", "own_text", |c: Caller<'_, Host>, rid: i32| -> i32 { joined(c, rid, " ", Dom::own_text) })?;
    linker.func_wrap("html", "data", |c: Caller<'_, Host>, rid: i32| -> i32 { joined(c, rid, "", Dom::data) })?;
    fn single(mut c: Caller<'_, Host>, rid: i32, read: fn(&Dom, Id) -> Option<String>) -> i32 {
        let Some((doc, id)) = node(&c, rid) else { return INVALID_DESCRIPTOR };
        let value = read(&doc.borrow(), id);
        c.data_mut().text(value)
    }
    linker.func_wrap("html", "id", |c: Caller<'_, Host>, rid: i32| -> i32 { single(c, rid, |d, i| d.attr(i, "id")) })?;
    linker.func_wrap("html", "class_name", |c: Caller<'_, Host>, rid: i32| -> i32 { single(c, rid, |d, i| d.attr(i, "class")) })?;
    linker.func_wrap("html", "tag_name", |c: Caller<'_, Host>, rid: i32| -> i32 { single(c, rid, |d, i| d.name(i).map(str::to_string)) })?;
    linker.func_wrap("html", "base_uri", |c: Caller<'_, Host>, rid: i32| -> i32 { single(c, rid, |d, _| Some(d.base.clone())) })?;
    linker.func_wrap("html", "attr", |mut c: Caller<'_, Host>, rid: i32, kp: i32, kl: i32| -> i32 {
        let Some(key) = read_text(&c, kp, kl) else { return INVALID_STRING };
        let Some((doc, ids, _)) = nodes(&c, rid) else { return INVALID_DESCRIPTOR };
        let value = ids.iter().find_map(|&id| doc.borrow().attr(id, &key));
        c.data_mut().text(value)
    })?;
    linker.func_wrap("html", "has_attr", |c: Caller<'_, Host>, rid: i32, kp: i32, kl: i32| -> i32 {
        let (Some(key), Some((doc, ids, _))) = (read_text(&c, kp, kl), nodes(&c, rid)) else { return 0 };
        ids.iter().any(|&id| doc.borrow().has_attr(id, &key)) as i32
    })?;
    linker.func_wrap("html", "has_class", |c: Caller<'_, Host>, rid: i32, kp: i32, kl: i32| -> i32 {
        let (Some(class), Some((doc, ids, _))) = (read_text(&c, kp, kl), nodes(&c, rid)) else { return 0 };
        ids.iter().any(|&id| doc.borrow().has_class(id, &class)) as i32
    })?;

    // changing
    linker.func_wrap("html", "remove", |c: Caller<'_, Host>, rid: i32| -> i32 {
        let Some((doc, ids, _)) = nodes(&c, rid) else { return INVALID_DESCRIPTOR };
        for id in ids {
            doc.borrow_mut().remove(id);
        }
        0
    })?;
    linker.func_wrap("html", "set_text", |c: Caller<'_, Host>, rid: i32, ptr: i32, len: i32| -> i32 {
        let Some(text) = read_text(&c, ptr, len) else { return INVALID_STRING };
        let Some((doc, ids, _)) = nodes(&c, rid) else { return INVALID_DESCRIPTOR };
        for id in ids {
            doc.borrow_mut().set_text(id, &text);
        }
        0
    })?;
    Ok(())
}

// running

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(Engine::default)
}

fn modules() -> &'static Mutex<HashMap<String, (u32, Module)>> {
    static MODULES: OnceLock<Mutex<HashMap<String, (u32, Module)>>> = OnceLock::new();
    MODULES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn forget_module(id: &str) {
    modules().lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    forget_defaults(id);
}

fn module(source: &Installed) -> Result<Module, String> {
    if let Some((version, module)) = modules().lock().unwrap_or_else(|e| e.into_inner()).get(&source.id) {
        if *version == source.version {
            return Ok(module.clone());
        }
    }
    let bytes = std::fs::read(super::source_dir(&source.id).join("main.wasm")).map_err(|e| format!("{}: {e}", source.name))?;
    let module = Module::new(engine(), &bytes[..]).map_err(|e| format!("{}: {e}", source.name))?;
    modules().lock().unwrap_or_else(|e| e.into_inner()).insert(source.id.clone(), (source.version, module.clone()));
    Ok(module)
}

pub struct Runner {
    store: Store<Host>,
    instance: Instance,
    memory: Memory,
}

fn error_text(code: i32) -> String {
    match code {
        -2 => "This source can't do that.",
        -3 => "The source's website didn't answer.",
        -4 => "The source couldn't read the website.",
        -5 | -6 => "This source needs something Yomikaze can't run yet.",
        -7 | -8 | -9 => "The source couldn't understand the answer.",
        _ => "The source ran into a problem.",
    }
    .to_string()
}

impl Runner {
    pub fn new(source: &Installed) -> Result<Self, String> {
        let module = module(source)?;
        let mut store = Store::new(engine(), Host { source: source.clone(), items: HashMap::new(), next: 0, last_message: None });
        let mut linker = Linker::new(engine());
        link(&mut linker).map_err(|e| e.to_string())?;
        let instance = linker.instantiate_and_start(&mut store, &module).map_err(|e| format!("{}: {e}", source.name))?;
        let memory = instance.get_memory(&store, "memory").ok_or("no memory")?;
        let mut runner = Self { store, instance, memory };
        if let Ok(start) = runner.instance.get_typed_func::<(), ()>(&runner.store, "start") {
            start.call(&mut runner.store, ()).map_err(|e| runner.trap(e))?;
        }
        Ok(runner)
    }

    pub fn exports(&self, name: &str) -> bool {
        self.instance.get_export(&self.store, name).is_some()
    }

    fn trap(&self, error: wasmi::Error) -> String {
        crate::log::warn(format!("{}: {error}", self.store.data().source.id));
        match self.store.data().last_message.clone() {
            Some(message) if !message.is_empty() => message,
            _ => error_text(0),
        }
    }

    fn put(&mut self, bytes: Vec<u8>) -> i32 {
        self.store.data_mut().bytes(bytes)
    }

    // what an exported function handed back: a buffer with its length up front, or an error
    fn result(&mut self, ptr: i32) -> Result<Vec<u8>, String> {
        if ptr < 0 {
            return Err(error_text(ptr));
        }
        let data = self.memory.data(&self.store);
        let at = ptr as usize;
        let int = |offset: usize| data.get(at + offset..at + offset + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let len = int(0).ok_or("bad result")?;
        let outcome = if len == -1 {
            let total = int(8).ok_or("bad result")? as usize;
            let message = data.get(at + 12..at + total.max(12)).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
            Err(if message.is_empty() { error_text(-1) } else { message })
        } else {
            data.get(at + 8..at + len.max(8) as usize).map(|b| b.to_vec()).ok_or_else(|| "bad result".to_string())
        };
        if let Ok(free) = self.instance.get_typed_func::<i32, ()>(&self.store, "free_result") {
            let _ = free.call(&mut self.store, ptr);
        }
        outcome
    }

    fn call<P: wasmi::WasmParams>(&mut self, name: &str, params: P) -> Result<Vec<u8>, String> {
        let func = self.instance.get_typed_func::<P, i32>(&self.store, name).map_err(|_| error_text(-2))?;
        let ptr = func.call(&mut self.store, params).map_err(|e| self.trap(e))?;
        self.result(ptr)
    }

    pub fn search(&mut self, query: Option<&str>, page: i32) -> Result<MangaPage, String> {
        self.search_with(query, page, &[0])
    }

    // filters are a postcard list of filter values, [0] is none
    pub fn search_with(&mut self, query: Option<&str>, page: i32, filters: &[u8]) -> Result<MangaPage, String> {
        let query = match query.filter(|q| !q.trim().is_empty()) {
            Some(query) => self.put(query.as_bytes().to_vec()),
            None => -1,
        };
        let filters = self.put(filters.to_vec());
        let bytes = self.call("get_search_manga_list", (query, page, filters))?;
        MangaPage::read(&mut Reader::new(&bytes)).ok_or_else(|| error_text(-9))
    }

    pub fn listing(&mut self, listing: &Listing, page: i32) -> Result<MangaPage, String> {
        let rid = self.put(listing.encode());
        let bytes = self.call("get_manga_list", (rid, page))?;
        MangaPage::read(&mut Reader::new(&bytes)).ok_or_else(|| error_text(-9))
    }

    pub fn update(&mut self, manga: &Manga, details: bool, chapters: bool) -> Result<Manga, String> {
        let rid = self.put(manga.encode());
        let bytes = self.call("get_manga_update", (rid, details as i32, chapters as i32))?;
        Manga::read(&mut Reader::new(&bytes)).ok_or_else(|| error_text(-9))
    }

    pub fn pages(&mut self, manga: &Manga, chapter: &Chapter) -> Result<Vec<Page>, String> {
        let manga = self.put(manga.encode());
        let chapter = self.put(chapter.encode());
        let bytes = self.call("get_page_list", (manga, chapter))?;
        Reader::new(&bytes).list(Page::read).ok_or_else(|| error_text(-9))
    }

    // the request the source wants an image fetched with: its address and headers
    pub fn image_request(&mut self, url: &str, context: Option<&[(String, String)]>) -> Result<Request, String> {
        let url = self.put(postcard::string(url));
        let context = match context {
            Some(pairs) => {
                let mut w = postcard::Writer::new();
                w.varint(pairs.len() as u64);
                for (k, v) in pairs {
                    w.str(k).str(v);
                }
                let bytes = w.finish();
                self.put(bytes)
            }
            None => -1,
        };
        let bytes = self.call("get_image_request", (url, context))?;
        let rid = Reader::new(&bytes).i32().ok_or_else(|| error_text(-9))?;
        match self.store.data_mut().items.remove(&rid) {
            Some(Item::Request(request)) => Ok(*request),
            _ => Err(error_text(-9)),
        }
    }
}
