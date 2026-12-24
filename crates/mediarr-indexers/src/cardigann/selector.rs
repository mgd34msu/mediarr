//! CSS selectors over [`Dom`], with what definitions use beyond the standard, as the original
//! engine (AngleSharp) reads them: `:contains(text)`, `[attr!=value]`, relative selectors in
//! `:has()` and a selector that starts with a combinator (taken from the element searched in).

use super::dom::{Dom, Kind, NodeId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectorList(Vec<Complex>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Combinator {
    Descendant,
    Child,
    Next,
    Subsequent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Complex {
    /// A combinator before the first compound ties it to the scope element.
    leading: Option<Combinator>,
    /// Compounds left to right; each but the first with the combinator before it.
    parts: Vec<(Combinator, Compound)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Compound {
    tag: Option<String>,
    simple: Vec<Simple>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AttrOp {
    Exists,
    Equals,
    NotEquals,
    Includes,
    Dash,
    Prefix,
    Suffix,
    Substring,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Simple {
    Tag(String),
    Id(String),
    Class(String),
    Attr { name: String, op: AttrOp, value: String, ci: bool },
    Not(SelectorList),
    Has(SelectorList),
    Contains(String),
    Nth { a: i64, b: i64, last: bool, of_type: bool },
    Only { of_type: bool },
    Empty,
    Root,
    Scope,
    Checked,
    Disabled,
    Enabled,
}

/// A selector that could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid selector {selector:?}: {why}")]
pub struct SelectorError {
    pub selector: String,
    pub why: String,
}

struct Parser<'a> {
    s: &'a [char],
    pos: usize,
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.pos).copied()
    }

    fn skip_ws(&mut self) -> bool {
        let start = self.pos;
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
        self.pos > start
    }

    /// What the escape at this place stands for: a character by its hexadecimal number, or the
    /// next character as it is.
    fn escape(&mut self) -> Option<char> {
        self.pos += 1;
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) && self.pos - start < 6 {
            self.pos += 1;
        }
        if self.pos == start {
            let next = self.peek()?;
            self.pos += 1;
            return Some(next);
        }
        let hex: String = self.s[start..self.pos].iter().collect();
        if self.peek() == Some(' ') {
            self.pos += 1;
        }
        u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
    }

    fn ident(&mut self) -> Result<String, String> {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c == '\\' {
                out.extend(self.escape());
            } else if is_ident_char(c) {
                out.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        if out.is_empty() { Err(format!("expected a name at {}", self.pos)) } else { Ok(out) }
    }

    fn string_or_ident(&mut self) -> Result<String, String> {
        match self.peek() {
            Some(q @ ('"' | '\'')) => {
                self.pos += 1;
                let mut out = String::new();
                loop {
                    match self.peek() {
                        None => return Err("unterminated string".into()),
                        Some(c) if c == q => {
                            self.pos += 1;
                            break;
                        }
                        Some('\\') => {
                            self.pos += 1;
                            if let Some(c) = self.peek() {
                                out.push(c);
                                self.pos += 1;
                            }
                        }
                        Some(c) => {
                            out.push(c);
                            self.pos += 1;
                        }
                    }
                }
                Ok(out)
            }
            _ => self.ident(),
        }
    }

    /// The raw text up to the bracket that closes the one just read.
    fn until_close(&mut self) -> Result<String, String> {
        let start = self.pos;
        let mut depth = 1;
        let mut quote: Option<char> = None;
        while let Some(c) = self.peek() {
            self.pos += 1;
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                // An escaped quote opens or closes nothing.
                (_, '\\') => self.pos += 1,
                (Some(_), _) => {}
                (None, '"' | '\'') => quote = Some(c),
                (None, '(') => depth += 1,
                (None, ')') => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(self.s[start..self.pos - 1].iter().collect());
                    }
                }
                _ => {}
            }
        }
        Err("unclosed bracket".into())
    }

    fn list(&mut self, relative: bool) -> Result<SelectorList, String> {
        let mut out = Vec::new();
        loop {
            self.skip_ws();
            out.push(self.complex(relative)?);
            self.skip_ws();
            match self.peek() {
                Some(',') => self.pos += 1,
                None => break,
                Some(c) => return Err(format!("unexpected {c:?} at {}", self.pos)),
            }
        }
        Ok(SelectorList(out))
    }

    fn combinator(&mut self) -> Option<Combinator> {
        let c = match self.peek()? {
            '>' => Combinator::Child,
            '+' => Combinator::Next,
            '~' => Combinator::Subsequent,
            _ => return None,
        };
        self.pos += 1;
        Some(c)
    }

    fn complex(&mut self, _relative: bool) -> Result<Complex, String> {
        self.skip_ws();
        let leading = self.combinator();
        let mut parts = Vec::new();
        let mut next = Combinator::Descendant;
        loop {
            self.skip_ws();
            parts.push((next, self.compound()?));
            let ws = self.skip_ws();
            match self.peek() {
                None | Some(',') => break,
                _ => {}
            }
            next = match self.combinator() {
                Some(c) => c,
                None if ws => Combinator::Descendant,
                None => return Err(format!("unexpected {:?} at {}", self.peek(), self.pos)),
            };
        }
        Ok(Complex { leading, parts })
    }

    fn compound(&mut self) -> Result<Compound, String> {
        let mut compound = Compound::default();
        match self.peek() {
            Some('*') => {
                self.pos += 1;
                // `*|name` and `ns|name` are read as the name.
                if self.peek() == Some('|') {
                    self.pos += 1;
                    compound.tag = Some(self.ident()?);
                }
            }
            Some(c) if is_ident_char(c) || c == '\\' => {
                let mut name = self.ident()?;
                if self.peek() == Some('|') && self.s.get(self.pos + 1) != Some(&'=') {
                    self.pos += 1;
                    let local = self.ident()?;
                    name = format!("{name}:{local}");
                }
                compound.tag = Some(name);
            }
            _ => {}
        }
        loop {
            match self.peek() {
                Some('#') => {
                    self.pos += 1;
                    compound.simple.push(Simple::Id(self.ident()?));
                }
                Some('.') => {
                    self.pos += 1;
                    compound.simple.push(Simple::Class(self.ident()?));
                }
                Some('[') => {
                    self.pos += 1;
                    compound.simple.push(self.attribute()?);
                }
                Some(':') => {
                    self.pos += 1;
                    if self.peek() == Some(':') {
                        return Err("pseudo-elements are not supported".into());
                    }
                    compound.simple.push(self.pseudo()?);
                }
                // A name after other conditions, as in `a:not(.x)a:not(.y)`, is one more
                // condition on the same element for the reader the definitions are written for.
                Some(c) if is_ident_char(c) || c == '\\' => compound.simple.push(Simple::Tag(self.ident()?)),
                _ => break,
            }
        }
        if compound.tag.is_none()
            && compound.simple.is_empty()
            && self.s.get(self.pos.wrapping_sub(1)) != Some(&'*')
        {
            return Err(format!("expected a selector at {}", self.pos));
        }
        Ok(compound)
    }

    fn attribute(&mut self) -> Result<Simple, String> {
        self.skip_ws();
        let mut name = self.ident()?;
        if self.peek() == Some('|') && self.s.get(self.pos + 1) != Some(&'=') {
            self.pos += 1;
            name = format!("{name}:{}", self.ident()?);
        }
        self.skip_ws();
        let op = match self.peek() {
            Some(']') => {
                self.pos += 1;
                return Ok(Simple::Attr { name, op: AttrOp::Exists, value: String::new(), ci: false });
            }
            Some('=') => AttrOp::Equals,
            Some(c) => {
                let op = match c {
                    '!' => AttrOp::NotEquals,
                    '~' => AttrOp::Includes,
                    '|' => AttrOp::Dash,
                    '^' => AttrOp::Prefix,
                    '$' => AttrOp::Suffix,
                    '*' => AttrOp::Substring,
                    _ => return Err(format!("unexpected {c:?} in attribute selector")),
                };
                self.pos += 1;
                if self.peek() != Some('=') {
                    return Err("expected = in attribute selector".into());
                }
                op
            }
            None => return Err("unclosed attribute selector".into()),
        };
        self.pos += 1;
        self.skip_ws();
        let value = match self.peek() {
            Some('"' | '\'') => self.string_or_ident()?,
            _ => {
                let mut v = String::new();
                while let Some(c) = self.peek() {
                    if c == ']' || c.is_whitespace() {
                        break;
                    }
                    v.push(c);
                    self.pos += 1;
                }
                // Some definitions escape the quotes around a value although nothing encloses them.
                match v.strip_prefix("\\\"").and_then(|v| v.strip_suffix("\\\"")) {
                    Some(inner) => inner.to_string(),
                    None => v,
                }
            }
        };
        self.skip_ws();
        let mut ci = false;
        if let Some(flag @ ('i' | 'I' | 's' | 'S')) = self.peek() {
            ci = flag.eq_ignore_ascii_case(&'i');
            self.pos += 1;
            self.skip_ws();
        }
        if self.peek() != Some(']') {
            return Err("unclosed attribute selector".into());
        }
        self.pos += 1;
        Ok(Simple::Attr { name, op, value, ci })
    }

    fn pseudo(&mut self) -> Result<Simple, String> {
        let name = self.ident()?.to_ascii_lowercase();
        let arg = if self.peek() == Some('(') {
            self.pos += 1;
            Some(self.until_close()?)
        } else {
            None
        };
        let sub = |text: &str, relative: bool| -> Result<SelectorList, String> {
            let chars: Vec<char> = text.chars().collect();
            let mut p = Parser { s: &chars, pos: 0 };
            p.list(relative)
        };
        let nth = |arg: &Option<String>| -> Result<(i64, i64), String> {
            parse_nth(arg.as_deref().ok_or("expected an argument")?.trim())
        };
        Ok(match (name.as_str(), &arg) {
            ("not", Some(a)) => Simple::Not(sub(a, false)?),
            ("has", Some(a)) => Simple::Has(sub(a, true)?),
            ("contains", Some(a)) => {
                let a = a.trim();
                let chars: Vec<char> = a.chars().collect();
                let mut p = Parser { s: &chars, pos: 0 };
                let text = if a.starts_with('"') || a.starts_with('\'') {
                    p.string_or_ident()?
                } else {
                    // `\00a0GB` is a size with a no-break space before its unit.
                    let mut text = String::new();
                    while let Some(c) = p.peek() {
                        if c == '\\' {
                            text.extend(p.escape());
                        } else {
                            text.push(c);
                            p.pos += 1;
                        }
                    }
                    text
                };
                Simple::Contains(text)
            }
            ("nth-child", _) => {
                let (a, b) = nth(&arg)?;
                Simple::Nth { a, b, last: false, of_type: false }
            }
            ("nth-last-child", _) => {
                let (a, b) = nth(&arg)?;
                Simple::Nth { a, b, last: true, of_type: false }
            }
            ("nth-of-type", _) => {
                let (a, b) = nth(&arg)?;
                Simple::Nth { a, b, last: false, of_type: true }
            }
            ("nth-last-of-type", _) => {
                let (a, b) = nth(&arg)?;
                Simple::Nth { a, b, last: true, of_type: true }
            }
            ("first-child", None) => Simple::Nth { a: 0, b: 1, last: false, of_type: false },
            ("last-child", None) => Simple::Nth { a: 0, b: 1, last: true, of_type: false },
            ("first-of-type", None) => Simple::Nth { a: 0, b: 1, last: false, of_type: true },
            ("last-of-type", None) => Simple::Nth { a: 0, b: 1, last: true, of_type: true },
            ("only-child", None) => Simple::Only { of_type: false },
            ("only-of-type", None) => Simple::Only { of_type: true },
            ("empty", None) => Simple::Empty,
            ("root", None) => Simple::Root,
            ("scope", None) => Simple::Scope,
            ("checked", None) => Simple::Checked,
            ("disabled", None) => Simple::Disabled,
            ("enabled", None) => Simple::Enabled,
            _ => return Err(format!("unsupported pseudo-class :{name}")),
        })
    }
}

