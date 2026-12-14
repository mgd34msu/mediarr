//! The OCR fix lists (Subtitle Edit's, as Sub-Zero ships them), per language.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

const DATA: &str = include_str!("../../data/ocr.json");

/// A search and its replacements.
#[derive(Debug)]
pub struct Replacer {
    pattern: fancy_regex::Regex,
    data: HashMap<String, String>,
}

impl Replacer {
    fn new(pairs: &[(String, String)], wrap: fn(&str) -> String) -> Option<Replacer> {
        if pairs.is_empty() {
            return None;
        }
        let alternatives: Vec<String> =
            pairs.iter().map(|(k, _)| fancy_regex::escape(k).into_owned()).collect();
        let pattern = fancy_regex::Regex::new(&wrap(&alternatives.join("|"))).ok()?;
        Some(Replacer { pattern, data: pairs.iter().cloned().collect() })
    }

    pub fn apply(&self, text: &str) -> String {
        self.pattern
            .replace_all(text, |c: &fancy_regex::Captures<'_, str>| {
                let whole = c.get(0).map(|m| m.as_str()).unwrap_or_default();
                self.data.get(whole).cloned().unwrap_or_else(|| whole.to_string())
            })
            .into_owned()
    }
}

/// The fixes of one language.
#[derive(Debug, Default)]
pub struct OcrTable {
    pub whole_lines: HashMap<String, String>,
    pub whole_words: Option<Replacer>,
    pub begin_lines: Option<Replacer>,
    pub end_lines: Option<Replacer>,
    pub partial_lines: Option<Replacer>,
    pub partial_words_always: Vec<(String, String)>,
}

type Sections = HashMap<String, HashMap<String, Vec<(String, String)>>>;

static RAW: LazyLock<Sections> = LazyLock::new(|| serde_json::from_str(DATA).unwrap_or_default());
static BUILT: LazyLock<Mutex<HashMap<String, Arc<OcrTable>>>> = LazyLock::new(Mutex::default);

/// The fixes for a language by its ISO 639-2/T code, when there are any.
pub fn table(code3: &str) -> Option<Arc<OcrTable>> {
    let mut built = BUILT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = built.get(code3) {
        return Some(found.clone());
    }
    let sections = RAW.get(code3)?;
    let get = |name: &str| sections.get(name).cloned().unwrap_or_default();
    let table = Arc::new(OcrTable {
        whole_lines: get("WholeLines").into_iter().collect(),
        whole_words: Replacer::new(&get("WholeWords"), |alts| format!(r"(?m)(\b|^)(?:{alts})(\b|$)")),
        begin_lines: Replacer::new(&get("BeginLines"), |alts| format!(r"(?m)^(?:{alts})")),
        end_lines: Replacer::new(&get("EndLines"), |alts| format!(r"(?m)(?:{alts})$")),
        partial_lines: Replacer::new(&get("PartialLines"), |alts| {
            format!(r"(?m)(?:(?<=\s)|^|\b)(?:{alts})(?:(?=\s)|$|\b)")
        }),
        partial_words_always: get("PartialWordsAlways"),
    });
    built.insert(code3.to_string(), table.clone());
    Some(table)
}
