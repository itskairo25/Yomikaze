// disk store for images and a gpu texture cache fed by decoder threads

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use egui::{ColorImage, Context, TextureHandle, TextureOptions, Vec2};
use sha2::{Digest, Sha256};

use crate::source;
use crate::store::{cache_dir, data_dir};

pub mod disk {
    use super::*;

    fn cache_folder() -> PathBuf {
        let dir = cache_dir().join("Images");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    fn downloads_folder() -> PathBuf {
        let dir = data_dir().join("Downloads");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    fn file_name(url: &str) -> String {
        let digest = Sha256::digest(url.as_bytes());
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }

    // keep stores the file in the permanent downloads folder
    pub fn bytes(url: &str, keep: bool) -> Result<Vec<u8>, String> {
        // a cropped or halved page comes from the same file as the page itself
        let url = base_url(url);
        if let Some(path) = url.strip_prefix("file:") {
            // ?rev only makes the cache key unique
            let path = path.split('?').next().unwrap_or(path);
            return fs::read(path).map_err(|e| e.to_string());
        }
        let name = file_name(url);
        let downloaded = downloads_folder().join(&name);
        let cached = cache_folder().join(&name);

        if let Ok(bytes) = fs::read(&downloaded) {
            return Ok(bytes);
        }
        if let Ok(bytes) = fs::read(&cached) {
            if keep {
                let _ = fs::write(&downloaded, &bytes);
            }
            return Ok(bytes);
        }
        // background previews come with the app's own name and no manga site referer
        let bytes = if crate::wallpapers::own_agent(url) { crate::wallpapers::fetch(url, false)? } else { source::fetch_bytes(url)? };
        let _ = fs::write(if keep { &downloaded } else { &cached }, &bytes);
        Ok(bytes)
    }

    pub fn remove_downloads(urls: &[String]) {
        let folder = downloads_folder();
        for url in urls {
            let _ = fs::remove_file(folder.join(file_name(url)));
        }
    }

    fn empty(dir: PathBuf) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    fn size(dir: PathBuf) -> u64 {
        fs::read_dir(dir)
            .map(|entries| entries.flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum())
            .unwrap_or(0)
    }

    pub fn remove_all_downloads() {
        empty(downloads_folder());
    }

    pub fn clear_cache() {
        empty(cache_folder());
    }

    pub fn cache_size() -> u64 {
        size(cache_folder())
    }

    pub fn downloads_size() -> u64 {
        size(downloads_folder())
    }
}

// a page drawn differently: its plain borders cut off, or one half of a two-page drawing.
// the change rides along in the link, so it gets its own place in the texture cache while the
// file on disk stays the one of the page.
const VARIANT: &str = "#yk=";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    Left,
    Right,
}

pub fn variant(url: &str, crop: bool, half: Option<Half>) -> String {
    let url = base_url(url);
    let mut ops = String::new();
    if crop {
        ops.push('c');
    }
    match half {
        Some(Half::Left) => ops.push('l'),
        Some(Half::Right) => ops.push('r'),
        None => {}
    }
    if ops.is_empty() { url.to_string() } else { format!("{url}{VARIANT}{ops}") }
}

pub fn base_url(url: &str) -> &str {
    url.split_once(VARIANT).map_or(url, |(base, _)| base)
}

pub fn half_of(url: &str) -> Option<Half> {
    let ops = url.split_once(VARIANT)?.1;
    if ops.contains('l') {
        Some(Half::Left)
    } else if ops.contains('r') {
        Some(Half::Right)
    } else {
        None
    }
}

fn crops(url: &str) -> bool {
    url.split_once(VARIANT).is_some_and(|(_, ops)| ops.contains('c'))
}

// how many plain white or black rows / columns surround the drawing. scans from each edge until a
// line has real content in it, never cuts more than a third of a side.
fn border_box(image: &image::RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let (width, height) = image.dimensions();
    if width < 64 || height < 64 {
        return None;
    }
    let luma = |x: u32, y: u32| {
        let p = image.get_pixel(x, y);
        (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000
    };
    // the corners decide whether the border is white or black
    let corners = [luma(1, 1), luma(width - 2, 1), luma(1, height - 2), luma(width - 2, height - 2)];
    let white = corners.iter().filter(|c| **c >= 232).count() >= 3;
    let black = corners.iter().filter(|c| **c <= 24).count() >= 3;
    if !white && !black {
        return None;
    }
    let plain = |value: u32| if white { value >= 226 } else { value <= 30 };
    // a line counts as border when nearly every sampled pixel is plain (allows scan specks)
    let row_plain = |y: u32| {
        let total = (width / 2).max(1);
        let hits = (0..width).step_by(2).filter(|x| plain(luma(*x, y))).count() as u32;
        hits * 1000 >= total * 995
    };
    let column_plain = |x: u32| {
        let total = (height / 2).max(1);
        let hits = (0..height).step_by(2).filter(|y| plain(luma(x, *y))).count() as u32;
        hits * 1000 >= total * 995
    };
    let mut top = 0;
    while top < height / 3 && row_plain(top) {
        top += 1;
    }
    let mut bottom = height;
    while bottom > height - height / 3 && row_plain(bottom - 1) {
        bottom -= 1;
    }
    let mut left = 0;
    while left < width / 3 && column_plain(left) {
        left += 1;
    }
    let mut right = width;
    while right > width - width / 3 && column_plain(right - 1) {
        right -= 1;
    }
    // a thin margin keeps the drawing from touching the screen edge
    let pad = 2;
    let (left, top) = (left.saturating_sub(pad), top.saturating_sub(pad));
    let (right, bottom) = ((right + pad).min(width), (bottom + pad).min(height));
    let changed = left > 0 || top > 0 || right < width || bottom < height;
    (changed && right > left + 32 && bottom > top + 32).then_some((left, top, right - left, bottom - top))
}

// applies the variant of a page: the half first, then the border crop
fn process(image: image::DynamicImage, url: &str) -> image::DynamicImage {
    let mut image = image;
    if let Some(half) = half_of(url) {
        let width = image.width() / 2;
        let x = if half == Half::Left { 0 } else { image.width() - width };
        image = image.crop_imm(x, 0, width, image.height());
    }
    if crops(url) {
        let rgba = image.to_rgba8();
        if let Some((x, y, w, h)) = border_box(&rgba) {
            image = image::DynamicImage::ImageRgba8(rgba).crop_imm(x, y, w, h);
        }
    }
    image
}

pub fn format_bytes(bytes: u64) -> String {
    let units = ["bytes", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < units.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} bytes")
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Kind {
    Cover,
    // full width, split into tiles when very tall
    Page,
    Blur,
    // banners and the wallpaper
    Wide,
}

impl Kind {
    fn max_width(self) -> u32 {
        match self {
            Kind::Cover => 420,
            Kind::Page => 1600,
            Kind::Blur => 64,
            // the background is kept sharp up to 4k
            Kind::Wide => 3840,
        }
    }
}

type Key = (String, Kind);

// gpus limit texture size, so tall webtoon strips are cut into tiles
const TILE_HEIGHT: usize = 4096;

struct Decoded {
    width: usize,
    height: usize,
    tiles: Vec<ColorImage>,
}

fn decode(bytes: &[u8], kind: Kind, url: &str) -> Result<Decoded, String> {
    let image = process(image::load_from_memory(bytes).map_err(|e| e.to_string())?, url);
    let max_width = kind.max_width();
    let mut image = if image.width() > max_width {
        let height = (image.height() as f64 * max_width as f64 / image.width() as f64).round().max(1.0) as u32;
        image.resize_exact(max_width, height, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    if kind == Kind::Blur {
        image = image.blur(4.0);
    }
    let rgba = image.to_rgba8();
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    let raw = rgba.into_raw();

    let mut tiles = Vec::new();
    let mut y = 0;
    while y < height {
        let tile_height = TILE_HEIGHT.min(height - y);
        let start = y * width * 4;
        let end = (y + tile_height) * width * 4;
        tiles.push(ColorImage::from_rgba_unmultiplied([width, tile_height], &raw[start..end]));
        y += tile_height;
    }
    Ok(Decoded { width, height, tiles })
}

pub struct Loaded {
    pub size: Vec2,
    pub tiles: Vec<(TextureHandle, Vec2)>,
}

impl Loaded {
    pub fn aspect(&self) -> f32 {
        if self.size.y > 0.0 { self.size.x / self.size.y } else { 0.7 }
    }

    pub fn first(&self) -> &TextureHandle {
        &self.tiles[0].0
    }

    fn pixels(&self) -> usize {
        (self.size.x * self.size.y) as usize
    }
}

enum Entry {
    Loading,
    Ready(Loaded),
    Failed,
}

struct Slot {
    entry: Entry,
    last_used: u64,
}

pub enum State<'a> {
    Loading,
    Ready(&'a Loaded),
    Failed,
}

pub struct Images {
    slots: HashMap<Key, Slot>,
    jobs: Sender<Key>,
    results: Receiver<(Key, Result<Decoded, String>)>,
    frame: u64,
    // rough gpu memory budget in pixels
    budget: usize,
}

impl Images {
    pub fn new(ctx: &Context) -> Self {
        let (job_tx, job_rx) = channel::<Key>();
        let (result_tx, result_rx) = channel();
        let job_rx = Arc::new(Mutex::new(job_rx));

        for _ in 0..6 {
            let jobs = job_rx.clone();
            let results = result_tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                loop {
                    let next = jobs.lock().ok().and_then(|rx| rx.recv().ok());
                    let Some(key) = next else { break };
                    let result = disk::bytes(&key.0, false).and_then(|bytes| decode(&bytes, key.1, &key.0));
                    if let Err(error) = &result {
                        crate::log::warn(format!("image failed: {} ({error})", base_url(&key.0)));
                    }
                    if results.send((key, result)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        }

        Self { slots: HashMap::new(), jobs: job_tx, results: result_rx, frame: 0, budget: 120_000_000 }
    }

    // call once per frame: uploads finished images and frees old ones
    pub fn begin_frame(&mut self, ctx: &Context) {
        self.frame += 1;
        while let Ok((key, result)) = self.results.try_recv() {
            let entry = match result {
                Ok(decoded) => {
                    let mut tiles = Vec::new();
                    for (index, tile) in decoded.tiles.into_iter().enumerate() {
                        let size = Vec2::new(tile.size[0] as f32, tile.size[1] as f32);
                        let handle = ctx.load_texture(format!("{}#{index}", key.0), tile, TextureOptions::LINEAR);
                        tiles.push((handle, size));
                    }
                    Entry::Ready(Loaded { size: Vec2::new(decoded.width as f32, decoded.height as f32), tiles })
                }
                Err(_) => Entry::Failed,
            };
            let last_used = self.slots.get(&key).map(|s| s.last_used).unwrap_or(self.frame);
            self.slots.insert(key, Slot { entry, last_used });
        }
        self.evict();
    }

    fn evict(&mut self) {
        let used: usize = self
            .slots
            .values()
            .map(|s| if let Entry::Ready(l) = &s.entry { l.pixels() } else { 0 })
            .sum();
        if used <= self.budget {
            return;
        }
        let mut candidates: Vec<(Key, u64, usize)> = self
            .slots
            .iter()
            .filter(|(_, s)| s.last_used + 2 < self.frame)
            .filter_map(|(k, s)| match &s.entry {
                Entry::Ready(l) => Some((k.clone(), s.last_used, l.pixels())),
                _ => None,
            })
            .collect();
        candidates.sort_by_key(|c| c.1);
        let mut over = used - self.budget;
        for (key, _, pixels) in candidates {
            if over == 0 {
                break;
            }
            self.slots.remove(&key);
            over = over.saturating_sub(pixels);
        }
    }

    pub fn get(&mut self, url: &str, kind: Kind) -> State<'_> {
        let key = (url.to_string(), kind);
        let frame = self.frame;
        if !self.slots.contains_key(&key) {
            self.slots.insert(key.clone(), Slot { entry: Entry::Loading, last_used: frame });
            let _ = self.jobs.send(key.clone());
        }
        let slot = self.slots.get_mut(&key).expect("just inserted");
        slot.last_used = frame;
        match &slot.entry {
            Entry::Loading => State::Loading,
            Entry::Ready(loaded) => State::Ready(loaded),
            Entry::Failed => State::Failed,
        }
    }

    pub fn prefetch(&mut self, url: &str, kind: Kind) {
        let _ = self.get(url, kind);
    }

    pub fn retry(&mut self, url: &str, kind: Kind) {
        self.slots.remove(&(url.to_string(), kind));
    }

    pub fn forget(&mut self, url: &str) {
        self.slots.retain(|k, _| k.0 != url);
    }

    pub fn clear(&mut self) {
        self.slots.clear();
    }

    pub fn retry_failed(&mut self) {
        let failed: HashSet<Key> = self
            .slots
            .iter()
            .filter(|(_, s)| matches!(s.entry, Entry::Failed))
            .map(|(k, _)| k.clone())
            .collect();
        for key in failed {
            self.slots.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_keep_the_page_link() {
        let url = "https://example.com/page/01.png";
        let left = variant(url, true, Some(Half::Left));
        assert_eq!(base_url(&left), url);
        assert_eq!(half_of(&left), Some(Half::Left));
        assert!(crops(&left));
        assert_eq!(variant(url, false, None), url);
        // a variant of a variant replaces it
        assert_eq!(variant(&left, false, Some(Half::Right)), format!("{url}#yk=r"));
    }

    #[test]
    fn white_borders_are_cut_and_drawings_kept() {
        // a 200x300 white page with a black drawing from (40, 50) to (160, 250)
        let mut page = image::RgbaImage::from_pixel(200, 300, image::Rgba([255, 255, 255, 255]));
        for y in 50..250 {
            for x in 40..160 {
                page.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
        let (x, y, w, h) = border_box(&page).expect("border found");
        assert_eq!((x, y), (38, 48));
        assert_eq!((w, h), (124, 204));
        // a page full of drawing up to the edges stays as it is
        let full = image::RgbaImage::from_pixel(200, 300, image::Rgba([120, 80, 60, 255]));
        assert!(border_box(&full).is_none());
    }
}
