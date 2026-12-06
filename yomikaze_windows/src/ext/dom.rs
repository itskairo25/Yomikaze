// a small html tree sources can query and change. it's parsed by html5ever and behaves like jsoup
// (what sources are written against): text() collapses whitespace, abs: attributes resolve
// against the page address, script contents are data and not text

use scraper::Html;

pub type Id = usize;

#[derive(Clone, Debug)]
pub enum Kind {
    Document,
    Element { name: String, attrs: Vec<(String, String)> },
    Text(String),
    // the contents of script and style
    Data(String),
    Comment(String),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub parent: Option<Id>,
    pub children: Vec<Id>,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub struct Dom {
    pub nodes: Vec<Node>,
    pub base: String,
}

const BLOCKS: [&str; 44] = [
    "address", "article", "aside", "blockquote", "body", "dd", "details", "div", "dl", "dt", "fieldset",
    "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "head", "header", "hgroup",
    "hr", "html", "li", "main", "nav", "ol", "p", "pre", "section", "summary", "table", "tbody", "td", "tfoot",
    "th", "thead", "title", "tr", "ul", "option",
];
const VOID: [&str; 14] =
    ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

pub const ROOT: Id = 0;

impl Dom {
    pub fn parse(html: &str, base: &str) -> Self {
        let parsed = Html::parse_document(html);
        let mut dom = Dom { nodes: vec![Node { parent: None, children: Vec::new(), kind: Kind::Document }], base: base.to_string() };
        for child in parsed.tree.root().children() {
            dom.copy(child, ROOT);
        }
        dom
    }

    // like jsoup's body fragment: the nodes end up in the body of an otherwise empty page
    pub fn parse_fragment(html: &str, base: &str) -> Self {
        let parsed = Html::parse_fragment(html);
        let mut dom = Dom { nodes: vec![Node { parent: None, children: Vec::new(), kind: Kind::Document }], base: base.to_string() };
        let root = dom.add(ROOT, Kind::Element { name: "html".into(), attrs: Vec::new() });
        dom.add(root, Kind::Element { name: "head".into(), attrs: Vec::new() });
        let body = dom.add(root, Kind::Element { name: "body".into(), attrs: Vec::new() });
        for child in parsed.tree.root().children() {
            // the fragment parser wraps everything in an html element of its own
            if let scraper::Node::Element(element) = child.value() {
                if element.name() == "html" {
                    for inner in child.children() {
                        dom.copy(inner, body);
                    }
                    continue;
                }
            }
            dom.copy(child, body);
        }
        dom
    }

    fn add(&mut self, parent: Id, kind: Kind) -> Id {
        let id = self.nodes.len();
        self.nodes.push(Node { parent: Some(parent), children: Vec::new(), kind });
        self.nodes[parent].children.push(id);
        id
    }

    fn copy(&mut self, node: ego_tree::NodeRef<scraper::Node>, parent: Id) {
        let kind = match node.value() {
            scraper::Node::Element(element) => Kind::Element {
                name: element.name().to_ascii_lowercase(),
                attrs: element.attrs().map(|(k, v)| (k.to_ascii_lowercase(), v.to_string())).collect(),
            },
            scraper::Node::Text(text) => {
                let raw = text.text.to_string();
                if matches!(self.name(parent), Some("script" | "style")) { Kind::Data(raw) } else { Kind::Text(raw) }
            }
            scraper::Node::Comment(comment) => Kind::Comment(comment.comment.to_string()),
            _ => return,
        };
        let id = self.add(parent, kind);
        for child in node.children() {
            self.copy(child, id);
        }
    }

    // reading

