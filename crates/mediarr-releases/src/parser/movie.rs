//! Film release titles: Radarr's `Parser.ParseMovieTitle` and the helpers around it.

use super::common::{
    CLEAN_TORRENT_SUFFIX, WEBSITE_POSTFIX, WEBSITE_PREFIX, has_letter_or_digit, is_password_yenc, non_blank,
    parse_int, parse_long, re, re_list, remove_accent, remove_file_extension, reverse_title, trim_chars,
};
use super::group::radarr_release_group;
use super::language::radarr_languages;
use super::model::ParsedMovie;
use super::netre::{CS, Caps, I, IX};
use super::quality::{parse_quality, parse_quality_name};
use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::quality::QualityModel;

macro_rules! edition {
    () => {
        r"\(?\b(?<edition>(((Recut.|Extended.|Ultimate.)?(Director.?s|Collector.?s|Theatrical|Ultimate|Extended|Despecialized|(Special|Rouge|Final|Assembly|Imperial|Diamond|Signature|Hunter|Rekall)(?=(.(Cut|Edition|Version)))|\d{2,3}(th)?.Anniversary)(?:.(Cut|Edition|Version))?(.(Extended|Uncensored|Remastered|Unrated|Uncut|Open.?Matte|IMAX|Fan.?Edit))?|((Uncensored|Remastered|Unrated|Uncut|Open?.Matte|IMAX|Fan.?Edit|Restored|Encore|Redux|((2|3|4)in1))))))\b\)?"
    };
}

re!(REPORT_EDITION, I, concat!(r"^.+?", edition!()));
re!(HARDCODED_SUBS, IX, r"\b((?<hcsub>(\w+(?<!SOFT|MULTI|HORRIBLE)SUBS?))|(?<hc>(HC|SUBBED)))\b");

re_list!(
    REPORT_MOVIE_TITLE,
    [
        // Anime [Subgroup] with the year in parentheses: [Sub] Title 1993 (1993) [VHS].
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)(?<title>(?![(\[]).+?)\s*\((?<year>(1(8|9)|20)\d{2})\).*?(?<hash>\[\w{8}\])?(?:$|\.)"
        ),
        // Anime [Subgroup] and year.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)(?<title>(?![(\[]).+?)?(?:(?:[-_\W](?<![)\[!]))*(?<year>(1(8|9)|20)\d{2}(?!p|i|x|\d+|\]|\W\d+)))+.*?(?<hash>\[\w{8}\])?(?:$|\.)"
        ),
        // Anime [Subgroup], no year, versioned title, hash.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)(?<title>(?![(\[]).+?)((v)(?:\d{1,2})(?:([-_. ])))(\[.*)?(?:[\[(][^])])?.*?(?<hash>\[\w{8}\])(?:$|\.)"
        ),
        // Anime [Subgroup], no year, information in two sets of brackets, hash.
        (I, r"^(?:\[(?<subgroup>.+?)\][-_. ]?)(?<title>(?![(\[]).+?)(\[.*).*?(?<hash>\[\w{8}\])(?:$|\.)"),
        // Anime [Subgroup], no year, information in parentheses or brackets, hash.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)(?<title>(?![(\[]).+)(?:[\[(][^])]).*?(?<hash>\[\w{8}\])(?:$|\.)"
        ),
        // German and TrueFrench tracker formats (missing year and more).
        (
            I,
            concat!(
                r"^(?<title>(?![(\[]).+?)((\W|_))(",
                edition!(),
                r".{1,3})?(?:(?<!(19|20)\d{2}.*?)(?<!(?:Good|The)[_ .-])(German|TrueFrench))(.+?)(?=((19|20)\d{2}|$))(?<year>(19|20)\d{2}(?!p|i|\d+|\]|\W\d+))?(\W+|_|$)(?!\\)"
            )
        ),
        // Special, Despecialized and other editions: Mission.Impossible.3.Special.Edition.2011.
        (
            I,
            concat!(
                r"^(?<title>(?![(\[]).+?)?(?:(?:[-_\W](?<![)\[!]))*",
                edition!(),
                r".{1,3}(?<year>(1(8|9)|20)\d{2}(?!p|i|\d+|\]|\W\d+)))+(\W+|_|$)(?!\\)"
            )
        ),
        // The usual format: Mission.Impossible.3.2011.
        (
            I,
            r"^(?<title>(?![(\[]).+?)?(?:(?:[-_\W](?<![)\[!]))*(?<year>(1(8|9)|20)\d{2}(?!p|i|(1(8|9)|20)\d{2}|\]|\W+(1(8|9)|20)\d{2})))+(\W+|_|$)(?!\\)"
        ),
        // PassThePopcorn torrent names: Star.Wars[PassThePopcorn].
        (I, r"^(?<title>.+?)?(?:(?:[-_\W](?<![()\[!]))*(?<year>(\[\w *\])))+(\W+|_|$)(?!\\)"),
        // The year in square brackets.
        (
            I,
            r"^(?<title>(?![(\[]).+?)?(?:(?:[-_\W](?<![)!]))*(?<year>(1(8|9)|20)\d{2}(?!p|i|\d+|\W\d+)))+(\W+|_|$)(?!\\)"
        ),
        // The last resort, for films with ( or [ in their title.
        (
            I,
            r"^(?<title>.+?)?(?:(?:[-_\W](?<![)\[!]))*(?<year>(1(8|9)|20)\d{2}(?!p|i|\d+|\]|\W\d+)))+(\W+|_|$)(?!\\)"
        ),
    ]
);

