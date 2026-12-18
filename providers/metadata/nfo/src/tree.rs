//! An NFO document as a tree that writes back what it read: elements, text, and the declaration,
//! comments and other nodes as they were, so an edit changes only the elements it touches.

use quick_xml::escape::{partial_escape, resolve_predefined_entity};
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer, XmlVersion};

/// A node under an element.
#[derive(Debug, Clone)]
pub(crate) enum Node {
    Element(Element),
    Text(String),
    /// A comment, CDATA section or processing instruction, kept as read.
    Other(Event<'static>),
}

/// An element: its name, attributes (unescaped), and children.
#[derive(Debug, Clone, Default)]
pub(crate) struct Element {
    pub(crate) name: String,
    pub(crate) attrs: Vec<(String, String)>,
    pub(crate) children: Vec<Node>,
    /// Written `<name/>`: kept so while it stays empty.
    empty: bool,
    /// How to indent children added to an element that has none to copy it from.
    hint: Option<String>,
}

/// A whole document: what comes before the root (declaration, comments, the whitespace between
/// them), the root, and after, each kept as read.
#[derive(Debug, Clone)]
pub(crate) struct Document {
    pub(crate) before: Vec<Event<'static>>,
    pub(crate) root: Element,
    pub(crate) after: Vec<Event<'static>>,
}

impl Element {
    pub(crate) fn new(name: &str) -> Element {
        Element {
            name: name.to_string(),
            ..Element::default()
        }
    }

    /// The element's own text, trimmed.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        for node in &self.children {
            match node {
                Node::Text(t) => text.push_str(t),
                Node::Other(Event::CData(c)) => text.push_str(c),
                _ => {}
            }
        }
        text.trim().to_string()
    }

    pub(crate) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub(crate) fn set_attr(&mut self, name: &str, value: &str) {
        match self.attrs.iter_mut().find(|(k, _)| k == name) {
            Some((_, v)) => *v = value.to_string(),
            None => self.attrs.push((name.to_string(), value.to_string())),
        }
    }

    pub(crate) fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    pub(crate) fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.elements().filter(move |e| e.name == name)
    }

    pub(crate) fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }

    /// An empty root element whose children will be indented by four spaces.
    pub(crate) fn root(name: &str) -> Element {
        Element {
            name: name.to_string(),
            children: vec![Node::Text("\n".to_string())],
            hint: Some("\n    ".to_string()),
            ..Element::default()
        }
    }

    /// The trimmed text of the first child named `name`, when it has any.
    pub(crate) fn child_text(&self, name: &str) -> Option<String> {
        self.child(name)
            .map(Element::text)
            .filter(|t| !t.is_empty())
    }

    /// Replaces the element's children with one text.
    pub(crate) fn set_text(&mut self, text: &str) {
        self.children = vec![Node::Text(text.to_string())];
        self.empty = false;
    }

    /// The text element `<name>text</name>`.
    pub(crate) fn with_text(name: &str, text: &str) -> Element {
        let mut e = Element::new(name);
        e.set_text(text);
        e
    }

    /// The whitespace this element indents its children with, when it does.
    fn indent(&self) -> Option<String> {
        self.children
            .windows(2)
            .find_map(|pair| match pair {
                [Node::Text(t), Node::Element(_)] if t.trim().is_empty() => Some(t.clone()),
                _ => None,
            })
            .or_else(|| self.hint.clone())
    }

    /// Replaces every child for which `same` holds by `new`, where the first of them stood, or at
    /// the end, indented as its siblings are. An empty `new` removes them.
    pub(crate) fn replace(&mut self, same: impl Fn(&Element) -> bool, new: Vec<Element>) {
        let indent = self.indent();
        let blank = |n: Option<&Node>| matches!(n, Some(Node::Text(t)) if t.trim().is_empty());
        let mut kept: Vec<Node> = Vec::with_capacity(self.children.len() + new.len() * 2);
        let mut at = None;
        for node in core::mem::take(&mut self.children) {
            match node {
                Node::Element(e) if same(&e) => {
                    if at.is_none() {
                        at = Some(kept.len());
                    } else if blank(kept.last()) {
                        // The whitespace that indented a later one goes with it.
                        kept.pop();
                    }
                }
                other => kept.push(other),
            }
        }
        let appending = at.is_none();
        let mut at = at.unwrap_or_else(|| {
            // At the end, before the whitespace that indents the closing tag.
            if blank(kept.last()) {
                kept.len() - 1
            } else {
                kept.len()
            }
        });
        if new.is_empty() {
            if !appending && at > 0 && blank(kept.get(at - 1)) {
                kept.remove(at - 1);
            }
            self.children = kept;
            return;
        }
        let mut insert = Vec::with_capacity(new.len() * 2);
        for (i, element) in new.into_iter().enumerate() {
            if let Some(indent) = indent.as_ref().filter(|_| i > 0 || appending) {
                insert.push(Node::Text(indent.clone()));
            }
            insert.push(Node::Element(element));
        }
        if at > kept.len() {
            at = kept.len();
        }
        kept.splice(at..at, insert);
        self.empty = false;
        self.children = kept;
    }
}