    pub fn name(&self, id: Id) -> Option<&str> {
        match &self.nodes.get(id)?.kind {
            Kind::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    pub fn is_element(&self, id: Id) -> bool {
        matches!(self.nodes.get(id).map(|n| &n.kind), Some(Kind::Element { .. }))
    }

    pub fn attr_raw(&self, id: Id, key: &str) -> Option<&str> {
        match &self.nodes.get(id)?.kind {
            Kind::Element { attrs, .. } => attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    // abs:href gives the link as a full address
    pub fn attr(&self, id: Id, key: &str) -> Option<String> {
        if let Some(key) = key.strip_prefix("abs:") {
            let value = self.attr_raw(id, key)?;
            return self.absolute(value);
        }
        self.attr_raw(id, key).map(str::to_string)
    }

    pub fn absolute(&self, value: &str) -> Option<String> {
        let value = value.trim();
        if let Ok(url) = url::Url::parse(value) {
            return Some(url.to_string());
        }
        let base = url::Url::parse(&self.base).ok()?;
        base.join(value).ok().map(|u| u.to_string())
    }

    pub fn has_attr(&self, id: Id, key: &str) -> bool {
        if let Some(key) = key.strip_prefix("abs:") {
            return self.attr(id, &format!("abs:{key}")).is_some_and(|v| !v.is_empty());
        }
        self.attr_raw(id, key).is_some()
    }

    pub fn classes(&self, id: Id) -> impl Iterator<Item = &str> {
        self.attr_raw(id, "class").unwrap_or("").split_ascii_whitespace()
    }

    pub fn has_class(&self, id: Id, class: &str) -> bool {
        self.classes(id).any(|c| c.eq_ignore_ascii_case(class))
    }

    pub fn parent(&self, id: Id) -> Option<Id> {
        self.nodes.get(id)?.parent
    }

    pub fn element_children(&self, id: Id) -> Vec<Id> {
        self.nodes.get(id).map(|n| n.children.iter().copied().filter(|&c| self.is_element(c)).collect()).unwrap_or_default()
    }

    // the element's place among its parent's elements, from 0
    pub fn element_index(&self, id: Id) -> usize {
        self.parent(id).map(|p| self.element_children(p).iter().position(|&c| c == id).unwrap_or(0)).unwrap_or(0)
    }

    pub fn element_siblings(&self, id: Id) -> Vec<Id> {
        self.parent(id).map(|p| self.element_children(p).into_iter().filter(|&c| c != id).collect()).unwrap_or_default()
    }

    // elements step over text, other nodes don't
    pub fn next(&self, id: Id) -> Option<Id> {
        let parent = self.parent(id)?;
        let siblings = &self.nodes[parent].children;
        let at = siblings.iter().position(|&c| c == id)?;
        if self.is_element(id) {
            siblings[at + 1..].iter().copied().find(|&c| self.is_element(c))
        } else {
            siblings.get(at + 1).copied()
        }
    }

    pub fn previous(&self, id: Id) -> Option<Id> {
        let parent = self.parent(id)?;
        let siblings = &self.nodes[parent].children;
        let at = siblings.iter().position(|&c| c == id)?;
        if self.is_element(id) {
            siblings[..at].iter().rev().copied().find(|&c| self.is_element(c))
        } else if at > 0 {
            Some(siblings[at - 1])
        } else {
            None
        }
    }

    // every node under id in document order, id itself first
    pub fn descendants(&self, id: Id) -> Vec<Id> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            out.push(node);
            if let Some(n) = self.nodes.get(node) {
                stack.extend(n.children.iter().rev());
            }
        }
        out
    }

    // jsoup's text(): whitespace collapsed, a space for line breaks and around blocks, trimmed
    pub fn text(&self, id: Id) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out, true);
        out.trim().to_string()
    }