re_list!(
    REJECT_HASHED_RELEASES,
    [
        (CS, r"^[0-9a-zA-Z]{32}"),
        (CS, r"^[a-z0-9]{24}$"),
        (CS, r"^[A-Z]{11}\d{3}$"),
        (CS, r"^[a-z]{12}\d{3}$"),
        (CS, r"^Backup_\d{5,}S\d{2}-\d{2}$"),
        (CS, r"^123$"),
        (I, r"^abc$"),
        (I, r"^abc[-_. ]xyz"),
        (I, r"^b00bs$"),
    ]
);

// Radarr's pattern for folders named with the year first: (1995) Movie Name.
re!(
    REPORT_MOVIE_FOLDER,
    CS,
    r"^(?:(?:[-_\W](?<![)!]))*(?<year>(19|20)\d{2}(?!p|i|\d+|\W\d+)))+(\W+|_|$)(?<title>.+?)?$"
);
re!(BRACKETED_YEAR_FIRST, CS, r"^[\(\[](19|20)\d{2}[\)\]]");

re!(REVERSED_TITLE, CS, r"(?:^|[-._ ])(p027|p0801)[-._ ]");
re!(ALTERNATIVE_TITLE, I, r"[ ]+(?:AKA|\/)[ ]+");
re!(BRACKETED_ALTERNATIVE_TITLE, I, r"(.*) \([ ]*AKA[ ]+(.*)\)");
re!(NORMALIZE_ALTERNATIVE_TITLE, I, r"[ ]+(?:A\.K\.A\.)[ ]+");
re!(
    NORMALIZE,
    I,
    r"((?:\b|_)(?<!^|[^a-zA-Z0-9_']\w[^a-zA-Z0-9_'])([aà](?!$|[^a-zA-Z0-9_']\w[^a-zA-Z0-9_'])|an|the|and|or|of)(?!$)(?:\b|_))|\W|_"
);
re!(REPORT_IMDB_ID, I, r"(?<imdbid>tt\d{7,8})");
re!(REPORT_TMDB_ID, I, r"tmdb(id)?-(?<tmdbid>\d+)");
re!(
    SIMPLE_TITLE,
    I,
    r"(?:(480|540|576|720|1080|2160)[ip]|[xh][\W_]?26[456]|DD\W?5\W1|[<>?*]|848x480|1280x720|1920x1080|3840x2160|4096x2160|(8|10)b(it)?|10-bit)\s*?(?![a-b0-9])"
);
re!(SIMPLE_RELEASE_TITLE, I, r"\s*(?:[<>?*|])");
re!(CLEAN_QUALITY_BRACKETS, I, r"\[[a-z0-9 ._-]+\]$");
re!(SPECIAL_CHAR, CS, r"(\&|\:|\\|\/)+");
re!(PUNCTUATION, CS, r"[^\w\s]");
re!(ARTICLE_WORD, I, r"^(a|an|the)\s");
re!(SPECIAL_EPISODE_WORD, I, r"\b(part|special|edition|christmas)\b\s?");
re!(DUPLICATE_SPACES, CS, r"\s{2,}");
re!(REQUEST_INFO, CS, r"^(?:\[.+?\])+");

/// What Radarr reads from a film release title.
#[derive(Debug, Clone)]
pub(crate) struct MovieParse {
    pub movie: ParsedMovie,
    /// The title without its extension, as Radarr keeps it (`ReleaseTitle`).
    pub release_title: String,
    pub quality: QualityModel,
    pub languages: Vec<Language>,
    pub release_group: Option<String>,
    pub release_hash: Option<String>,
    pub hardcoded_subs: Option<String>,
}

fn validate(title: &str) -> bool {
    if is_password_yenc(title) || !has_letter_or_digit(title) {
        return false;
    }
    let without_extension = remove_file_extension(ReleaseKind::Movie, title);
    !REJECT_HASHED_RELEASES.iter().any(|r| r.is_match(&without_extension))
}

