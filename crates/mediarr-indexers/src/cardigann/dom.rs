//! A small document tree for indexer pages: HTML read by html5ever (through scraper), XML by
//! roxmltree. Definitions remove nodes and merge rows, so the tree can be changed.

use std::fmt::Write as _;

pub type NodeId = usize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Document,
    Element { name: String, attrs: Vec<(String, String)> },
    Text(String),
    Other,
}

#[derive(Debug, Clone)]
struct Node {
    kind: Kind,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

/// A document. Node 0 is the document itself.
#[derive(Debug, Clone)]
pub struct Dom {
    nodes: Vec<Node>,
    /// Element names compare without regard to case (HTML) or exactly (XML).
    pub html: bool,
}

impl Dom {
    fn empty(html: bool) -> Self {
        Self { nodes: vec![Node { kind: Kind::Document, parent: None, children: Vec::new() }], html }
    }

    fn add(&mut self, parent: NodeId, kind: Kind) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node { kind, parent: Some(parent), children: Vec::new() });
        self.nodes[parent].children.push(id);
        id
    }

    /// Reads an HTML page the way browsers do.
    pub fn parse_html(text: &str) -> Self {
        let parsed = scraper::Html::parse_document(text);
        let mut dom = Self::empty(true);
        let mut stack = vec![(parsed.tree.root(), 0usize)];
        while let Some((node, into)) = stack.pop() {
            for child in node.children() {
                let kind = match child.value() {
                    scraper::Node::Element(e) => Kind::Element {
                        name: e.name().to_ascii_lowercase(),
                        attrs: e.attrs().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
                    },
                    scraper::Node::Text(t) => Kind::Text(t.to_string()),
                    _ => Kind::Other,
                };
                let is_element = matches!(kind, Kind::Element { .. });
                let id = dom.add(into, kind);
                if is_element {
                    stack.push((child, id));
                }
            }
        }
        dom
    }

    /// Reads an XML document; one that is not well formed is read as HTML instead, which
    /// keeps whatever structure it has, as lenient parsers do. So is one that declares
    /// entities, which the HTML reader leaves as they are written.
    pub fn parse_xml(text: &str) -> Self {
        let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        let parsed = (!declares_entities(text))
            .then(|| roxmltree::Document::parse_with_options(text, options).ok())
            .flatten();
        let Some(doc) = parsed else {
            let mut dom = Self::parse_html(text);
            dom.html = false;
            return dom;
        };
        let mut dom = Self::empty(false);
        let mut stack = vec![(doc.root(), 0usize)];
        while let Some((node, into)) = stack.pop() {
            for child in node.children() {
                let kind = if child.is_element() {
                    let tag = child.tag_name();
                    let name = match child.lookup_prefix(tag.namespace().unwrap_or("")) {
                        Some(prefix) if !prefix.is_empty() => format!("{prefix}:{}", tag.name()),
                        _ => tag.name().to_string(),
                    };
                    let attrs = child
                        .attributes()
                        .map(|a| {
                            let name = match a.namespace().and_then(|ns| child.lookup_prefix(ns)) {
                                Some(prefix) if !prefix.is_empty() => format!("{prefix}:{}", a.name()),
                                _ => a.name().to_string(),
                            };
                            (name, a.value().to_string())
                        })
                        .collect();
                    Kind::Element { name, attrs }
                } else if child.is_text() {
                    Kind::Text(child.text().unwrap_or("").to_string())
                } else {
                    Kind::Other
                };
                let is_element = matches!(kind, Kind::Element { .. });
                let id = dom.add(into, kind);
                if is_element {
                    stack.push((child, id));
                }
            }
        }
        dom
    }

    pub fn root(&self) -> NodeId {
        0
    }

    /// The first element of the document (`<html>`).
    pub fn document_element(&self) -> Option<NodeId> {
        self.nodes[0].children.iter().copied().find(|c| self.is_element(*c))
    }

    pub fn kind(&self, id: NodeId) -> &Kind {
        &self.nodes[id].kind
    }

    pub fn is_element(&self, id: NodeId) -> bool {
        matches!(self.nodes[id].kind, Kind::Element { .. })
    }

    pub fn name(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].kind {
            Kind::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    pub fn attr(&self, id: NodeId, attr: &str) -> Option<&str> {
        match &self.nodes[id].kind {
            Kind::Element { attrs, .. } => {
                let found = if self.html {
                    attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(attr))
                } else {
                    attrs.iter().find(|(k, _)| k == attr)
                };
                found.map(|(_, v)| v.as_str())
            }
            _ => None,
        }
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    pub fn parent_element(&self, id: NodeId) -> Option<NodeId> {
        self.parent(id).filter(|p| self.is_element(*p))
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    pub fn element_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes[id].children.iter().copied().filter(|c| self.is_element(*c))
    }

    pub fn previous_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.parent(id)?;
        let siblings = &self.nodes[parent].children;
        let at = siblings.iter().position(|c| *c == id)?;
        siblings[..at].iter().rev().copied().find(|c| self.is_element(*c))
    }

    /// Every element below `id`, in document order.
    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack: Vec<NodeId> = self.nodes[id].children.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            if self.is_element(n) {
                out.push(n);
                stack.extend(self.nodes[n].children.iter().rev().copied());
            }
        }
        out
    }

    /// The text of a node and everything below it.
    pub fn text(&self, id: NodeId) -> String {
        let mut out = String::new();
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            match &self.nodes[n].kind {
                Kind::Text(t) => out.push_str(t),
                Kind::Element { .. } | Kind::Document => {
                    stack.extend(self.nodes[n].children.iter().rev().copied())
                }
                Kind::Other => {}
            }
        }
        out
    }

    /// Takes a node out of the tree.
    pub fn remove(&mut self, id: NodeId) {
        if let Some(parent) = self.nodes[id].parent.take() {
            self.nodes[parent].children.retain(|c| *c != id);
        }
    }

    /// Moves the children of `from` to the end of `to`.
    pub fn move_children(&mut self, from: NodeId, to: NodeId) {
        if from == to {
            return;
        }
        let moved = std::mem::take(&mut self.nodes[from].children);
        for child in &moved {
            self.nodes[*child].parent = Some(to);
        }
        self.nodes[to].children.extend(moved);
    }

    /// The element written out again, for messages.
    pub fn outer_html(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.write(id, &mut out);
        out
    }

    fn write(&self, id: NodeId, out: &mut String) {
        // A stack of its own, not a call for every child: how deep a page nests its tags is up
        // to the site. A node comes back once its children are written, to be closed.
        let mut stack = vec![(id, false)];
        while let Some((id, close)) = stack.pop() {
            match &self.nodes[id].kind {
                Kind::Text(t) => out.push_str(&escape(t)),
                Kind::Other => {}
                Kind::Document => stack.extend(self.nodes[id].children.iter().rev().map(|c| (*c, false))),
                Kind::Element { name, .. } if close => {
                    let _ = write!(out, "</{name}>");
                }
                Kind::Element { name, attrs } => {
                    let _ = write!(out, "<{name}");
                    for (k, v) in attrs {
                        let _ = write!(out, " {k}=\"{}\"", escape(v).replace('"', "&quot;"));
                    }
                    out.push('>');
                    stack.push((id, true));
                    stack.extend(self.nodes[id].children.iter().rev().map(|c| (*c, false)));
                }
            }
        }
    }
}

/// Whether an XML document declares entities of its own. Every use of one is written out in
/// full, so a small answer can grow to gigabytes; no feed needs them.
pub(crate) fn declares_entities(xml: &str) -> bool {
    xml.contains("<!ENTITY")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
