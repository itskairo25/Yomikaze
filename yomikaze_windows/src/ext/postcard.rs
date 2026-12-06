// the compact binary format sources and the app pass their values in (postcard):
// unsigned numbers are varints, signed ones zigzag varints, floats little endian,
// strings and lists start with their length, options with a 0 or 1 byte, enums with their index

use serde::{Deserialize, Serialize};

#[derive(Default)]
pub struct Writer {
    pub bytes: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn varint(&mut self, mut value: u64) -> &mut Self {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            if value == 0 {
                self.bytes.push(byte);
                return self;
            }
            self.bytes.push(byte | 0x80);
        }
    }

    pub fn i32(&mut self, value: i32) -> &mut Self {
        self.varint(((value << 1) ^ (value >> 31)) as u32 as u64)
    }

    pub fn i64(&mut self, value: i64) -> &mut Self {
        self.varint(((value << 1) ^ (value >> 63)) as u64)
    }

    pub fn bool(&mut self, value: bool) -> &mut Self {
        self.bytes.push(value as u8);
        self
    }

    pub fn f32(&mut self, value: f32) -> &mut Self {
        self.bytes.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn str(&mut self, value: &str) -> &mut Self {
        self.varint(value.len() as u64);
        self.bytes.extend_from_slice(value.as_bytes());
        self
    }

    pub fn strings(&mut self, values: &[String]) -> &mut Self {
        self.varint(values.len() as u64);
        for value in values {
            self.str(value);
        }
        self
    }

    pub fn option<T>(&mut self, value: Option<&T>, write: impl FnOnce(&mut Self, &T)) -> &mut Self
    where
        T: ?Sized,
    {
        match value {
            Some(value) => {
                self.bytes.push(1);
                write(self, value);
            }
            None => self.bytes.push(0),
        }
        self
    }

    pub fn opt_str(&mut self, value: &Option<String>) -> &mut Self {
        self.option(value.as_deref(), |w, v| {
            w.str(v);
        })
    }

    pub fn opt_strings(&mut self, value: &Option<Vec<String>>) -> &mut Self {
        self.option(value.as_deref(), |w, v| {
            w.strings(v);
        })
    }

    pub fn finish(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.bytes)
    }
}

pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn byte(&mut self) -> Option<u8> {
        let byte = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    pub fn varint(&mut self) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..70).step_by(7) {
            let byte = self.byte()?;
            value |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    pub fn len(&mut self) -> Option<usize> {
        let len = self.varint()? as usize;
        // a length longer than what's left can't be right
        (len <= self.bytes.len().saturating_sub(self.at).max(0) || len == 0).then_some(len)
    }

    pub fn i32(&mut self) -> Option<i32> {
        let raw = self.varint()? as u32;
        Some(((raw >> 1) as i32) ^ -((raw & 1) as i32))
    }

    pub fn i64(&mut self) -> Option<i64> {
        let raw = self.varint()?;
        Some(((raw >> 1) as i64) ^ -((raw & 1) as i64))
    }

    pub fn bool(&mut self) -> Option<bool> {
        Some(self.byte()? != 0)
    }

    pub fn f32(&mut self) -> Option<f32> {
        let slice = self.bytes.get(self.at..self.at + 4)?;
        self.at += 4;
        Some(f32::from_le_bytes(slice.try_into().ok()?))
    }

    pub fn str(&mut self) -> Option<String> {
        let len = self.len()?;
        let slice = self.bytes.get(self.at..self.at + len)?;
        self.at += len;
        Some(String::from_utf8_lossy(slice).into_owned())
    }

    pub fn option<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<Option<T>> {
        match self.byte()? {
            0 => Some(None),
            1 => read(self).map(Some),
            _ => None,
        }
    }

    pub fn list<T>(&mut self, mut read: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let len = self.varint()? as usize;
        let mut items = Vec::with_capacity(len.min(4096));
        for _ in 0..len {
            items.push(read(self)?);
        }
        Some(items)
    }

    pub fn opt_str(&mut self) -> Option<Option<String>> {
        self.option(|r| r.str())
    }

    pub fn opt_strings(&mut self) -> Option<Option<Vec<String>>> {
        self.option(|r| r.list(|r| r.str()))
    }

    pub fn map(&mut self) -> Option<Vec<(String, String)>> {
        self.list(|r| Some((r.str()?, r.str()?)))
    }
}