/// Radarr's `ParseMovieTitle`.
pub(crate) fn parse_movie_title(original_title: &str) -> Option<MovieParse> {
    if !validate(original_title) {
        return None;
    }
    let title = if REVERSED_TITLE.is_match(original_title) {
        reverse_title(ReleaseKind::Movie, original_title)
    } else {
        original_title.to_string()
    };

    let release_title = remove_file_extension(ReleaseKind::Movie, &title);
    let release_title = trim_chars(&release_title, &['-', '_']).replace('【', "[").replace('】', "]");

    let simple_title = SIMPLE_TITLE.replace(&release_title, "");
    let simple_title = WEBSITE_PREFIX.replace(&simple_title, "");
    let simple_title = WEBSITE_POSTFIX.replace(&simple_title, "");
    let simple_title = CLEAN_TORRENT_SUFFIX.replace(&simple_title, "");
    let simple_title = CLEAN_QUALITY_BRACKETS.replace_with(&simple_title, |caps| {
        if parse_quality_name(ReleaseKind::Movie, caps.whole().text).quality.id != 0 {
            String::new()
        } else {
            caps.whole().text.to_string()
        }
    });

    // A folder name is not told apart from a release name here: the folder pattern is for
    // names that open with a bracketed year or say nothing of a quality.
    let folder = (BRACKETED_YEAR_FIRST.is_match(&simple_title)
        || parse_quality_name(ReleaseKind::Movie, &title).quality.id == 0)
        .then_some(&*REPORT_MOVIE_FOLDER);

    for regex in REPORT_MOVIE_TITLE.iter().chain(folder) {
        let Some(found) = regex.captures(&simple_title) else {
            continue;
        };
        let Some(mut movie) = parse_match(&found) else {
            continue;
        };

        // A site's name in front says nothing about the film, and reads as a language or a
        // part of the title.
        let simple_release_title = SIMPLE_RELEASE_TITLE.replace(&release_title, "");
        let mut simple_release_title = WEBSITE_PREFIX.replace(&simple_release_title, "");
        let title_group = found.get("title");
        let replace_with = match title_group {
            Some(group) => group.text.to_string(),
            None => movie.primary_title().to_string(),
        };
        if !replace_with.trim().is_empty() {
            let stand_in = if replace_with.contains('.') { "A.Movie" } else { "A Movie" };
            match title_group {
                Some(group) => {
                    // The offsets are those of the cleaned title. Where more was removed
                    // from that one, the title stands elsewhere here, or not at all.
                    let at = if simple_release_title.get(group.start..group.end) == Some(group.text) {
                        Some(group.start)
                    } else {
                        simple_release_title.find(group.text)
                    };
                    if let Some(at) = at {
                        simple_release_title.replace_range(at..at + group.text.len(), stand_in);
                    }
                }
                None => simple_release_title = simple_release_title.replace(&replace_with, stand_in),
            }
        }

        let mut release_group = radarr_release_group(&simple_release_title);
        if let Some(subgroup) = found.get("subgroup").and_then(|g| non_blank(g.text)) {
            release_group = Some(subgroup);
        }
        let hardcoded_subs = parse_hardcoded_subs(&title);
        let language_title = match release_group.as_deref().filter(|g| !g.trim().is_empty()) {
            Some(group) => simple_release_title.replace(group, "RlsGrp"),
            None => simple_release_title.clone(),
        };
        let languages = radarr_languages(&language_title);
        let quality = parse_quality(ReleaseKind::Movie, &title);
        if movie.edition.is_none() {
            movie.edition = parse_edition(&simple_release_title);
        }
        let release_hash = found.get("hash").and_then(|hash| {
            let value = trim_chars(hash.text, &['[', ']']);
            if value == "1280x720" { None } else { non_blank(value) }
        });
        movie.original_title = Some(original_title.to_string());
        movie.imdb_id = parse_imdb_id(&simple_release_title);
        movie.tmdb_id = parse_tmdb_id(&simple_release_title);
        movie.simple_release_title = simple_release_title;
        return Some(MovieParse {
            movie,
            release_title,
            quality,
            languages,
            release_group,
            release_hash,
            hardcoded_subs,
        });
    }
    None
}