    pub fn untrimmed_text(&self, id: Id) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out, false);
        out
    }

    fn collect_text(&self, id: Id, out: &mut String, normalise: bool) {
        let Some(node) = self.nodes.get(id) else { return };
        match &node.kind {
            Kind::Text(text) => {
                if normalise {
                    append_normalised(out, text);
                } else {
                    out.push_str(text);
                }
            }
            Kind::Element { name, .. } => {
                let block = BLOCKS.contains(&name.as_str());
                if (name == "br" || block) && !out.is_empty() && !ends_with_space(out) {
                    out.push(' ');
                }
                for &child in &node.children {
                    self.collect_text(child, out, normalise);
                }
                if block && !out.is_empty() && !ends_with_space(out) && self.next(id).is_some_and(|n| matches!(self.nodes[n].kind, Kind::Text(_))) {
                    out.push(' ');
                }
            }
            Kind::Document => {
                for &child in &node.children {
                    self.collect_text(child, out, normalise);
                }
            }
            _ => {}
        }
    }

    pub fn own_text(&self, id: Id) -> String {
        let mut out = String::new();
        if let Some(node) = self.nodes.get(id) {
            for &child in &node.children {
                match &self.nodes[child].kind {
                    Kind::Text(text) => append_normalised(&mut out, text),
                    Kind::Element { name, .. } if name == "br" && !ends_with_space(&out) => out.push(' '),
                    _ => {}
                }
            }
        }
        out.trim().to_string()
    }

    // script and style contents, and comments
    pub fn data(&self, id: Id) -> String {
        let Some(node) = self.nodes.get(id) else { return String::new() };
        match &node.kind {
            Kind::Data(data) | Kind::Comment(data) => data.clone(),
            Kind::Element { .. } | Kind::Document => {
                let mut out = String::new();
                for &child in &node.children {
                    match &self.nodes[child].kind {
                        Kind::Data(data) | Kind::Comment(data) => out.push_str(data),
                        Kind::Element { .. } => out.push_str(&self.data(child)),
                        _ => {}
                    }
                }
                out
            }
            Kind::Text(_) => String::new(),
        }
    }

    pub fn inner_html(&self, id: Id) -> String {
        let mut out = String::new();
        if let Some(node) = self.nodes.get(id) {
            for &child in &node.children {
                self.serialise(child, &mut out);
            }
        }
        out
    }

    pub fn outer_html(&self, id: Id) -> String {
        let mut out = String::new();
        self.serialise(id, &mut out);
        out
    }

    fn serialise(&self, id: Id, out: &mut String) {
        let Some(node) = self.nodes.get(id) else { return };
        match &node.kind {
            Kind::Document => {
                for &child in &node.children {
                    self.serialise(child, out);
                }
            }
            Kind::Text(text) => out.push_str(&escape(text, false)),
            Kind::Data(data) => out.push_str(data),
            Kind::Comment(text) => {
                out.push_str("<!--");
                out.push_str(text);
                out.push_str("-->");
            }
            Kind::Element { name, attrs } => {
                out.push('<');
                out.push_str(name);
                for (key, value) in attrs {
                    out.push(' ');
                    out.push_str(key);
                    out.push_str("=\"");
                    out.push_str(&escape(value, true));
                    out.push('"');
                }
                out.push('>');
                if VOID.contains(&name.as_str()) {
                    return;
                }
                for &child in &node.children {
                    self.serialise(child, out);
                }
                out.push_str("</");
                out.push_str(name);
                out.push('>');
            }
        }
    }

    // changing

    pub fn remove(&mut self, id: Id) {
        if let Some(parent) = self.parent(id) {
            self.nodes[parent].children.retain(|&c| c != id);
            self.nodes[id].parent = None;
        }
    }

    pub fn set_text(&mut self, id: Id, text: &str) {
        let children = std::mem::take(&mut self.nodes[id].children);
        for child in children {
            self.nodes[child].parent = None;
        }
        if !text.is_empty() {
            self.add(id, Kind::Text(text.to_string()));
        }
    }
}

fn ends_with_space(text: &str) -> bool {
    text.ends_with(' ')
}

fn append_normalised(out: &mut String, text: &str) {
    for c in text.chars() {
        if c.is_whitespace() && c != '\u{a0}' {
            if !out.is_empty() && !ends_with_space(out) {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
}

pub fn escape(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' if !attribute => out.push_str("&lt;"),
            '>' if !attribute => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
    out
}

pub fn unescape(text: &str) -> String {
    let dom = Dom::parse_fragment(text, "");
    let body = dom.element_children(dom.element_children(ROOT)[0])[1];
    dom.untrimmed_text(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_like_jsoup() {
        let dom = Dom::parse("<div id=a>  Hello <b>big</b>\n world<br>again<p>para</p><script>var x = 1;</script></div>", "https://x.com/a/");
        let div = dom.descendants(ROOT).into_iter().find(|&n| dom.attr_raw(n, "id") == Some("a")).unwrap();
        assert_eq!(dom.text(div), "Hello big world again para");
        assert_eq!(dom.own_text(div), "Hello world again");
        assert_eq!(dom.data(div), "var x = 1;");
    }

    #[test]
    fn abs_attributes_resolve() {
        let dom = Dom::parse("<a href='../b/c?d=1'>x</a>", "https://x.com/a/page");
        let a = dom.descendants(ROOT).into_iter().find(|&n| dom.name(n) == Some("a")).unwrap();
        assert_eq!(dom.attr(a, "abs:href").as_deref(), Some("https://x.com/b/c?d=1"));
        assert_eq!(dom.outer_html(a), "<a href=\"../b/c?d=1\">x</a>");
    }

    #[test]
    fn entities_unescape() {
        assert_eq!(unescape("Tom &amp; Jerry &#39;s"), "Tom & Jerry 's");
    }
}
