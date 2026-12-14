//! A small XML tree written the way the upstream applications' XML writer writes it: two
//! spaces of indent, text kept on the line of its element, and an element without content
//! written as `<name />`.

/// One element.
#[derive(Debug, Clone, PartialEq)]
pub struct El {
    name: String,
    attrs: Vec<(String, String)>,
    text: Option<String>,
    children: Vec<El>,
}

fn escape(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' => {}
            c => out.push(c),
        }
    }
    out
}

impl El {
    /// An element with no content.
    pub fn new(name: &str) -> Self {
        Self { name: name.into(), attrs: Vec::new(), text: None, children: Vec::new() }
    }

    /// An element holding `value` as its text.
    pub fn text(name: &str, value: impl ToString) -> Self {
        Self { text: Some(value.to_string()), ..Self::new(name) }
    }

    /// An element holding the text when there is one, and no content when there is not.
    pub fn maybe(name: &str, value: Option<impl ToString>) -> Self {
        match value {
            Some(value) => Self::text(name, value),
            None => Self::new(name),
        }
    }

    pub fn attr(mut self, name: &str, value: impl ToString) -> Self {
        self.attrs.push((name.into(), value.to_string()));
        self
    }

    pub fn set_attr(&mut self, name: &str, value: impl ToString) {
        self.attrs.retain(|(n, _)| n != name);
        self.attrs.push((name.into(), value.to_string()));
    }

    pub fn push(&mut self, child: El) {
        self.children.push(child);
    }

    pub fn with(mut self, child: El) -> Self {
        self.children.push(child);
        self
    }

    fn write(&self, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        out.push_str(&pad);
        out.push('<');
        out.push_str(&self.name);
        for (name, value) in &self.attrs {
            out.push(' ');
            out.push_str(name);
            out.push_str("=\"");
            out.push_str(&escape(value, true));
            out.push('"');
        }
        if !self.children.is_empty() {
            out.push_str(">\n");
            for child in &self.children {
                child.write(depth + 1, out);
            }
            out.push_str(&pad);
        } else {
            match self.text.as_deref().filter(|text| !text.is_empty()) {
                Some(text) => {
                    out.push('>');
                    out.push_str(&escape(text, false));
                }
                None => {
                    out.push_str(" />\n");
                    return;
                }
            }
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push_str(">\n");
    }

    /// The element as text, without a declaration and without a line break at the end.
    pub fn render(&self) -> String {
        let mut out = String::new();
        self.write(0, &mut out);
        out.truncate(out.trim_end_matches('\n').len());
        out
    }

    /// The element as a document with an XML declaration.
    pub fn document(&self) -> String {
        format!("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n{}", self.render())
    }
}