/// `ParseMovieMatchCollection`.
fn parse_match(found: &Caps<'_, '_>) -> Option<ParsedMovie> {
    let title = found.get("title")?;
    if title.text == "(" {
        return None;
    }
    let name = title.text.replace('_', " ");
    let name = NORMALIZE_ALTERNATIVE_TITLE.replace(&name, " AKA ");
    let name = REQUEST_INFO.replace(&name, "");
    let name = trim_chars(&name, &[' ']).to_string();

    // Dots between single letters are acronyms (S.H.I.E.L.D.) and stay.
    let parts: Vec<&str> = name.split('.').collect();
    let mut movie_name = String::new();
    let mut previous_acronym = false;
    for (n, part) in parts.iter().enumerate() {
        let next_part = parts.get(n + 1).copied().unwrap_or("");
        let lower = part.to_lowercase();
        let is_number = |s: &str| parse_int(s).is_some();
        let single_letter = part.chars().count() == 1
            && lower != "a"
            && !is_number(part)
            && (previous_acronym || n < parts.len() - 1)
            && (previous_acronym || next_part.chars().count() != 1 || !is_number(next_part));
        let article = lower == "a" && (previous_acronym || next_part.chars().count() == 1);
        if single_letter || article || lower == "dr" {
            movie_name.push_str(part);
            movie_name.push('.');
            previous_acronym = true;
        } else {
            if previous_acronym {
                movie_name.push(' ');
                previous_acronym = false;
            }
            movie_name.push_str(part);
            movie_name.push(' ');
        }
    }
    let movie_name = trim_chars(&movie_name, &[' ']).to_string();

    let year = parse_int(found.value("year")).filter(|y| *y != 0);
    let edition = found.get("edition").map(|e| e.text.replace('.', " "));

    let mut titles = vec![movie_name.clone()];
    let unbracketed = BRACKETED_ALTERNATIVE_TITLE.replace(&movie_name, "$1 AKA $2");
    titles.extend(
        ALTERNATIVE_TITLE
            .split(&unbracketed)
            .into_iter()
            .filter(|alt| !alt.trim().is_empty() && *alt != movie_name),
    );

    Some(ParsedMovie { titles, year, edition, ..ParsedMovie::default() })
}

/// `ParseImdbId`: an IMDb id of 7 or 8 digits.
pub(crate) fn parse_imdb_id(title: &str) -> Option<String> {
    let found = REPORT_IMDB_ID.captures(title)?;
    let id = found.value("imdbid");
    if id.len() == 9 || id.len() == 10 { Some(id.to_string()) } else { None }
}

/// `ParseTmdbId`.
pub(crate) fn parse_tmdb_id(title: &str) -> Option<i64> {
    let found = REPORT_TMDB_ID.captures(title)?;
    parse_int(found.value("tmdbid")).map(i64::from).filter(|id| *id != 0)
}

/// `ParseEdition`.
pub(crate) fn parse_edition(title: &str) -> Option<String> {
    let found = REPORT_EDITION.captures(title)?;
    non_blank(found.value("edition")).map(|e| e.replace('.', " "))
}

/// `ParseHardcodeSubs`: the last hardcoded subtitle marker of the title.
pub(crate) fn parse_hardcoded_subs(title: &str) -> Option<String> {
    let found = HARDCODED_SUBS.captures_all(title).pop()?;
    if let Some(hcsub) = found.get("hcsub") {
        return Some(hcsub.text.to_string());
    }
    if found.ok("hc") {
        return Some("Generic Hardcoded Subs".to_string());
    }
    None
}

/// `ReplaceGermanUmlauts`.
fn replace_german_umlauts(text: &str) -> String {
    text.replace('ä', "ae")
        .replace('ö', "oe")
        .replace('ü', "ue")
        .replace('Ä', "Ae")
        .replace('Ö', "Oe")
        .replace('Ü', "Ue")
        .replace('ß', "ss")
}

/// `CleanMovieTitle`: the title as Radarr compares it.
pub(crate) fn clean_movie_title(title: &str) -> String {
    if title.trim().is_empty() || parse_long(title).is_some() {
        return title.to_string();
    }
    let normalized = NORMALIZE.replace(title, "").to_lowercase();
    remove_accent(&replace_german_umlauts(&normalized))
}

/// `NormalizeMovieTitle`.
pub(crate) fn normalize_movie_title(title: &str) -> String {
    let title = SPECIAL_EPISODE_WORD.replace(title, "");
    let title = PUNCTUATION.replace(&title, " ");
    let title = DUPLICATE_SPACES.replace(&title, " ");
    title.trim().to_lowercase()
}

/// Radarr's `NormalizeTitle`.
pub(crate) fn normalize_title(title: &str) -> String {
    let title = PUNCTUATION.replace(title, "");
    let title = ARTICLE_WORD.replace(&title, "");
    let title = DUPLICATE_SPACES.replace(&title, " ");
    let title = SPECIAL_CHAR.replace(&title, "");
    title.trim().to_lowercase()
}