// the values sources work with

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Manga {
    pub key: String,
    pub title: String,
    pub cover: Option<String>,
    pub artists: Option<Vec<String>>,
    pub authors: Option<Vec<String>>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub tags: Option<Vec<String>>,
    // unknown, ongoing, completed, cancelled, hiatus
    pub status: u8,
    // unknown, safe, suggestive, nsfw
    pub content_rating: u8,
    pub viewer: u8,
    pub update_strategy: u8,
    pub next_update_time: Option<i64>,
    #[serde(skip)]
    pub chapters: Option<Vec<Chapter>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub key: String,
    pub title: Option<String>,
    pub chapter_number: Option<f32>,
    pub volume_number: Option<f32>,
    pub date_uploaded: Option<i64>,
    pub scanlators: Option<Vec<String>>,
    pub url: Option<String>,
    pub language: Option<String>,
    pub thumbnail: Option<String>,
    pub locked: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MangaPage {
    pub entries: Vec<Manga>,
    pub has_next_page: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PageContent {
    Url(String, Option<Vec<(String, String)>>),
    Text(String),
    Image(i32),
    Zip(String, String),
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Page {
    pub content: PageContent,
    pub thumbnail: Option<String>,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Listing {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: u8,
}

impl Manga {
    pub fn write(&self, w: &mut Writer) {
        w.str(&self.key)
            .str(&self.title)
            .opt_str(&self.cover)
            .opt_strings(&self.artists)
            .opt_strings(&self.authors)
            .opt_str(&self.description)
            .opt_str(&self.url)
            .opt_strings(&self.tags)
            .varint(self.status as u64)
            .varint(self.content_rating as u64)
            .varint(self.viewer as u64)
            .varint(self.update_strategy as u64)
            .option(self.next_update_time.as_ref(), |w, v| {
                w.i64(*v);
            })
            .option(self.chapters.as_deref(), |w, chapters| {
                w.varint(chapters.len() as u64);
                for chapter in chapters {
                    chapter.write(w);
                }
            });
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        self.write(&mut w);
        w.finish()
    }

    pub fn read(r: &mut Reader) -> Option<Self> {
        Some(Self {
            key: r.str()?,
            title: r.str()?,
            cover: r.opt_str()?,
            artists: r.opt_strings()?,
            authors: r.opt_strings()?,
            description: r.opt_str()?,
            url: r.opt_str()?,
            tags: r.opt_strings()?,
            status: r.varint()? as u8,
            content_rating: r.varint()? as u8,
            viewer: r.varint()? as u8,
            update_strategy: r.varint()? as u8,
            next_update_time: r.option(|r| r.i64())?,
            chapters: r.option(|r| r.list(Chapter::read))?,
        })
    }
}

impl Chapter {
    pub fn write(&self, w: &mut Writer) {
        w.str(&self.key)
            .opt_str(&self.title)
            .option(self.chapter_number.as_ref(), |w, v| {
                w.f32(*v);
            })
            .option(self.volume_number.as_ref(), |w, v| {
                w.f32(*v);
            })
            .option(self.date_uploaded.as_ref(), |w, v| {
                w.i64(*v);
            })
            .opt_strings(&self.scanlators)
            .opt_str(&self.url)
            .opt_str(&self.language)
            .opt_str(&self.thumbnail)
            .bool(self.locked);
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        self.write(&mut w);
        w.finish()
    }

    pub fn read(r: &mut Reader) -> Option<Self> {
        Some(Self {
            key: r.str()?,
            title: r.opt_str()?,
            chapter_number: r.option(|r| r.f32())?,
            volume_number: r.option(|r| r.f32())?,
            date_uploaded: r.option(|r| r.i64())?,
            scanlators: r.opt_strings()?,
            url: r.opt_str()?,
            language: r.opt_str()?,
            thumbnail: r.opt_str()?,
            locked: r.bool()?,
        })
    }
}

impl MangaPage {
    pub fn read(r: &mut Reader) -> Option<Self> {
        Some(Self { entries: r.list(Manga::read)?, has_next_page: r.bool()? })
    }
}

impl Page {
    pub fn read(r: &mut Reader) -> Option<Self> {
        let content = match r.varint()? {
            0 => PageContent::Url(r.str()?, r.option(|r| r.map())?),
            1 => PageContent::Text(r.str()?),
            2 => PageContent::Image(r.i32()?),
            3 => PageContent::Zip(r.str()?, r.str()?),
            _ => return None,
        };
        let thumbnail = r.opt_str()?;
        let _has_description = r.bool()?;
        let description = r.opt_str()?;
        Some(Self { content, thumbnail, description })
    }
}

impl Listing {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.str(&self.id).str(&self.name).varint(self.kind as u64);
        w.finish()
    }
}

pub fn string(value: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.str(value);
    w.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manga_round_trips() {
        let manga = Manga {
            key: "one-piece".into(),
            title: "One Piece".into(),
            cover: Some("https://x/c.jpg".into()),
            authors: Some(vec!["Oda".into()]),
            status: 1,
            content_rating: 1,
            next_update_time: Some(-5),
            chapters: Some(vec![Chapter { key: "c1".into(), chapter_number: Some(1.5), locked: true, ..Default::default() }]),
            ..Default::default()
        };
        let bytes = manga.encode();
        assert_eq!(Manga::read(&mut Reader::new(&bytes)), Some(manga));
    }

    #[test]
    fn zigzag_matches_postcard() {
        let mut w = Writer::new();
        w.i32(-1).i32(1).i32(-64).i64(300);
        assert_eq!(w.finish(), vec![1, 2, 127, 0xd8, 0x04]);
    }
}