fn parse_nth(arg: &str) -> Result<(i64, i64), String> {
    let s: String = arg.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    match s.as_str() {
        "odd" => return Ok((2, 1)),
        "even" => return Ok((2, 0)),
        _ => {}
    }
    let bad = || format!("invalid :nth argument {arg:?}");
    match s.split_once('n') {
        None => Ok((0, s.parse().map_err(|_| bad())?)),
        Some((a, b)) => {
            let a = match a {
                "" | "+" => 1,
                "-" => -1,
                a => a.parse().map_err(|_| bad())?,
            };
            let b = if b.is_empty() { 0 } else { b.parse().map_err(|_| bad())? };
            Ok((a, b))
        }
    }
}

impl SelectorList {
    pub fn parse(selector: &str) -> Result<Self, SelectorError> {
        let chars: Vec<char> = selector.trim().chars().collect();
        let mut p = Parser { s: &chars, pos: 0 };
        p.list(false).map_err(|why| SelectorError { selector: selector.to_string(), why })
    }
}

struct Ctx<'a> {
    dom: &'a Dom,
    scope: NodeId,
}

impl Ctx<'_> {
    fn names_equal(&self, a: &str, b: &str) -> bool {
        if self.dom.html { a.eq_ignore_ascii_case(b) } else { a == b }
    }

    fn position(&self, el: NodeId, last: bool, of_type: bool) -> (i64, i64) {
        let Some(parent) = self.dom.parent(el) else { return (1, 1) };
        let name = self.dom.name(el).unwrap_or("");
        let siblings: Vec<NodeId> = self
            .dom
            .element_children(parent)
            .filter(|s| !of_type || self.dom.name(*s).is_some_and(|n| self.names_equal(n, name)))
            .collect();
        let at = siblings.iter().position(|s| *s == el).unwrap_or(0) as i64;
        let count = siblings.len() as i64;
        (if last { count - at } else { at + 1 }, count)
    }

    fn simple(&self, el: NodeId, s: &Simple) -> bool {
        let dom = self.dom;
        match s {
            Simple::Tag(tag) => dom.name(el).is_some_and(|n| self.names_equal(n, tag)),
            Simple::Id(id) => dom.attr(el, "id") == Some(id.as_str()),
            Simple::Class(class) => {
                dom.attr(el, "class").is_some_and(|c| c.split_whitespace().any(|x| x == class))
            }
            Simple::Attr { name, op, value, ci } => {
                let actual = dom.attr(el, name);
                let (actual, value) = match actual {
                    Some(a) if *ci => (Some(a.to_lowercase()), value.to_lowercase()),
                    Some(a) => (Some(a.to_string()), value.clone()),
                    None => (None, value.clone()),
                };
                match (op, actual) {
                    (AttrOp::NotEquals, None) => true,
                    (_, None) => false,
                    (AttrOp::Exists, Some(_)) => true,
                    (AttrOp::Equals, Some(a)) => a == value,
                    (AttrOp::NotEquals, Some(a)) => a != value,
                    (AttrOp::Includes, Some(a)) => {
                        !value.is_empty() && a.split_whitespace().any(|x| x == value)
                    }
                    (AttrOp::Dash, Some(a)) => a == value || a.starts_with(&format!("{value}-")),
                    (AttrOp::Prefix, Some(a)) => !value.is_empty() && a.starts_with(&value),
                    (AttrOp::Suffix, Some(a)) => !value.is_empty() && a.ends_with(&value),
                    (AttrOp::Substring, Some(a)) => !value.is_empty() && a.contains(&value),
                }
            }
            Simple::Not(list) => !self.matches_list(el, list),
            Simple::Has(list) => {
                let inner = Ctx { dom, scope: el };
                list.0.iter().any(|complex| {
                    let candidates: Vec<NodeId> = match complex.leading {
                        Some(Combinator::Next | Combinator::Subsequent) => match dom.parent(el) {
                            Some(p) => dom.element_children(p).collect(),
                            None => Vec::new(),
                        },
                        _ => dom.descendants(el),
                    };
                    let relative = Complex {
                        leading: Some(complex.leading.unwrap_or(Combinator::Descendant)),
                        parts: complex.parts.clone(),
                    };
                    candidates.into_iter().any(|c| inner.matches_complex(c, &relative))
                })
            }
            Simple::Contains(text) => dom.text(el).contains(text.as_str()),
            Simple::Nth { a, b, last, of_type } => {
                let (pos, _) = self.position(el, *last, *of_type);
                if *a == 0 {
                    pos == *b
                } else {
                    let n = (pos - b) as f64 / *a as f64;
                    n >= 0.0 && n.fract() == 0.0
                }
            }
            Simple::Only { of_type } => self.position(el, false, *of_type).1 == 1,
            Simple::Empty => dom.children(el).iter().all(|c| match dom.kind(*c) {
                Kind::Element { .. } => false,
                Kind::Text(t) => t.is_empty(),
                _ => true,
            }),
            Simple::Root => dom.parent(el) == Some(dom.root()),
            Simple::Scope => {
                el == self.scope || (self.scope == dom.root() && dom.parent(el) == Some(dom.root()))
            }
            Simple::Checked => {
                let name = dom.name(el).unwrap_or("");
                (name.eq_ignore_ascii_case("input") && dom.attr(el, "checked").is_some())
                    || (name.eq_ignore_ascii_case("option") && dom.attr(el, "selected").is_some())
            }
            Simple::Disabled => dom.attr(el, "disabled").is_some(),
            Simple::Enabled => dom.attr(el, "disabled").is_none(),
        }
    }

    fn compound(&self, el: NodeId, c: &Compound) -> bool {
        if !self.dom.is_element(el) {
            return false;
        }
        if let Some(tag) = &c.tag {
            let name = self.dom.name(el).unwrap_or("");
            if !self.names_equal(name, tag)
                && !(name.rsplit(':').next().is_some_and(|local| self.names_equal(local, tag)))
            {
                return false;
            }
        }
        c.simple.iter().all(|s| self.simple(el, s))
    }

    /// Whether `el` matches parts `..=i` of a complex selector.
    fn matches_from(&self, el: NodeId, complex: &Complex, i: usize) -> bool {
        let (_, compound) = &complex.parts[i];
        if !self.compound(el, compound) {
            return false;
        }
        let combinator = if i == 0 {
            match complex.leading {
                None => return true,
                Some(c) => c,
            }
        } else {
            complex.parts[i].0
        };
        let next = |n: NodeId| -> bool {
            if i == 0 { n == self.scope } else { self.matches_from(n, complex, i - 1) }
        };
        let dom = self.dom;
        match combinator {
            Combinator::Child => dom.parent(el).is_some_and(next),
            Combinator::Descendant => {
                let mut p = dom.parent(el);
                while let Some(n) = p {
                    if next(n) {
                        return true;
                    }
                    p = dom.parent(n);
                }
                false
            }
            Combinator::Next => dom.previous_element_sibling(el).is_some_and(next),
            Combinator::Subsequent => {
                let mut p = dom.previous_element_sibling(el);
                while let Some(n) = p {
                    if next(n) {
                        return true;
                    }
                    p = dom.previous_element_sibling(n);
                }
                false
            }
        }
    }

    fn matches_complex(&self, el: NodeId, complex: &Complex) -> bool {
        !complex.parts.is_empty() && self.matches_from(el, complex, complex.parts.len() - 1)
    }

    fn matches_list(&self, el: NodeId, list: &SelectorList) -> bool {
        list.0.iter().any(|c| self.matches_complex(el, c))
    }
}

