//! The terms of release profiles: a Perl-style `/pattern/flags` regular expression, or else a
//! piece of text found anywhere in the title without regard to case (upstream's
//! `TermMatcherService`, `PerlRegexFactory`, `RegexTermMatcher` and
//! `CaseInsensitiveTermMatcher`).

use std::sync::Arc;

use mediarr_indexers::cardigann::regexes;

use crate::profiles::{PreferredTerm, ReleaseProfile};

/// A term ready to be matched.
#[derive(Debug, Clone)]
pub enum TermMatcher {
    Regex(Arc<regexes::Regex>),
    Text { original: String, lowered: String },
}

/// Splits `/pattern/flags`. The whole term must have this shape; anything else is text.
fn perl_parts(term: &str) -> Option<(&str, &str)> {
    let rest = term.strip_prefix('/')?;
    let end = rest.rfind('/')?;
    let (pattern, flags) = (&rest[..end], &rest[end + 1..]);
    flags.chars().all(|c| c.is_ascii_lowercase()).then_some((pattern, flags))
}

impl TermMatcher {
    /// The matcher of a term. A `/regex/` term with a flag other than `i`, `m`, `s`, `x` and
    /// `n`, or a pattern that does not compile, is refused.
    pub fn new(term: &str) -> Result<Self, String> {
        let Some((pattern, flags)) = perl_parts(term) else {
            return Ok(TermMatcher::Text { original: term.to_string(), lowered: term.to_lowercase() });
        };
        let mut inline = String::new();
        for flag in flags.chars() {
            match flag {
                'i' | 'm' | 's' | 'x' => {
                    if !inline.contains(flag) {
                        inline.push(flag);
                    }
                }
                // Explicit capture only changes which groups capture; a match is the same.
                'n' => {}
                other => return Err(format!("unknown or unsupported regular expression flag: {other}")),
            }
        }
        let full = if inline.is_empty() { pattern.to_string() } else { format!("(?{inline}){pattern}") };
        regexes::compile(&full)
            .map(TermMatcher::Regex)
            .map_err(|e| format!("{term} is not a valid regular expression: {e}"))
    }

    pub fn is_match(&self, value: &str) -> bool {
        match self {
            TermMatcher::Regex(re) => re.is_match(value).unwrap_or(false),
            TermMatcher::Text { lowered, .. } => value.to_lowercase().contains(lowered.as_str()),
        }
    }

    /// What matched: the matched text of a regular expression, the term itself for text.
    pub fn matching_term(&self, value: &str) -> Option<String> {
        match self {
            TermMatcher::Regex(re) => re.find(value).ok().flatten().map(|m| m.as_str().to_string()),
            TermMatcher::Text { original, lowered } => {
                value.to_lowercase().contains(lowered.as_str()).then(|| original.clone())
            }
        }
    }
}

/// Checks a term before it is stored: an empty term, or a `/regex/` that does not compile,
/// is refused.
pub fn check_term(term: &str) -> Result<(), String> {
    if term.trim().is_empty() {
        return Err("a term cannot be empty".into());
    }
    TermMatcher::new(term).map(|_| ())
}

/// Whether the term matches the value. A term that does not compile matches nothing.
pub fn is_match(term: &str, value: &str) -> bool {
    TermMatcher::new(term).is_ok_and(|m| m.is_match(value))
}

/// What of the value the term matched.
pub fn matching_term(term: &str, value: &str) -> Option<String> {
    TermMatcher::new(term).ok().and_then(|m| m.matching_term(value))
}

/// The terms of a list found in the value.
pub fn contains_any(terms: &[String], value: &str) -> Vec<String> {
    terms.iter().filter(|t| is_match(t, value)).cloned().collect()
}

/// The preferred terms of the enabled profiles the title matches, with their scores.
pub fn preferred_matches<'p>(profiles: &'p [ReleaseProfile], title: &str) -> Vec<&'p PreferredTerm> {
    profiles
        .iter()
        .filter(|p| p.enabled)
        .flat_map(|p| p.preferred.iter())
        .filter(|t| is_match(&t.term, title))
        .collect()
}

/// The sum of the scores of the preferred terms the title matches.
pub fn preferred_score(profiles: &[ReleaseProfile], title: &str) -> i32 {
    preferred_matches(profiles, title).iter().map(|t| t.score).sum()
}

/// The text the preferred terms matched, for the `{Preferred Words}` naming token: only of
/// profiles that include them when renaming.
pub fn preferred_words(profiles: &[ReleaseProfile], title: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for profile in profiles.iter().filter(|p| p.enabled && p.include_preferred_when_renaming) {
        for term in &profile.preferred {
            if let Some(found) = matching_term(&term.term, title)
                && !words.contains(&found)
            {
                words.push(found);
            }
        }
    }
    words
}