fn start_of(e: &BytesStart<'_>) -> Result<Element, String> {
    let mut element = Element::new(e.name().as_ref());
    for attr in e.attributes() {
        let attr = attr.map_err(|err| err.to_string())?;
        let value = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|err| err.to_string())?;
        element
            .attrs
            .push((attr.key.as_ref().to_string(), value.into_owned()));
    }
    Ok(element)
}

fn push_text(children: &mut Vec<Node>, text: &str) {
    if let Some(Node::Text(last)) = children.last_mut() {
        last.push_str(text);
    } else {
        children.push(Node::Text(text.to_string()));
    }
}

/// Reads a document. Anything but one well-formed root element is an error.
pub(crate) fn parse(text: &str) -> Result<Document, String> {
    let mut reader = Reader::from_str(text);
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let mut stack: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;
    loop {
        let event = reader.read_event().map_err(|e| e.to_string())?;
        match event {
            Event::Eof => break,
            Event::Start(e) => {
                if root.is_some() && stack.is_empty() {
                    return Err("more than one root element".to_string());
                }
                stack.push(start_of(&e)?);
            }
            Event::Empty(e) => {
                let mut element = start_of(&e)?;
                element.empty = true;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(Node::Element(element)),
                    None if root.is_none() => root = Some(element),
                    None => return Err("more than one root element".to_string()),
                }
            }
            Event::End(_) => {
                let element = stack.pop().ok_or("a closing tag without its opening")?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(Node::Element(element)),
                    None => root = Some(element),
                }
            }
            Event::Text(t) => match stack.last_mut() {
                Some(parent) => push_text(&mut parent.children, &t.xml10_content()),
                None if t.trim().is_empty() => {
                    let kept = Event::Text(t).into_owned();
                    if root.is_none() {
                        before.push(kept)
                    } else {
                        after.push(kept)
                    }
                }
                None => return Err("text outside the root element".to_string()),
            },
            Event::GeneralRef(r) => {
                let resolved = if r.is_char_ref() {
                    r.resolve_char_ref()
                        .map_err(|e| e.to_string())?
                        .map(String::from)
                } else {
                    resolve_predefined_entity(&r).map(String::from)
                };
                let text = resolved.ok_or_else(|| format!("an unknown entity &{};", &*r))?;
                match stack.last_mut() {
                    Some(parent) => push_text(&mut parent.children, &text),
                    None => return Err("text outside the root element".to_string()),
                }
            }
            other => {
                let other = other.into_owned();
                match stack.last_mut() {
                    Some(parent) => parent.children.push(Node::Other(other)),
                    None if root.is_none() => before.push(other),
                    None => after.push(other),
                }
            }
        }
    }
    if !stack.is_empty() {
        return Err("an element is not closed".to_string());
    }
    let root = root.ok_or("no root element")?;
    Ok(Document {
        before,
        root,
        after,
    })
}

fn write_element(w: &mut Writer<Vec<u8>>, e: &Element) -> std::io::Result<()> {
    let mut start = BytesStart::new(e.name.as_str());
    for (k, v) in &e.attrs {
        start.push_attribute((k.as_str(), v.as_str()));
    }
    if e.empty && e.children.is_empty() {
        return w.write_event(Event::Empty(start));
    }
    w.write_event(Event::Start(start))?;
    for node in &e.children {
        match node {
            Node::Element(child) => write_element(w, child)?,
            // Only `&`, `<` and `>`: quotes stay as they were written.
            Node::Text(t) => w.write_event(Event::Text(BytesText::from_escaped(
                partial_escape(t.as_str()),
            )))?,
            Node::Other(other) => w.write_event(other.borrow())?,
        }
    }
    w.write_event(Event::End(BytesEnd::new(e.name.as_str())))
}

/// The document as bytes, ending in a new line.
pub(crate) fn write(doc: &Document) -> Vec<u8> {
    let mut w = Writer::new(Vec::new());
    let mut emit = || -> std::io::Result<()> {
        for event in &doc.before {
            w.write_event(event.borrow())?;
        }
        write_element(&mut w, &doc.root)?;
        for event in &doc.after {
            w.write_event(event.borrow())?;
        }
        Ok(())
    };
    // Writing to a Vec cannot fail.
    let _ = emit();
    let mut bytes = w.into_inner();
    if bytes.last() != Some(&b'\n') {
        bytes.push(b'\n');
    }
    bytes
}
