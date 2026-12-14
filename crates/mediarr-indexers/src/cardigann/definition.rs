//! Cardigann definitions: the YAML read into types, checked against the definition schema
//! (the keys and values `schema.json` allows), and completed the way the original reader
//! completes them (default settings, encoding, login method and search paths).

use super::yaml::Node;

/// A list of name and value pairs in the order the definition gives them.
pub type Pairs<T> = Vec<(String, T)>;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Definition {
    pub id: String,
    pub replaces: Vec<String>,
    pub name: String,
    pub description: String,
    /// `public`, `semi-private` or `private`.
    pub kind: String,
    pub language: String,
    pub encoding: String,
    pub request_delay: Option<f64>,
    pub links: Vec<String>,
    pub legacy_links: Vec<String>,
    pub follow_redirect: bool,
    pub test_link_torrent: bool,
    pub certificates: Vec<String>,
    pub settings: Vec<SettingsField>,
    pub caps: Caps,
    pub login: Option<Login>,
    pub search: Search,
    pub download: Option<Download>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingsField {
    pub name: String,
    pub kind: String,
    pub label: Option<String>,
    pub default: Option<String>,
    pub defaults: Vec<String>,
    pub options: Pairs<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CategoryMapping {
    pub id: String,
    pub cat: Option<String>,
    pub desc: Option<String>,
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Caps {
    pub categories: Pairs<String>,
    pub category_mappings: Vec<CategoryMapping>,
    pub modes: Pairs<Vec<String>>,
    pub allow_raw_search: bool,
    pub allow_tv_search_imdb: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Captcha {
    pub kind: String,
    pub selector: String,
    pub input: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ErrorBlock {
    pub path: Option<String>,
    pub selector: String,
    pub message: Option<Selector>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PageTest {
    pub path: String,
    pub selector: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Login {
    pub path: Option<String>,
    pub submit_path: Option<String>,
    pub cookies: Vec<String>,
    pub method: String,
    pub form: Option<String>,
    pub selectors: bool,
    pub inputs: Pairs<Option<String>>,
    pub selector_inputs: Pairs<Selector>,
    pub get_selector_inputs: Pairs<Selector>,
    pub error: Vec<ErrorBlock>,
    pub test: Option<PageTest>,
    pub captcha: Option<Captcha>,
    pub headers: Pairs<Vec<String>>,
}

/// A filter and its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    pub name: String,
    pub args: Args,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Args {
    #[default]
    None,
    Text(String),
    List(Vec<String>),
}

impl Args {
    /// The argument as one text (`(string)filter.Args`).
    pub fn text(&self) -> Option<&str> {
        match self {
            Args::Text(t) => Some(t),
            _ => None,
        }
    }

    /// The argument at a position of a list (`(string)filter.Args[i]`).
    pub fn at(&self, i: usize) -> Option<&str> {
        match self {
            Args::List(l) => l.get(i).map(String::as_str),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selector {
    pub selector: Option<String>,
    pub optional: bool,
    pub default: Option<String>,
    pub text: Option<String>,
    pub attribute: Option<String>,
    pub remove: Option<String>,
    pub filters: Vec<Filter>,
    pub case: Pairs<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rows {
    pub selector: Selector,
    pub after: usize,
    pub date_headers: Option<Selector>,
    pub count: Option<Selector>,
    pub multiple: bool,
    pub missing_attribute_equals_no_results: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Response {
    pub kind: String,
    pub no_results_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPath {
    pub path: String,
    pub method: Option<String>,
    pub inputs: Pairs<Option<String>>,
    pub query_separator: String,
    pub categories: Vec<String>,
    pub inherit_inputs: bool,
    pub follow_redirect: bool,
    pub response: Option<Response>,
}

impl Default for SearchPath {
    fn default() -> Self {
        Self {
            path: String::new(),
            method: None,
            inputs: Vec::new(),
            query_separator: "&".into(),
            categories: Vec::new(),
            inherit_inputs: true,
            follow_redirect: false,
            response: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Search {
    pub paths: Vec<SearchPath>,
    pub headers: Pairs<Vec<String>>,
    pub keywords_filters: Vec<Filter>,
    pub allow_empty_inputs: bool,
    pub inputs: Pairs<Option<String>>,
    pub error: Vec<ErrorBlock>,
    pub preprocessing_filters: Vec<Filter>,
    pub rows: Rows,
    pub fields: Pairs<Selector>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectorField {
    pub selector: Option<String>,
    pub attribute: Option<String>,
    pub use_before_response: bool,
    pub filters: Vec<Filter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Before {
    pub path: Option<String>,
    pub method: Option<String>,
    pub inputs: Pairs<Option<String>>,
    pub query_separator: String,
    pub path_selector: Option<SelectorField>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Infohash {
    pub hash: Option<SelectorField>,
    pub title: Option<SelectorField>,
    pub use_before_response: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Download {
    pub selectors: Vec<SelectorField>,
    pub method: Option<String>,
    pub before: Option<Before>,
    pub infohash: Option<Infohash>,
    pub headers: Pairs<Vec<String>>,
}

/// A definition that does not follow the schema.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{file}: {problems:?}")]
pub struct DefinitionError {
    pub file: String,
    pub problems: Vec<String>,
}

pub const FILTERS: &[&str] = &[
    "querystring",
    "timeparse",
    "dateparse",
    "regexp",
    "re_replace",
    "split",
    "replace",
    "trim",
    "prepend",
    "append",
    "tolower",
    "toupper",
    "urldecode",
    "urlencode",
    "htmldecode",
    "htmlencode",
    "timeago",
    "reltime",
    "fuzzytime",
    "validfilename",
    "diacritics",
    "jsonjoinarray",
    "hexdump",
    "strdump",
    "validate",
    "base64decode",
    "base64encode",
];

pub const ROW_FILTERS: &[&str] = &["andmatch", "strdump"];

pub const SETTING_TYPES: &[&str] = &[
    "info",
    "text",
    "password",
    "checkbox",
    "select",
    "info_category_8000",
    "info_cookie",
    "info_flaresolverr",
    "info_useragent",
];

pub const LOGIN_METHODS: &[&str] = &["form", "post", "cookie", "get", "oneurl"];

pub const MODES: &[(&str, &[&str])] = &[
    ("search", &["q"]),
    (
        "tv-search",
        &[
            "q", "season", "ep", "imdbid", "tvdbid", "tmdbid", "tvmazeid", "traktid", "doubanid", "year",
            "genre",
        ],
    ),
    ("movie-search", &["q", "imdbid", "tmdbid", "traktid", "doubanid", "year", "genre"]),
    ("music-search", &["q", "album", "artist", "label", "track", "year", "genre"]),
    ("book-search", &["q", "title", "author", "publisher", "year", "genre"]),
];

/// The fields a definition may fill, as `FieldsBlock` of the schema lists them.
pub const FIELDS: &[&str] = &[
    "download",
    "magnet",
    "infohash",
    "details",
    "comments",
    "title",
    "description",
    "category",
    "categorydesc",
    "size",
    "leechers",
    "seeders",
    "date",
    "files",
    "grabs",
    "downloadvolumefactor",
    "uploadvolumefactor",
    "minimumratio",
    "minimumseedtime",
    "imdb",
    "imdbid",
    "tmdbid",
    "rageid",
    "tvdbid",
    "tvmazeid",
    "traktid",
    "doubanid",
    "poster",
    "genre",
    "year",
    "author",
    "booktitle",
    "publisher",
    "album",
    "artist",
    "label",
    "track",
];

fn field_name_allowed(name: &str) -> bool {
    let helper = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if let Some(rest) = name.strip_prefix('_') {
        return helper(rest);
    }
    match name.split_once('|') {
        Some(("title" | "description", "append")) => true,
        Some(("category" | "categorydesc", "append" | "noappend")) => true,
        Some(_) => false,
        None => FIELDS.iter().any(|f| {
            name == *f
                || name
                    .strip_prefix(f)
                    .and_then(|rest| rest.strip_prefix('_'))
                    .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        }),
    }
}

struct Reader {
    problems: Vec<String>,
}

impl Reader {
    fn problem(&mut self, at: &str, node: Option<&Node>, what: String) {
        match node {
            Some(n) => self.problems.push(format!("{at} (line {}): {what}", n.line() + 1)),
            None => self.problems.push(format!("{at}: {what}")),
        }
    }

    /// The entries of a mapping, refusing keys the schema does not have.
    fn map<'n>(&mut self, at: &str, node: &'n Node, allowed: &[&str]) -> Vec<(&'n str, &'n Node)> {
        match node {
            Node::Map(entries, _) => {
                let mut out = Vec::new();
                for (k, v) in entries {
                    if !allowed.is_empty() && !allowed.contains(&k.as_str()) {
                        self.problem(&format!("{at}.{k}"), Some(v), "is not a known key".into());
                        continue;
                    }
                    if out.iter().any(|(seen, _): &(&str, &Node)| *seen == k.as_str()) {
                        self.problem(&format!("{at}.{k}"), Some(v), "is given twice".into());
                        continue;
                    }
                    out.push((k.as_str(), v));
                }
                out
            }
            _ if node.is_null() => Vec::new(),
            other => {
                self.problem(at, Some(other), format!("must be a mapping, not {}", other.kind()));
                Vec::new()
            }
        }
    }

    fn text(&mut self, at: &str, node: &Node) -> Option<String> {
        match node {
            Node::Scalar { .. } => node.as_text().map(str::to_string),
            other => {
                self.problem(at, Some(other), format!("must be a single value, not {}", other.kind()));
                None
            }
        }
    }

    fn required_text(&mut self, at: &str, node: &Node) -> String {
        match self.text(at, node) {
            Some(t) => t,
            None => {
                if node.is_null() {
                    self.problem(at, Some(node), "must not be empty".into());
                }
                String::new()
            }
        }
    }

    fn boolean(&mut self, at: &str, node: &Node) -> bool {
        match node.as_text().map(str::to_ascii_lowercase).as_deref() {
            Some("true" | "yes" | "on" | "y") => true,
            Some("false" | "no" | "off" | "n") | None => false,
            Some(other) => {
                self.problem(at, Some(node), format!("must be true or false, not {other:?}"));
                false
            }
        }
    }

    fn list(&mut self, at: &str, node: &Node) -> Vec<String> {
        match node {
            Node::Seq(items, _) => {
                items.iter().enumerate().filter_map(|(i, n)| self.text(&format!("{at}[{i}]"), n)).collect()
            }
            _ if node.is_null() => Vec::new(),
            other => {
                self.problem(at, Some(other), format!("must be a list, not {}", other.kind()));
                Vec::new()
            }
        }
    }

    fn seq<'n>(&mut self, at: &str, node: &'n Node) -> Vec<&'n Node> {
        match node {
            Node::Seq(items, _) => items.iter().collect(),
            _ if node.is_null() => Vec::new(),
            other => {
                self.problem(at, Some(other), format!("must be a list, not {}", other.kind()));
                Vec::new()
            }
        }
    }

    fn text_pairs(&mut self, at: &str, node: &Node) -> Pairs<Option<String>> {
        let entries = self.map(at, node, &[]);
        let mut out = Vec::new();
        for (k, v) in entries {
            out.push((k.to_string(), self.text(&format!("{at}.{k}"), v)));
        }
        out
    }

    fn headers(&mut self, at: &str, node: &Node) -> Pairs<Vec<String>> {
        let entries = self.map(at, node, &[]);
        let mut out = Vec::new();
        for (k, v) in entries {
            if !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                self.problem(&format!("{at}.{k}"), Some(v), "is not a header name".into());
            }
            let values = match v {
                Node::Scalar { .. } => v.as_text().map(|t| vec![t.to_string()]).unwrap_or_default(),
                _ => self.list(&format!("{at}.{k}"), v),
            };
            out.push((k.to_string(), values));
        }
        out
    }

    fn filter(&mut self, at: &str, node: &Node, names: &[&str]) -> Filter {
        let mut filter = Filter::default();
        for (k, v) in self.map(at, node, &["name", "args"]) {
            match k {
                "name" => filter.name = self.required_text(&format!("{at}.name"), v),
                "args" => {
                    filter.args = match v {
                        Node::Seq(..) => Args::List(self.list(&format!("{at}.args"), v)),
                        Node::Map(..) => {
                            self.problem(&format!("{at}.args"), Some(v), "must be a value or a list".into());
                            Args::None
                        }
                        _ => v.as_text().map_or(Args::None, |t| Args::Text(t.to_string())),
                    }
                }
                _ => {}
            }
        }
        if !names.contains(&filter.name.as_str()) {
            self.problem(
                &format!("{at}.name"),
                Some(node),
                format!("{:?} is not a known filter", filter.name),
            );
        }
        let needs: Option<usize> = match filter.name.as_str() {
            "re_replace" | "replace" | "split" | "jsonjoinarray" => Some(2),
            "querystring" | "regexp" | "dateparse" | "timeparse" | "prepend" | "append" | "validate"
            | "diacritics" => Some(1),
            _ => None,
        };
        match (needs, &filter.args) {
            (Some(2), Args::List(l)) if l.len() >= 2 => {}
            (Some(2), _) => self.problem(
                &format!("{at}.args"),
                Some(node),
                format!("{} needs two arguments", filter.name),
            ),
            (Some(1), Args::Text(_)) => {}
            (Some(1), _) => {
                self.problem(&format!("{at}.args"), Some(node), format!("{} needs one argument", filter.name))
            }
            _ => {}
        }
        if filter.name == "split"
            && let Some(pos) = filter.args.at(1)
            && pos.parse::<i64>().is_err()
        {
            self.problem(&format!("{at}.args"), Some(node), "split needs a number as its position".into());
        }
        if filter.name == "dateparse"
            && filter.args.text().is_some_and(|a| a.chars().any(|c| c.is_ascii_digit()))
        {
            self.problem(
                &format!("{at}.args"),
                Some(node),
                "dateparse takes a .NET layout, without digits".into(),
            );
        }
        if filter.name == "diacritics" && filter.args.text() != Some("replace") {
            self.problem(&format!("{at}.args"), Some(node), "diacritics only knows replace".into());
        }
        if matches!(filter.name.as_str(), "regexp" | "re_replace") {
            let pattern = filter.args.text().or_else(|| filter.args.at(0)).unwrap_or("");
            if let Err(e) = super::regexes::compile(pattern) {
                self.problem(
                    &format!("{at}.args"),
                    Some(node),
                    format!("pattern {pattern:?} does not compile: {e}"),
                );
            }
        }
        filter
    }

    fn filters(&mut self, at: &str, node: &Node, names: &[&str]) -> Vec<Filter> {
        self.seq(at, node)
            .into_iter()
            .enumerate()
            .map(|(i, n)| self.filter(&format!("{at}[{i}]"), n, names))
            .collect()
    }

    fn selector_entries(
        &mut self,
        at: &str,
        selector: &mut Selector,
        k: &str,
        v: &Node,
        row_filters: bool,
    ) -> bool {
        match k {
            "selector" => selector.selector = self.text(&format!("{at}.selector"), v),
            "optional" => selector.optional = self.boolean(&format!("{at}.optional"), v),
            "default" => selector.default = self.text(&format!("{at}.default"), v),
            "text" => selector.text = self.text(&format!("{at}.text"), v),
            "attribute" => selector.attribute = self.text(&format!("{at}.attribute"), v),
            "remove" => selector.remove = self.text(&format!("{at}.remove"), v),
            "filters" => {
                let names = if row_filters { ROW_FILTERS } else { FILTERS };
                selector.filters = self.filters(&format!("{at}.filters"), v, names);
            }
            "case" => {
                selector.case = self
                    .text_pairs(&format!("{at}.case"), v)
                    .into_iter()
                    .map(|(k, v)| (k, v.unwrap_or_default()))
                    .collect();
            }
            _ => return false,
        }
        true
    }

    fn selector(&mut self, at: &str, node: &Node) -> Selector {
        let mut selector = Selector::default();
        for (k, v) in self.map(
            at,
            node,
            &["attribute", "case", "default", "filters", "optional", "remove", "selector", "text"],
        ) {
            self.selector_entries(at, &mut selector, k, v, false);
        }
        if selector.default.is_some() && !selector.optional {
            // The schema asks for `optional: true` with a default; the engine reads the default
            // for optional fields only.
            self.problem(&format!("{at}.default"), Some(node), "a default needs optional: true".into());
        }
        selector
    }

    fn selector_field(&mut self, at: &str, node: &Node) -> SelectorField {
        let mut field = SelectorField::default();
        for (k, v) in self.map(at, node, &["attribute", "filters", "selector", "usebeforeresponse"]) {
            match k {
                "selector" => field.selector = self.text(&format!("{at}.selector"), v),
                "attribute" => field.attribute = self.text(&format!("{at}.attribute"), v),
                "usebeforeresponse" => {
                    field.use_before_response = self.boolean(&format!("{at}.usebeforeresponse"), v)
                }
                "filters" => field.filters = self.filters(&format!("{at}.filters"), v, FILTERS),
                _ => {}
            }
        }
        field
    }

    fn errors(&mut self, at: &str, node: &Node) -> Vec<ErrorBlock> {
        let mut out = Vec::new();
        for (i, n) in self.seq(at, node).into_iter().enumerate() {
            let at = format!("{at}[{i}]");
            let mut block = ErrorBlock::default();
            let mut has_selector = false;
            for (k, v) in self.map(&at, n, &["message", "path", "selector"]) {
                match k {
                    "path" => block.path = self.text(&format!("{at}.path"), v),
                    "selector" => {
                        has_selector = true;
                        block.selector = self.required_text(&format!("{at}.selector"), v);
                    }
                    "message" => block.message = Some(self.selector(&format!("{at}.message"), v)),
                    _ => {}
                }
            }
            if !has_selector {
                self.problem(&at, Some(n), "needs a selector".into());
            }
            out.push(block);
        }
        out
    }

    fn settings(&mut self, node: &Node) -> Vec<SettingsField> {
        let mut out = Vec::new();
        for (i, n) in self.seq("settings", node).into_iter().enumerate() {
            let at = format!("settings[{i}]");
            let mut field = SettingsField::default();
            for (k, v) in self.map(&at, n, &["default", "defaults", "label", "name", "options", "type"]) {
                match k {
                    "name" => field.name = self.required_text(&format!("{at}.name"), v),
                    "type" => field.kind = self.required_text(&format!("{at}.type"), v),
                    "label" => field.label = self.text(&format!("{at}.label"), v),
                    "default" => field.default = self.text(&format!("{at}.default"), v),
                    "defaults" => field.defaults = self.list(&format!("{at}.defaults"), v),
                    "options" => {
                        field.options = self
                            .text_pairs(&format!("{at}.options"), v)
                            .into_iter()
                            .map(|(k, v)| (k, v.unwrap_or_default()))
                            .collect()
                    }
                    _ => {}
                }
            }
            if field.name.is_empty() {
                self.problem(&at, Some(n), "needs a name".into());
            }
            if !SETTING_TYPES.contains(&field.kind.as_str()) {
                self.problem(
                    &format!("{at}.type"),
                    Some(n),
                    format!("{:?} is not a known setting type", field.kind),
                );
            }
            if field.kind == "select" && field.options.is_empty() {
                self.problem(&format!("{at}.options"), Some(n), "a select needs options".into());
            }
            if out.iter().any(|f: &SettingsField| f.name == field.name) {
                self.problem(&format!("{at}.name"), Some(n), format!("{:?} is given twice", field.name));
            }
            out.push(field);
        }
        out
    }

    fn caps(&mut self, node: &Node) -> Caps {
        let mut caps = Caps::default();
        let mut has_modes = false;
        for (k, v) in self.map(
            "caps",
            node,
            &["allowrawsearch", "allowtvsearchimdb", "categories", "categorymappings", "modes"],
        ) {
            match k {
                "categories" => {
                    caps.categories = self
                        .text_pairs("caps.categories", v)
                        .into_iter()
                        .map(|(k, v)| (k, v.unwrap_or_default()))
                        .collect()
                }
                "categorymappings" => {
                    for (i, n) in self.seq("caps.categorymappings", v).into_iter().enumerate() {
                        let at = format!("caps.categorymappings[{i}]");
                        let mut mapping = CategoryMapping::default();
                        let mut has_id = false;
                        for (k, v) in self.map(&at, n, &["cat", "default", "desc", "id"]) {
                            match k {
                                "id" => {
                                    has_id = true;
                                    mapping.id = self.required_text(&format!("{at}.id"), v);
                                }
                                "cat" => mapping.cat = self.text(&format!("{at}.cat"), v),
                                "desc" => mapping.desc = self.text(&format!("{at}.desc"), v),
                                "default" => mapping.default = self.boolean(&format!("{at}.default"), v),
                                _ => {}
                            }
                        }
                        if !has_id {
                            self.problem(&at, Some(n), "needs an id".into());
                        }
                        match &mapping.cat {
                            Some(cat) if crate::categories::by_name(cat).is_none() => self.problem(
                                &format!("{at}.cat"),
                                Some(n),
                                format!("{cat:?} is not a category"),
                            ),
                            None => self.problem(&format!("{at}.cat"), Some(n), "needs a category".into()),
                            _ => {}
                        }
                        caps.category_mappings.push(mapping);
                    }
                }
                "modes" => {
                    has_modes = true;
                    let allowed: Vec<&str> = MODES.iter().map(|(m, _)| *m).collect();
                    for (mode, params) in self.map("caps.modes", v, &allowed) {
                        let params = self.list(&format!("caps.modes.{mode}"), params);
                        let known = MODES.iter().find(|(m, _)| *m == mode).map(|(_, p)| *p).unwrap_or(&[]);
                        for p in &params {
                            if !known.contains(&p.as_str()) {
                                self.problem(
                                    &format!("caps.modes.{mode}"),
                                    Some(v),
                                    format!("{p:?} is not a parameter of {mode}"),
                                );
                            }
                        }
                        caps.modes.push((mode.to_string(), params));
                    }
                    if !caps.modes.iter().any(|(m, p)| m == "search" && p.iter().any(|x| x == "q")) {
                        self.problem("caps.modes.search", Some(v), "search: [q] is required".into());
                    }
                }
                "allowrawsearch" => caps.allow_raw_search = self.boolean("caps.allowrawsearch", v),
                "allowtvsearchimdb" => caps.allow_tv_search_imdb = self.boolean("caps.allowtvsearchimdb", v),
                _ => {}
            }
        }
        if !has_modes {
            self.problem("caps", Some(node), "needs modes".into());
        }
        if caps.categories.is_empty() == caps.category_mappings.is_empty() {
            self.problem("caps", Some(node), "needs either categories or categorymappings".into());
        }
        for (id, name) in &caps.categories {
            if crate::categories::by_name(name).is_none() {
                self.problem(
                    &format!("caps.categories.{id}"),
                    Some(node),
                    format!("{name:?} is not a category"),
                );
            }
        }
        caps
    }

    fn login(&mut self, node: &Node) -> Login {
        let mut login = Login::default();
        let keys = [
            "captcha",
            "cookies",
            "error",
            "form",
            "getselectorinputs",
            "headers",
            "inputs",
            "method",
            "path",
            "selectorinputs",
            "selectors",
            "submitpath",
            "test",
        ];
        let mut method = None;
        for (k, v) in self.map("login", node, &keys) {
            match k {
                "path" => login.path = self.text("login.path", v),
                "submitpath" => login.submit_path = self.text("login.submitpath", v),
                "cookies" => login.cookies = self.list("login.cookies", v),
                "method" => method = self.text("login.method", v),
                "form" => login.form = self.text("login.form", v),
                "selectors" => login.selectors = self.boolean("login.selectors", v),
                "inputs" => login.inputs = self.text_pairs("login.inputs", v),
                "selectorinputs" | "getselectorinputs" => {
                    let entries = self.map(&format!("login.{k}"), v, &[]);
                    let mut pairs = Vec::new();
                    for (name, sel) in entries {
                        pairs.push((name.to_string(), self.selector(&format!("login.{k}.{name}"), sel)));
                    }
                    if k == "selectorinputs" {
                        login.selector_inputs = pairs;
                    } else {
                        login.get_selector_inputs = pairs;
                    }
                }
                "error" => login.error = self.errors("login.error", v),
                "test" => {
                    let mut test = PageTest::default();
                    let mut has_path = false;
                    for (k, v) in self.map("login.test", v, &["path", "selector"]) {
                        if k == "path" {
                            has_path = true;
                            test.path = self.text("login.test.path", v).unwrap_or_default();
                        } else {
                            test.selector = self.text("login.test.selector", v);
                        }
                    }
                    if !has_path {
                        self.problem("login.test", Some(v), "needs a path".into());
                    }
                    login.test = Some(test);
                }
                "captcha" => {
                    let mut captcha = Captcha::default();
                    for (k, v) in self.map("login.captcha", v, &["input", "selector", "type"]) {
                        let t = self.required_text(&format!("login.captcha.{k}"), v);
                        match k {
                            "input" => captcha.input = t,
                            "selector" => captcha.selector = t,
                            _ => captcha.kind = t,
                        }
                    }
                    if captcha.kind != "image" {
                        self.problem(
                            "login.captcha.type",
                            Some(v),
                            format!("captcha type {:?} is not supported", captcha.kind),
                        );
                    }
                    login.captcha = Some(captcha);
                }
                "headers" => login.headers = self.headers("login.headers", v),
                _ => {}
            }
        }
        login.method = method.unwrap_or_else(|| "form".into());
        if !LOGIN_METHODS.contains(&login.method.as_str()) {
            self.problem("login.method", Some(node), format!("{:?} is not a login method", login.method));
        }
        if matches!(login.method.as_str(), "form" | "post" | "get" | "oneurl") && login.path.is_none() {
            self.problem("login.path", Some(node), format!("login method {} needs a path", login.method))
        }
        if login.method == "oneurl" && !login.inputs.iter().any(|(k, _)| k == "oneurl") {
            self.problem("login.inputs", Some(node), "login method oneurl needs an oneurl input".into())
        }
        login
    }

    fn search_path(&mut self, at: &str, node: &Node) -> SearchPath {
        let mut path = SearchPath::default();
        let mut has_path = false;
        let keys = [
            "categories",
            "followredirect",
            "inheritinputs",
            "inputs",
            "method",
            "path",
            "queryseparator",
            "response",
        ];
        for (k, v) in self.map(at, node, &keys) {
            match k {
                "path" => {
                    has_path = true;
                    path.path = self.text(&format!("{at}.path"), v).unwrap_or_default();
                }
                "method" => path.method = self.text(&format!("{at}.method"), v),
                "inputs" => path.inputs = self.text_pairs(&format!("{at}.inputs"), v),
                "queryseparator" => {
                    path.query_separator =
                        self.text(&format!("{at}.queryseparator"), v).unwrap_or_else(|| "&".into())
                }
                "categories" => path.categories = self.list(&format!("{at}.categories"), v),
                "inheritinputs" => path.inherit_inputs = self.boolean(&format!("{at}.inheritinputs"), v),
                "followredirect" => path.follow_redirect = self.boolean(&format!("{at}.followredirect"), v),
                "response" => {
                    let mut response = Response::default();
                    for (k, v) in self.map(&format!("{at}.response"), v, &["noResultsMessage", "type"]) {
                        if k == "type" {
                            response.kind = self.required_text(&format!("{at}.response.type"), v);
                        } else {
                            response.no_results_message = Some(
                                self.text(&format!("{at}.response.noResultsMessage"), v).unwrap_or_default(),
                            );
                        }
                    }
                    if !matches!(response.kind.as_str(), "json" | "xml" | "html") {
                        self.problem(
                            &format!("{at}.response.type"),
                            Some(v),
                            format!("{:?} is not a response type", response.kind),
                        );
                    }
                    path.response = Some(response);
                }
                _ => {}
            }
        }
        if !has_path {
            self.problem(at, Some(node), "needs a path".into());
        }
        path
    }

    fn rows(&mut self, node: &Node) -> Rows {
        let mut rows = Rows::default();
        let keys = [
            "after",
            "attribute",
            "case",
            "count",
            "dateheaders",
            "filters",
            "missingAttributeEqualsNoResults",
            "multiple",
            "optional",
            "remove",
            "selector",
            "text",
        ];
        for (k, v) in self.map("search.rows", node, &keys) {
            match k {
                "after" => {
                    rows.after = match v.as_text().map(str::parse::<usize>) {
                        Some(Ok(n)) => n,
                        _ => {
                            self.problem("search.rows.after", Some(v), "must be a number".into());
                            0
                        }
                    }
                }
                "dateheaders" => rows.date_headers = Some(self.selector("search.rows.dateheaders", v)),
                "count" => rows.count = Some(self.selector("search.rows.count", v)),
                "multiple" => rows.multiple = self.boolean("search.rows.multiple", v),
                "missingAttributeEqualsNoResults" => {
                    rows.missing_attribute_equals_no_results =
                        self.boolean("search.rows.missingAttributeEqualsNoResults", v)
                }
                other => {
                    let mut sel = std::mem::take(&mut rows.selector);
                    self.selector_entries("search.rows", &mut sel, other, v, true);
                    rows.selector = sel;
                }
            }
        }
        if rows.selector.selector.is_none() {
            self.problem("search.rows.selector", Some(node), "is required".into());
        }
        rows
    }

    fn search(&mut self, node: &Node) -> Search {
        let mut search = Search::default();
        let mut single_path = None;
        let mut has = (false, false);
        let keys = [
            "allowEmptyInputs",
            "error",
            "fields",
            "headers",
            "inputs",
            "keywordsfilters",
            "path",
            "paths",
            "preprocessingfilters",
            "rows",
        ];
        for (k, v) in self.map("search", node, &keys) {
            match k {
                "path" => single_path = self.text("search.path", v),
                "paths" => {
                    search.paths = self
                        .seq("search.paths", v)
                        .into_iter()
                        .enumerate()
                        .map(|(i, n)| self.search_path(&format!("search.paths[{i}]"), n))
                        .collect()
                }
                "allowEmptyInputs" => search.allow_empty_inputs = self.boolean("search.allowEmptyInputs", v),
                "inputs" => search.inputs = self.text_pairs("search.inputs", v),
                "headers" => search.headers = self.headers("search.headers", v),
                "keywordsfilters" => {
                    search.keywords_filters = self.filters("search.keywordsfilters", v, FILTERS)
                }
                "error" => search.error = self.errors("search.error", v),
                "preprocessingfilters" => {
                    search.preprocessing_filters = self.filters("search.preprocessingfilters", v, FILTERS)
                }
                "rows" => {
                    has.0 = true;
                    search.rows = self.rows(v);
                }
                "fields" => {
                    has.1 = true;
                    let entries = self.map("search.fields", v, &[]);
                    for (name, sel) in entries {
                        let selector = self.selector(&format!("search.fields.{name}"), sel);
                        search.fields.push((name.to_string(), selector));
                    }
                }
                _ => {}
            }
        }
        if !has.0 {
            self.problem("search", Some(node), "needs rows".into());
        }
        if !has.1 {
            self.problem("search", Some(node), "needs fields".into());
        }
        // A single path becomes the last entry of the paths, as upstream does.
        match (single_path, search.paths.is_empty()) {
            (Some(path), _) => search.paths.push(SearchPath { path, ..SearchPath::default() }),
            (None, true) => self.problem("search", Some(node), "needs a path or paths".into()),
            _ => {}
        }
        let field = |name: &str| search.fields.iter().any(|(k, _)| k == name);
        for required in ["title", "size", "seeders"] {
            if !field(required) {
                self.problem("search.fields", Some(node), format!("needs a {required} field"));
            }
        }
        if field("category") == field("categorydesc") {
            self.problem(
                "search.fields",
                Some(node),
                "needs either a category or a categorydesc field".into(),
            );
        }
        if !field("download") && !field("magnet") && !field("infohash") {
            self.problem("search.fields", Some(node), "needs a download, magnet or infohash field".into());
        }
        for (name, _) in &search.fields {
            if !field_name_allowed(name) {
                self.problem(&format!("search.fields.{name}"), Some(node), "is not a known field".into());
            }
        }
        search
    }

    fn download(&mut self, node: &Node) -> Download {
        let mut download = Download::default();
        for (k, v) in self.map("download", node, &["before", "headers", "infohash", "method", "selectors"]) {
            match k {
                "selectors" => {
                    download.selectors = self
                        .seq("download.selectors", v)
                        .into_iter()
                        .enumerate()
                        .map(|(i, n)| self.selector_field(&format!("download.selectors[{i}]"), n))
                        .collect()
                }
                "method" => download.method = self.text("download.method", v),
                "headers" => download.headers = self.headers("download.headers", v),
                "before" => {
                    let mut before = Before { query_separator: "&".into(), ..Before::default() };
                    for (k, v) in self.map(
                        "download.before",
                        v,
                        &["inputs", "method", "path", "pathselector", "queryseparator"],
                    ) {
                        match k {
                            "path" => before.path = self.text("download.before.path", v),
                            "method" => before.method = self.text("download.before.method", v),
                            "inputs" => before.inputs = self.text_pairs("download.before.inputs", v),
                            "queryseparator" => {
                                before.query_separator = self
                                    .text("download.before.queryseparator", v)
                                    .unwrap_or_else(|| "&".into())
                            }
                            "pathselector" => {
                                before.path_selector =
                                    Some(self.selector_field("download.before.pathselector", v))
                            }
                            _ => {}
                        }
                    }
                    if before.path.is_none() && before.path_selector.is_none() {
                        self.problem("download.before", Some(v), "needs a path or a pathselector".into());
                    }
                    download.before = Some(before);
                }
                "infohash" => {
                    let mut infohash = Infohash::default();
                    for (k, v) in self.map("download.infohash", v, &["hash", "title", "usebeforeresponse"]) {
                        match k {
                            "hash" => infohash.hash = Some(self.selector_field("download.infohash.hash", v)),
                            "title" => {
                                infohash.title = Some(self.selector_field("download.infohash.title", v))
                            }
                            "usebeforeresponse" => {
                                infohash.use_before_response =
                                    self.boolean("download.infohash.usebeforeresponse", v)
                            }
                            _ => {}
                        }
                    }
                    if infohash.hash.is_none() || infohash.title.is_none() {
                        self.problem("download.infohash", Some(v), "needs a hash and a title".into());
                    }
                    download.infohash = Some(infohash);
                }
                _ => {}
            }
        }
        download
    }

    fn definition(&mut self, node: &Node) -> Definition {
        let mut def = Definition { test_link_torrent: true, ..Definition::default() };
        let keys = [
            "caps",
            "certificates",
            "description",
            "download",
            "encoding",
            "followredirect",
            "id",
            "language",
            "legacylinks",
            "links",
            "login",
            "name",
            "replaces",
            "requestDelay",
            "search",
            "settings",
            "testlinktorrent",
            "type",
        ];
        let mut settings = None;
        let mut seen = Vec::new();
        for (k, v) in self.map("definition", node, &keys) {
            seen.push(k);
            match k {
                "id" => def.id = self.required_text("id", v),
                "replaces" => def.replaces = self.list("replaces", v),
                "name" => def.name = self.required_text("name", v),
                "description" => def.description = self.text("description", v).unwrap_or_default(),
                "type" => def.kind = self.required_text("type", v),
                "language" => def.language = self.required_text("language", v),
                "encoding" => def.encoding = self.required_text("encoding", v),
                "requestDelay" => {
                    def.request_delay = match v.as_text().map(str::parse::<f64>) {
                        Some(Ok(n)) if n >= 0.0 => Some(n),
                        _ => {
                            self.problem("requestDelay", Some(v), "must be a number of seconds".into());
                            None
                        }
                    }
                }
                "links" => def.links = self.list("links", v),
                "legacylinks" => def.legacy_links = self.list("legacylinks", v),
                "followredirect" => def.follow_redirect = self.boolean("followredirect", v),
                "testlinktorrent" => def.test_link_torrent = self.boolean("testlinktorrent", v),
                "certificates" => def.certificates = self.list("certificates", v),
                "settings" => settings = Some(self.settings(v)),
                "caps" => def.caps = self.caps(v),
                "login" => def.login = Some(self.login(v)),
                "search" => def.search = self.search(v),
                "download" => def.download = Some(self.download(v)),
                _ => {}
            }
        }
        for required in
            ["caps", "description", "encoding", "id", "language", "links", "name", "search", "type"]
        {
            if !seen.contains(&required) {
                self.problem(required, None, "is required".into());
            }
        }
        if !matches!(def.kind.as_str(), "public" | "semi-private" | "private") {
            self.problem("type", None, format!("{:?} is not public, semi-private or private", def.kind));
        }
        if def.links.is_empty() {
            self.problem("links", None, "needs at least one link".into());
        }
        for link in def.links.iter().chain(def.legacy_links.iter()) {
            match url::Url::parse(link) {
                Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => {}
                _ => self.problem("links", None, format!("{link:?} is not a site address")),
            }
        }
        if crate::cardigann::encoding::lookup(&def.encoding).is_none() {
            self.problem("encoding", None, format!("{:?} is not a known encoding", def.encoding));
        }
        def.settings = settings.unwrap_or_else(|| {
            vec![
                SettingsField {
                    name: "username".into(),
                    kind: "text".into(),
                    label: Some("Username".into()),
                    ..SettingsField::default()
                },
                SettingsField {
                    name: "password".into(),
                    kind: "password".into(),
                    label: Some("Password".into()),
                    ..SettingsField::default()
                },
            ]
        });
        def
    }
}

impl Definition {
    /// Reads and checks a definition. `file` names it in errors.
    pub fn parse(file: &str, text: &str) -> Result<Definition, DefinitionError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let node = super::yaml::parse(text)
            .map_err(|e| DefinitionError { file: file.to_string(), problems: vec![e] })?;
        let mut reader = Reader { problems: Vec::new() };
        let def = reader.definition(&node);
        if reader.problems.is_empty() {
            Ok(def)
        } else {
            Err(DefinitionError { file: file.to_string(), problems: reader.problems })
        }
    }

    pub fn privacy(&self) -> crate::model::Privacy {
        match self.kind.as_str() {
            "public" => crate::model::Privacy::Public,
            "private" => crate::model::Privacy::Private,
            _ => crate::model::Privacy::SemiPrivate,
        }
    }

    pub fn setting(&self, name: &str) -> Option<&SettingsField> {
        self.settings.iter().find(|s| s.name == name)
    }
}