/// Whether the element itself matches.
pub fn matches(dom: &Dom, el: NodeId, list: &SelectorList) -> bool {
    Ctx { dom, scope: el }.matches_list(el, list)
}

/// Every element below `scope` that matches, in document order.
pub fn select_all(dom: &Dom, scope: NodeId, list: &SelectorList) -> Vec<NodeId> {
    let ctx = Ctx { dom, scope };
    dom.descendants(scope).into_iter().filter(|el| ctx.matches_list(*el, list)).collect()
}

/// The first element below `scope` that matches.
pub fn select_first(dom: &Dom, scope: NodeId, list: &SelectorList) -> Option<NodeId> {
    let ctx = Ctx { dom, scope };
    dom.descendants(scope).into_iter().find(|el| ctx.matches_list(*el, list))
}

/// `querySelector` as the engine does it: a selector that starts with `:root` is searched from
/// the top of the document.
pub fn query(dom: &Dom, scope: NodeId, selector: &str) -> Result<Option<NodeId>, SelectorError> {
    let (scope, selector) = match selector.strip_prefix(":root") {
        Some(rest) => {
            let mut top = scope;
            while let Some(p) = dom.parent_element(top) {
                top = p;
            }
            if rest.trim().is_empty() {
                return Ok(Some(top));
            }
            (top, rest)
        }
        None => (scope, selector),
    };
    Ok(select_first(dom, scope, &SelectorList::parse(selector)?))
}

pub fn query_all(dom: &Dom, scope: NodeId, selector: &str) -> Result<Vec<NodeId>, SelectorError> {
    Ok(select_all(dom, scope, &SelectorList::parse(selector)?))
}

pub fn is_match(dom: &Dom, el: NodeId, selector: &str) -> Result<bool, SelectorError> {
    Ok(matches(dom, el, &SelectorList::parse(selector)?))
}
