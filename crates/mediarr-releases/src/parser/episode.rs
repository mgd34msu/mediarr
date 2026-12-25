//! Episode release titles: Sonarr's `Parser.ParseTitle` and the helpers around it.

use std::sync::LazyLock;

use chrono::{Datelike, Days, NaiveDate, Utc};
use unicode_normalization::UnicodeNormalization;

use super::common::{
    CLEAN_TORRENT_SUFFIX, WEBSITE_POSTFIX, WEBSITE_PREFIX, contains_ignore_case, has_letter_or_digit,
    is_password_yenc, media_extensions, parse_int, parse_long, re, re_list, remove_accent,
    remove_file_extension, reverse_title, tail_from, trim_chars,
};
use super::group::sonarr_release_group;
use super::language::sonarr_languages;
use super::model::{ParsedEpisode, SeriesTitleInfo};
use super::netre::{CS, Caps, I, NetRegex};
use super::quality::{parse_quality, parse_quality_name};
use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::quality::QualityModel;

/// Sonarr's `PreSubstitutionRegex`: rewrites of titles that do not follow the usual patterns.
pub(crate) static PRE_SUBSTITUTION: LazyLock<Vec<(NetRegex, &'static str)>> = LazyLock::new(|| {
    [
        // Korean series without a season number: S01Exxx, without the air date.
        (r"\.E(\d{2,4})\.\d{6}\.(.*-(F1RST|NEXT))$", ".S01E$1.$2"),
        // Chinese anime with English and Chinese titles: drop the Chinese title.
        (
            r"^\[(?:(?<subgroup>[^\]]+?)(?:[一-鿌]+)?)\]\[(?<title>[^\]]+?)(?:\s(?<chinesetitle>[一-鿌][^\]]*?))\]\[(?:(?:[一-鿌]+?)?(?<episode>\d{1,4})(?:[一-鿌]+?)?)\]",
            "[${subgroup}] ${title} - ${episode} - ",
        ),
        // LoliHouse, ZERO, Lilith-Raws, Skymoon-Raws and orion origin releases: bracket them.
        (
            r"^\[(?<subgroup>[^\]]*?(?:LoliHouse|ZERO|Lilith-Raws|Skymoon-Raws|orion origin)[^\]]*?)\](?<title>[^\[\]]+?)(?: - (?<episode>[0-9-]+)\s*|\[第?(?<episode>[0-9]+(?:-[0-9]+)?)话?(?:END|完)?\])\[",
            "[${subgroup}][${title}][${episode}][",
        ),
        // Chinese anime with extra brackets and separators and an S0x season: Sx.
        (
            r"^\[(?<subgroup>[^\]]+)\](?:\s?★[^\[ -]+\s?)?\[?(?:(?<chinesetitle>(?=[^\]]*?[一-鿌])[^\]]*?)(?:\]\[|\s*[_/·]\s*)){0,2}(?<title>[^\[\]]+?)(?:\s(?:S?(?<!\d+)((0)(?<season>\d)|(?<season>[1-9]\d))(?!\d+)))\]?(?:\[\d{4}\])?\[第?(?<episode>[0-9]+(?:-[0-9]+)?)(?:话|集)?(?: ?END|完| ?Fin)?\]",
            "[${subgroup}] ${title} S${season} - ${episode} ",
        ),
        // Chinese and English titles in one bracket without a separator.
        (
            r"^\[(?<subgroup>[^\]]+)\]\[(?<chinesetitle>(?<![^a-zA-Z0-9])[^a-zA-Z0-9]+)(?<title>[^\]]+?)\](?:\[\d{4}\])?\[第?(?<episode>[0-9]+(?:-[0-9]+)?)(?:话|集)?(?: ?END|完| ?Fin)?\]",
            "[${subgroup}] ${title} - ${episode} ",
        ),
        // Chinese season packs that may not have the whole season: the episodes they name.
        (
            r"^\[(?<subgroup>[^\]]+)\](?:\s?★[^\[ -]+\s?)?\[?(?:(?<chinesetitle>(?=[^\]]*?[一-鿌])[^\]]*?)(?:\]\[|\s*[_/·]\s*)){0,2}(?<title>[^\]]+?)\]?(?:\[\d{4}\])?\[(?:第|全)?(?<episode>[0-9]{1,4}-[0-9]{1,4})(?:话|集)?\](?:\[(?<language>.+?)\+.+?\])[_. ](?<title>.+?)S(?<season>[0-9]{1,2})(?<rest>.+?)$",
            "${title}S${season}E${episode}.${language}${rest}",
        ),
        // Chinese season packs that have the whole season.
        (
            r"^\[(?<subgroup>[^\]]+)\](?:\s?★[^\[ -]+\s?)?\[?(?:(?<chinesetitle>(?=[^\]]*?[一-鿌])[^\]]*?)(?:\]\[|\s*[_/·]\s*)){0,2}(?<title>[^\]]+?)\]?(?:\[\d{4}\])?\[(?:全)?(?<episode>[0-9]{1,4})(?:话|集)?\](?:\[(?<language>.+?)\+.+?\])[_. ](?<title>.+?)S(?<season>[0-9]{1,2})(?<rest>.+?)$",
            "${title}S${season}.${language}${rest}",
        ),
        // Chinese anime with extra brackets and separators.
        (
            r"^\[(?<subgroup>[^\]]+)\](?:\s?★[^\[ -]+\s?)?\[?(?:(?<chinesetitle>(?=[^\]]*?[一-鿌])[^\]]*?)(?:\]\[|\s*[_/·]\s*)){0,2}(?<title>[^\]]+?)\]?(?:\[\d{4}\])?\[第?(?<episode>[0-9]{1,4}(?:-[0-9]{1,4})?)(?:话|集)?(?: ?END|完| ?Fin)?\]",
            "[${subgroup}] ${title} - ${episode} ",
        ),
        // Chinese title / English title with an S0x season: Sx.
        (
            r"^\[(?<subgroup>[^\]]+)\](?:\s)(?:(?<chinesetitle>(?=[^\]]*?[一-鿌])[^\]]*?)(?:\s/\s))(?<title>[^\[\]]+?)(?:\s(?:S?(?<!\d+)((0)(?<season>\d)|(?<season>[1-9]\d))(?!\d+)))(?:[- ]+)(?<episode>[0-9]+(?:-[0-9]+)?)话?(?:END|完)?",
            "[${subgroup}] ${title} S${season} - ${episode} ",
        ),
        // English title / Chinese title.
        (
            r"^\[(?<subgroup>[^\]]+)\](?:\s)(?:(?<title>[^\]]+?)(?:\s/\s))(?<chinesetitle>(?=[^\]]*?[一-鿌])[^\]]*?)(?:[- ]+)(?<episode>[0-9]+(?:-[0-9]+)?(?![a-z]))话?(?:END|完)?",
            "[${subgroup}] ${title} - ${episode} ",
        ),
        // Chinese title / English title.
        (
            r"^\[(?<subgroup>[^\]]+)\](?:\s)(?:(?<chinesetitle>(?=[^\]]*?[一-鿌])[^\]]*?)(?:\s/\s))(?<title>[^\]]+?)(?:[- ]+)(?<episode>[0-9]+(?:-[0-9]+)?(?![a-z]))话?(?:END|完)?",
            "[${subgroup}] ${title} - ${episode} ",
        ),
        // GM-Team releases with many square brackets.
        (
            r"^\[(?<subgroup>[^\]]+)\](?:(?<chinesubgroup>\[(?=[^\]]*?[一-鿌])[^\]]*\])+)\[(?<title>[^\]]+?)\](?<junk>\[[^\]]+\])*\[(?<episode>[0-9]+(?:-[0-9]+)?)( END| Fin)?\]",
            "[${subgroup}] ${title} - ${episode} ",
        ),
        // Chinese title | English title.
        (
            r"^\[(?<subgroup>[^\]]+)\](?:\s)(?:(?<chinesetitle>(?=[^\]]*?[一-鿌])[^\]]*?)(?:\s\|\s))(?<title>[^\]]+?)(?:[- ]+)(?<episode>[0-9]+(?:-[0-9]+)?(?![a-z]))话?(?:END|完)?",
            "[${subgroup}] ${title} - ${episode} ",
        ),
        // Spanish releases with the information in brackets.
        (r"^(?<title>.+?(?=[ ._-]\()).+?\((?<year>\d{4})\/(?<info>S[^\/]+)", "${title} (${year}) - ${info} "),
    ]
    .into_iter()
    .map(|(pattern, replacement)| (NetRegex::new(pattern, I), replacement))
    .collect()
});

re_list!(
    REPORT_TITLE,
    [
        // Daily episode with the year in the series title and the air time after the date (Plex DVR).
        (
            I,
            r"^^(?<title>.+?\((?<titleyear>\d{4})\))[-_. ]+(?<airyear>19[4-9]\d|20\d\d)(?<sep>[-_]?)(?<airmonth>0\d|1[0-2])\k<sep>(?<airday>[0-2]\d|3[01])[-_. ]\d{2}[-_. ]\d{2}[-_. ]\d{2}"
        ),
        // Daily episodes without a title (2018-10-12, 20181012).
        (
            I,
            r"^(?<airyear>19[6-9]\d|20\d\d)(?<sep>[-_]?)(?<airmonth>0\d|1[0-2])\k<sep>(?<airday>[0-2]\d|3[01])(?!\d)"
        ),
        // Multi-part episodes without a title (S01E05.S01E06).
        (I, r"^(?:\W*S(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?!\d+))(?:e{1,2}(?<episode>\d{1,3}(?!\d+)))+){2,}"),
        // Multi-part episodes without a title (1x05.1x06).
        (I, r"^(?:\W*(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?!\d+))(?:x{1,2}(?<episode>\d{1,3}(?!\d+)))+){2,}"),
        // Episodes without a title, multi (S01E04E05, 1x04x05).
        (
            I,
            r"^(?:S?(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?!\d+))(?:(?:[-_]|[ex]){1,2}(?<episode>\d{2,3}(?!\d+))){2,})"
        ),
        // Split episodes (S01E05a, S01E05b).
        (
            I,
            r"^(?<title>.+?)(?:S?(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?!\d+))(?:(?:[-_ ]?[ex])(?<episode>\d{2,3}(?!\d+))(?<splitepisode>[a-d])(?:[ _.])))"
        ),
        // Episodes without a title, single (S01E05, 1x05).
        (
            I,
            r"^(?:S?(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?!\d+))(?:(?:[-_ ]?[ex])(?<episode>\d{2,3}(?!\d+))))"
        ),
        // Anime: [SubGroup] Title Absolute (Season+Episode).
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\](?:_|-|\s|\.)?)(?<title>.+?)[-_. ]+(?<absoluteepisode>(?<!\d+)\d{2,3}(\.\d{1,2})?(?!\d+))(?:[-_. ])+\((?:S(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:(?:[ex]|\W[ex]){1,2}(?<episode>\d{2}(?!\d+))))(?:v\d+)?(?:\)(?!\d+)).*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: [SubGroup] Title Absolute - Season+Episode.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\](?:_|-|\s|\.)?)(?<title>.+?)[-_. ]+(?<absoluteepisode>(?<!\d+)\d{2,3}(\.\d{1,2})?(?!\d+))(?:[-_. ](?<![()\[!]))+(?:S(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:(?:[ex]|\W[ex]){1,2}(?<episode>\d{2}(?!\d+))))(?:v\d+)?(?:[_. ](?!\d+)).*?(?<hash>[(\[][0-9A-F]{8}[)\]])$"
        ),
        // Anime: [SubGroup] Title Season+Episode.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\](?:_|-|\s|\.)?)(?<title>.+?)(?:[-_\W](?<![()\[!]))+(?:S?(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:(?:[ex]|\W[ex]){1,2}(?<episode>\d{2}(?!\d+)))+)(?:v\d+)?(?:[_. ](?!\d+)).*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: [SubGroup] Title Episode Absolute ([SubGroup] Series Title Episode 01).
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)(?<title>.+?)[-_. ]+?(?:Episode)(?:[-_. ]+(?<absoluteepisode>(?<!\d+)\d{2,3}(\.\d{1,2})?(?!\d+)))+.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: [SubGroup] Title Absolute + Season+Episode.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\](?:_|-|\s|\.)?)(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+(?<absoluteepisode>\d{2,3}(\.\d{1,2})?))+(?:_|-|\s|\.)+(?:S?(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:(?:\-|[ex]|\W[ex]){1,2}(?<episode>\d{2}(?!\d+)))+).*?(?<hash>[(\[][0-9A-F]{8}[)\]])?(?:$|\.)"
        ),
        // Anime: [SubGroup] Title Season+several episodes, with or without absolute numbers
        // (S04E01-16).
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\](?:_|-|\s|\.)?)(?<title>.+?)(?:[-_\W](?<![()\[!]))+(?:S?(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:(?:\-|[ex]|\W[ex]){1,2}(?<episode>\d{2}(?!\d+))){2,})(?:(?:_|-|\s|\.)+(?<absoluteepisode>(?<!\d+)\d{2,3}(\.\d{1,2})?(?!\d+|\-[a-z])))*.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: [SubGroup] Title Season+Episode + Absolute.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\](?:_|-|\s|\.)?)(?<title>.+?)(?:[-_\W](?<![()\[!]))+(?:S?(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:(?:\-|[ex]|\W[ex]){1,2}(?<episode>\d{2}(?!\d+))))(?:(?:_|-|\s|\.)+(?<absoluteepisode>(?<!\d+)\d{2,3}(\.\d{1,2})?(?!\d+|\-[a-z])))+.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: [SubGroup] Title with a trailing number, absolute batch separated by a tilde.
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>.+?[^-]+?)(?:(?<![-_. ]|\b[0]\d+) - )[-_. ]?(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+))\s?~\s?(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+))(?:[-_. ]+(?<special>special|ova|ovd))?.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?(?:$|\.mkv)"
        ),
        // Anime: [SubGroup] Title with the season in brackets, absolute.
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>[^-]+?)[_. ]+?\(Season[_. ](?<season>\d+)\)[-_. ]+?(?:[-_. ]?(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+)))+(?:[-_. ]+(?<special>special|ova|ovd))?.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?(?:$|\.mkv)"
        ),
        // Anime: [SubGroup] Title with a trailing 3-digit number and a sub title - absolute.
        (
            I,
            r"^\[(?<subgroup>[^\]]+?)\][-_. ]?(?<title>[^]]+?)(?:[-_. ]{3}?(?<absoluteepisode>\d{2}(\.\d{1,2})?(?!-?\d+|-[a-z]+)))+(?:[-_. ]+(?<special>special|ova|ovd))?.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?(?:$|\.mkv)"
        ),
        // Anime: [SubGroup] Multi-season pack (S01-S04).
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>.+?)[-_. ]+S(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))(?:(?:-S?|[-_. ]{1,3}S)(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))){1,}"
        ),
        // Anime: [SubGroup] Partial season pack (S03 Part 2).
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>.+?)(?:\W+S(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))\W+(?:(?:(?:Part|Vol)\W?|(?<!\d+\W+)e|p)(?<seasonpart>\d{1,2}(?!\d+)))+)"
        ),
        // Anime: [SubGroup] Title with a trailing number, absolute.
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>[^-]+?)(?:(?<![-_. ]|\b[0]\d+) - )(?:[-_. ]?(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+)))+(?:[-_. ]+(?<special>special|ova|ovd))?.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?(?:$|\.mkv)"
        ),
        // Anime: [SubGroup] Title with a trailing number, S## (full season).
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>.+?)[-_. ]+(?:S(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?![ex]?\d+))).+?(?:$|\.mkv)"
        ),
        // Anime: [SubGroup] Title with a trailing number, absolute.
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>[^-]+?)(?:(?<![-_. ]|\b[0]\d+)[_ ]+)(?:[-_. ]?(?<absoluteepisode>\d{3}(\.\d{1,2})?(?!\d+|-[a-z]+)))+(?:[-_. ]+(?<special>special|ova|ovd))?.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?(?:$|\.mkv)"
        ),
        // Anime: [SubGroup] Title - Absolute.
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>.+?)(?:(?<!\b[0]\d+))(?:[. ]-[. ](?:EP)?(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+|[-])))+(?:[-_. ]+(?<special>special|ova|ovd))?.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?(?:$|\.mkv)"
        ),
        // Anime: [SubGroup] Title Absolute - Absolute (batches without a full separator).
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>.+?)(?:(?<!\b[0]\d+))(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+|[-]))[. ]-[. ](?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+|[-]))(?:[-_. ]+(?<special>special|ova|ovd))?.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?(?:$|\.mkv)"
        ),
        // Anime: [SubGroup] Title (Season only).
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ])?(?<title>.+?)[-_. ]+?[\[(](?:S|Season|Saison|Series|Stagione|Sezon)[-_. ]?(?<season>\d{1,2}(?![-_. ]?\d+))(?:[-_. )\]]|$)+(?<extras>EXTRAS|SUBPACK)?(?!\\)"
        ),
        // Anime: [SubGroup] Title Absolute.
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>.+?)[-_. ]+\(?(?:[-_. ]?#?(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+|-[a-z]+)))+\)?(?:[-_. ]+(?<special>special|ova|ovd))?.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?(?:$|\.mkv)"
        ),
        // Multi-episode repeated (S01E05 - S01E06).
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+S(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?!\d+))(?:(?:e|[-_. ]e){1,2}(?<episode>\d{1,3}(?!\d+)))+){2,}"
        ),
        // Multi-episode repeated (1x05 - 1x06).
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?!\d+))(?:x{1,2}(?<episode>\d{1,3}(?!\d+)))+){2,}"
        ),
        // Single episodes with a title (S01E05, 1x05) followed by ".5 [SP]".
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+S?(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))(?:[ex]|\W[ex]|_){1,2}(?<episode>\d{2,3}(?!\d+|(?:[ex]|\W[ex]|_|-){1,2}\d+))(?<special>\.5[ .]\[SP\]))"
        ),
        // Single episodes with a title (S01E05, 1x05) and trailing information in slashes.
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+S?(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))(?:[ex]|\W[ex]|_){1,2}(?<episode>\d{2,3}(?!\d+|(?:[ex]|\W[ex]|_|-){1,2}\d+))).+?(?:\[.+?\])(?!\\)"
        ),
        // Anime: Title Season EpisodeNumber + Absolute [SubGroup].
        (
            I,
            r"^(?<title>.+?)(?:[-_\W](?<![()\[!]))+(?:S?(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:(?:[ex]|\W[ex]|-){1,2}(?<episode>(?<!\d+)\d{2}(?!\d+)))+)[-_. (]+?(?:[-_. ]?(?<absoluteepisode>(?<!\d+)\d{3}(\.\d{1,2})?(?!\d+|[pi])))+.+?\[(?<subgroup>.+?)\](?:$|\.mkv)"
        ),
        // Multi-episode with a title (S01E05E06, S01E05-06, S01E05 E06) and trailing information in slashes.
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+S?(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))(?:[ex]|\W[ex]|_){1,2}(?<episode>\d{2,3}(?!\d+))(?:(?:\-|[ex]|\W[ex]|_){1,2}(?<episode>\d{2,3}(?!\d+)))+).+?(?:\[.+?\])(?!\\)"
        ),
        // Anime: Title Absolute [SubGroup] [Hash]? (Series Title Episode 99-100 [RlsGroup] [ABCD1234]).
        (
            I,
            r"^(?<title>.+?)[-_. ]Episode(?:[-_. ]+(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+)))+(?:.+?)\[(?<subgroup>.+?)\].*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: Title Absolute [SubGroup] [Hash].
        (
            I,
            r"^(?<title>.+?)(?:(?:_|-|\s|\.)+(?<absoluteepisode>\d{3}(\.\d{1,2})(?!\d+)))+(?:.+?)\[(?<subgroup>.+?)\].*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: Title Absolute (Year) [SubGroup].
        (
            I,
            r"^(?<title>.+?)[-_. ]+(?<absoluteepisode>(?<!\d+)\d{2}(?!\d+))[-_. ](\(\d{4}\))[-_. ]\[(?<subgroup>.+?)\]"
        ),
        // Anime: Title with a trailing number, absolute and hash.
        (
            I,
            r"^(?<title>[^-]+?)(?:(?<![-_. ]|\b[0]\d+) - )(?:[-_. ]?(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+)))+(?:[-_. ]+(?<special>special|ova|ovd))?.*?(?<hash>[(\[][0-9A-F]{8}[)\]])(?:$|\.mkv)"
        ),
        // Anime: Title Absolute [Hash].
        (
            I,
            r"^(?<title>.+?)(?:(?:_|-|\s|\.)+(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+)))+(?:[-_. ]+(?<special>special|ova|ovd))?[-_. ]+.*?(?<hash>[(\[][0-9A-F]{8}[)\]])$"
        ),
        // Episodes with an air date and a season/episode number: season and episode only.
        (
            I,
            r"^(?<title>.+?)?\W*(?<airdate>\d{4}\W+[0-1][0-9]\W+[0-3][0-9])(?!\W+[0-3][0-9])[-_. ](?:s?(?<season>(?<!\d+)(?:\d{1,2})(?!\d+)))(?:[ex](?<episode>(?<!\d+)(?:\d{1,3})(?!\d+)))"
        ),
        // Episodes with an air date and a season/episode number.
        (
            I,
            r"^(?<title>.+?)?\W*(?<airyear>\d{4})\W+(?<airmonth>[0-1][0-9])\W+(?<airday>[0-3][0-9])(?!\W+[0-3][0-9]).+?(?:s?(?<season>(?<!\d+)(?:\d{1,2})(?!\d+)))(?:[ex](?<episode>(?<!\d+)(?:\d{1,3})(?!\d+)))"
        ),
        // Episodes with an absolute number and an air date (TJET wrestling).
        (
            I,
            r"^(?<title>.+?)?[-_. ](?:e\d{2,3}(?!\d+))[-_. ](?<airyear>\d{4})\W+(?<airmonth>[0-1][0-9])\W+(?<airday>[0-3][0-9])(?!\W+[0-3][0-9]).+?(?:\[[a-z]+\])"
        ),
        // Several titles, then season and episodes after the last (Title1 / Title2 / ... / S1E1-2 of 6).
        (
            I,
            r"^((?<title>.*?)[ ._]\/[ ._])+\(?S(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:\W|_)?E?[ ._]?(?<episode>(?<!\d+)\d{1,2}(?!\d+))(?:-(?<episode>(?<!\d+)\d{1,2}(?!\d+)))?(?:[ ._]of[ ._](?<episodecount>\d{1,2}))?\)?[ ._][\(\[]"
        ),
        // Multi-episode with a title (S01E99-100, S01E05-06).
        (
            I,
            r"^(?<title>.+?)(?:[-_\W](?<![()\[!]))+S(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))E(?<episode>\d{2,3}(?!\d+))(?:-(?<episode>\d{2,3}(?!\d+)))+(?:[-_. ]|$)"
        ),
        // Multi-episode with a title (S01E05-06, S01E05-6).
        (
            I,
            r"^(?<title>.+?)(?:[-_\W](?<![()\[!]))+S(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))E(?<episode>\d{1,2}(?!\d+))(?:-(?<episode>\d{1,2}(?!\d+)))+(?:[-_. ]|$)"
        ),
        // Episodes with a Chinese title and an English title (S01E05, S01E05E06).
        (
            I,
            r"^(?<title>[\u4E00-\u9FCC]+)[_. ](?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+S?(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))(?:[ex]|\W[ex]){1,2}(?<episode>\d{2,3}(?!\d+))(?:(?:\-|[ex]|\W[ex]|_){1,2}(?<episode>\d{2,3}(?!\d+)))*)(?:[-_. ]|$)"
        ),
        // Episodes with a title, single (S01E05, 1x05) and multi (S01E05E06, S01E05-06, S01E05 E06).
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+S?(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))(?:[ex]|\W[ex]){1,2}(?<episode>\d{2,3}(?!\d+))(?:(?:\-|[ex]|\W[ex]|_){1,2}(?<episode>\d{2,3}(?!\d+)))*)(?:[-_. ]|$)"
        ),
        // Episodes with a title and a 4-digit season (S2016E05, S2016E05E06, S2016E05-06).
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+S(?<season>(?<!\d+)(?:\d{4})(?!\d+))(?:e|\We|_){1,2}(?<episode>\d{2,4}(?!\d+))(?:(?:\-|e|\We|_){1,2}(?<episode>\d{2,3}(?!\d+)))*)\W?(?!\\)"
        ),
        // Episodes with a title and a 4-digit season (2016x05, 2016x05x06, 2016x05-06).
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+(?<season>(?<!\d+)(?:\d{4})(?!\d+))(?:x|\Wx){1,2}(?<episode>\d{2,4}(?!\d+))(?:(?:\-|x|\Wx|_){1,2}(?<episode>\d{2,3}(?!\d+)))*)\W?(?!\\)"
        ),
        // Episodes with a title, single (s01.05).
        (
            I,
            r"^(?<title>.+?)(?:[-_\W](?<![()\[!]))+S(?<season>(?<!\d+)(?:\d{2})(?!\d+))(?:\.)(?<episode>\d{2,3}(?!\d+))(?:[-_. ]|$)"
        ),
        // Multi-season pack.
        (
            I,
            r"^(?<title>.+?)(Complete Series)?[-_. ]+(?:S|(?:Season|Saison|Series|Stagione)[_. ])(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))(?:(?:[-_. ]{1}|[-_. ]{3})(?:S|(?:Season|Saison|Series|Stagione)[_. ])?(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))){1,}"
        ),
        // Partial season pack.
        (
            I,
            r"^(?<title>.+?)(?:\W+S(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))\W+(?:(?:(?:Part|Vol)\W?|(?<!\d+\W+)e|p)(?<seasonpart>\d{1,2}(?!\d+)))+)"
        ),
        // Anime: a range of 4-digit absolute numbers (1017-1088).
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)(?<title>.+?)[-_. ]+?\(?(?<absoluteepisode>\d{4}(\.\d{1,2})?(?!\d+))[-](?<absoluteepisode>\d{4}(\.\d{1,2})?(?!\d+))\)?"
        ),
        // Anime: 4-digit absolute number.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)(?<title>.+?)[-_. ]+?(?<absoluteepisode>\d{4}(\.\d{1,2})?(?!\d+))"
        ),
        // Mini-series, season 1, multi-episodes E1-E2.
        (
            I,
            r"^(?<title>.+?)(?:[-._ ][e])(?<episode>\d{2,3}(?!\d+))(?:(?:\-?[e])(?<episode>\d{2,3}(?!\d+)))+"
        ),
        // 5-digit episode number with a title.
        (
            I,
            r"^(?:(?<title>.+?)(?:_|-|\s|\.)+)(?:S?(?<season>(?<!\d+)\d{1,2}(?!\d+)))(?:(?:\-|[ex]|\W[ex]|_){1,2}(?<episode>(?<!\d+)\d{5}(?!\d+)))"
        ),
        // 5-digit multi-episode with a title.
        (
            I,
            r"^(?:(?<title>.+?)(?:_|-|\s|\.)+)(?:S?(?<season>(?<!\d+)\d{1,2}(?!\d+)))(?:(?:[-_. ]{1,3}ep){1,2}(?<episode>(?<!\d+)\d{5}(?!\d+)))+"
        ),
        // Episodes with an air date and a part (2018.04.28.Part.2).
        (
            I,
            r"^(?<title>.+?)?\W*(?<airyear>\d{4})[-_. ]+(?<airmonth>[0-1][0-9])[-_. ]+(?<airday>[0-3][0-9])(?![-_. ]+[0-3][0-9])[-_. ]+Part[-_. ]?(?<part>[1-9])"
        ),
        // Episodes with an air date (2018.04.28).
        (
            I,
            r"^(?<title>.+?)?\W*(?<airyear>\d{4})[-_. ]+(?<airmonth>[0-1][0-9])[-_. ]+(?<airday>[0-3][0-9])(?![-_. ]+[0-3][0-9])"
        ),
        // Anime: Title 4-digit absolute [SubGroup].
        (I, r"^(?<title>.+?)[-_. ]+(?<absoluteepisode>(?<!\d+)\d{4}(?!\d+))[-_. ]\[(?<subgroup>.+?)\]"),
        // Mini-series with a year in the title, season 1, episodes Part01, Part 01, Part.1.
        (I, r"^(?<title>.+?\d{4})(?:\W+(?:(?:Part\W?|e)(?<episode>\d{1,2}(?!\d+)))+)"),
        // 3-digit season with a title (S001E01, S001E01-E02).
        (
            I,
            r"^(?<title>.+?)[-_. ]+S(?<season>(?<!\d+)\d{3}(?!\d+))E(?<episode>(?<!\d+)\d{2}(?!\d+))(?:-[ex](?<episode>(?<!\d+)\d{2}(?!\d+)))?([_. ]|$)(?!\\)"
        ),
        // Mini-series, season 1, episodes XofY.
        (I, r"^(?<title>.+?)(?:\W+(?:(?<episode>(?<!\d+)\d{1,2}(?!\d+))of\d+)+)"),
        // Season 01 Episode 03.
        (
            I,
            r#"(?:.*(?:\"|^))(?<title>.*?)(?:[-_\W](?<![()\[]))+(?:\W?Season\W?)(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:\W|_)+(?:Episode\W)(?:[-_. ]?(?<episode>(?<!\d+)\d{1,2}(?!\d+)))+"#
        ),
        // Multi-episode with the episodes in square brackets (Series Title [S01E11E12], [S01E11-12]).
        (
            I,
            r"(?:.*(?:^))(?<title>.*?)[-._ ]+\[S(?<season>(?<!\d+)\d{2}(?!\d+))(?:[E-]{1,2}(?<episode>(?<!\d+)\d{2}(?!\d+)))+\]"
        ),
        // Multi-episode with the episodes in parentheses (Series Title (S01E11E12), (S01E1-3 of 12)).
        (
            I,
            r"(?:.*(?:^))(?<title>.*?)[-._ ]+\(S(?<season>(?<!\d+)\d{2}(?!\d+))(?:[E-]{1,2}(?<episode>(?<!\d+)\d{1,2}(?!\d+)))+([._ ]+of[._ ]+[\dx]+)?\)"
        ),
        // Multi-episode with no space between the series title and the season (S01E11E12).
        (
            I,
            r"(?:.*(?:^))(?<title>.*?)S(?<season>(?<!\d+)\d{2}(?!\d+))(?:E(?<episode>(?<!\d+)\d{2}(?!\d+)))+"
        ),
        // Multi-episode with single-digit episodes (S6.E1-E2, S6.E1E2, S6E1E2).
        (
            I,
            r"^(?<title>.+?)[-_. ]S(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?!\d+))(?:[-_. ]?[ex]?(?<episode>(?<!\d+)\d{1,2}(?!\d+)))+"
        ),
        // Several titles, each followed by season and episodes in brackets.
        (
            I,
            r"^(?<title>.*?)[ ._]\(S(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:\W|_)?E?[ ._]?(?<episode>(?<!\d+)\d{1,2}(?!\d+))(?:-(?<episode>(?<!\d+)\d{1,2}(?!\d+)))?\)(?:[ ._]\/[ ._])(?<title>.*?)[ ._]\("
        ),
        // The same with a single-digit season (Series Title (S1E11-12)).
        (
            I,
            r"(?:.*(?:^))(?<title>.*?)[-._ ]+\(S(?<season>(?<!\d+)\d{1}(?!\d+))(?:[E-]{1,2}(?<episode>(?<!\d+)\d{1,2}(?!\d+)))+([._ ]+of[._ ]+[\dx]+)?\)"
        ),
        // Single episode season or episode: S1E1, S1-E1, S1.Ep1, S01.Ep.01.
        (
            I,
            r#"(?:.*(?:\"|^))(?<title>.*?)(?:\W?|_)S(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:\W|_)?Ep?[ ._]?(?<episode>(?<!\d+)\d{1,2}(?!\d+))"#
        ),
        // 3-digit season: S010E05.
        (
            I,
            r#"(?:.*(?:\"|^))(?<title>.*?)(?:\W?|_)S(?<season>(?<!\d+)\d{3}(?!\d+))(?:\W|_)?E(?<episode>(?<!\d+)\d{1,2}(?!\d+))"#
        ),
        // Separated season and episode: S01 - E01.
        (
            I,
            r"^(?<title>.+?)(?:_|-|\s|\.)+S(?<season>\d{2}(?!\d+))(\W-\W)E(?<episode>(?<!\d+)\d{2}(?!\d+))(?!\\)"
        ),
        // Season and episodes in square brackets: Series Title - [02x01] - Episode 1, [02x01x02].
        (
            I,
            r"^(?<title>.+?)?(?:[-_\W](?<![()\[!]))+\[(?:s)?(?<season>(?<!\d+)\d{1,2})(?:(?:[ex])(?<episode>\d{2}))(?:(?:[-ex]){1,2}(?<episode>\d{2}))*\].+?(?:\.|$)"
        ),
        // Anime: Title with the season - absolute (Title S01 - EP14).
        (I, r"^(?<title>.+?S\d{1,2})[-_. ]{3,}(?:EP)?(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+|[-]))"),
        // Anime: French titles with single episode numbers ([RlsGroup] Title - Episode 1).
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)?(?<title>.+?)[-_. ]+?(?:Episode[-_. ]+?)(?<absoluteepisode>\d{1}(\.\d{1,2})?(?!\d+))"
        ),
        // Anime: absolute number in square brackets.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)(?<title>.+?)[-_. ]+?\[(?<absoluteepisode>\d{2,3}(\.\d{1,2})?(?!\d+))\]"
        ),
        // Japanese variety shows with a leading date.
        (
            I,
            r"^(?<airyear>\d{2})(?<airmonth>[0-1][0-9])(?<airday>[0-3][0-9])(?![-_. ]+[0-3][0-9])[-_. ](?<title>.+?)[-_. ](?:Season[-_. ]?(?<season>\d{1,2})[-_. ])?(?:ep|#)(?<episode>\d{2,3})"
        ),
        // Season-only releases followed by a year.
        (
            I,
            r"^(?<title>.+?)[-_. ]+?(?:S|Season|Saison|Series|Stagione)[-_. ]?(?<season>\d{1,2}(?=[-_. ]\d{4}[-_. ]+))(?<extras>EXTRAS|SUBPACK)?(?!\\)"
        ),
        // Season-only releases.
        (
            I,
            r"^(?<title>.+?)[-_. ]+?(?:S|Season|Saison|Series|Stagione)[-_. ]?(?<season>\d{1,2}(?![-_. ]?\d+))(?:[-_. ]|$)+(?<extras>EXTRAS|SUBPACK)?(?!\\)"
        ),
        // 4-digit season-only releases.
        (
            I,
            r"^(?<title>.+?)[-_. ]+?(?:S|Season|Saison|Series|Stagione)[-_. ]?(?<season>\d{4}(?![-_. ]?\d+))(\W+|_|$)(?<extras>EXTRAS|SUBPACK)?(?!\\)"
        ),
        // Spanish tracker releases.
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_. ]+?Temporada.+?|\[.+?\])\[Cap)(?:[-_. ]+(?<season>(?<!\d+)\d{1,2})(?<episode>(?<!e|x)(?:[1-9][0-9]|[0][1-9])))+(?:\])"
        ),
        // 103/113 naming.
        (
            I,
            r"^(?<title>.+?)?(?:(?:[_.-](?<![()\[!]))+(?<season>(?<!\d+)[1-9])(?<episode>[1-9][0-9]|[0][1-9])(?![a-z]|\d+))+(?:[_.]|$)"
        ),
        // 4-digit episode number, no title, single and multi (S01E1005, 1x1005x1006).
        (
            I,
            r"^(?:S?(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:(?:\-|[ex]|\W[ex]|_){1,2}(?<episode>\d{4}(?!\d+|i|p)))+)(\W+|_|$)(?!\\)"
        ),
        // 4-digit episode number with a title, single and multi.
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_\W](?<![()\[!]|\d{1,2}-))+S?(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:(?:\-|[ex]|\W[ex]|_){1,2}(?<episode>\d{4}(?!\d+|i|p)))+)\W?(?!\\)"
        ),
        // Turkish tracker releases (01 BLM, 3. Blm, 04.Bolum).
        (I, r"^(?<title>.+?)[_. ](?<absoluteepisode>\d{1,4})(?:[_. ]+)(?:BLM|B[oö]l[uü]m)"),
        // Episodes with an air date (04.28.2018).
        (
            I,
            r"^(?<title>.+?)?\W*(?<ambiguousairmonth>[0-1][0-9])[-_. ]+(?<ambiguousairday>[0-3][0-9])[-_. ]+(?<airyear>\d{4})(?!\d+)"
        ),
        // Episodes with an air date (28.04.2018).
        (
            I,
            r"^(?<title>.+?)?\W*(?<ambiguousairday>[0-3][0-9])[-_. ]+(?<ambiguousairmonth>[0-1][0-9])[-_. ]+(?<airyear>\d{4})(?!\d+)"
        ),
        // Episodes with an air date (20180428).
        (
            I,
            r"^(?<title>.+?)?\W*(?<!\d+)(?<airyear>\d{4})(?<airmonth>[0-1][0-9])(?<airday>[0-3][0-9])(?!\d+)"
        ),
        // Anime: Title Absolute (E195 or E1206).
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)?(?<title>.+?)(?:(?:_|-|\s|\.)+(?:e|ep)(?<absoluteepisode>(\d{3}|\d{4})(\.\d{1,2})?))+[-_. ].*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Daily episodes with a short month name (24th Jan 2024).
        (
            I,
            r"^(?<title>.+?)[-_. ]+(?<airday>[1-2]\d|3[01]|[1-9])(?:th|st|rd)[-_. ](?<shortairmonth>jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[-_. ](?<airyear>19[4-9]\d|20\d\d)"
        ),
        // 1103/1113 naming.
        (
            I,
            r"^(?<title>.+?)?(?:(?:[-_. ](?<![()\[!]))*(?<!\d{1,2}-)(?<season>(?<!\d+|\(|\[|e|x)\d{2})(?<episode>(?<!e|x)(?:[1-9][0-9]|[0][1-9])(?!p|i|\d+|\)|\]|\W\d+|\W(?:e|ep|x)\d+)))+([-_. ]+|$)(?!\\)"
        ),
        // Dutch and Flemish release titles.
        (
            I,
            r"^(?<title>.+?)[-_. ](?:Se\.(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?!\d+))(?:(?:[-_ ]?afl\.)(?<episode>\d{1,3}(?!\d+))(?:(?:[-]|[-_ ]en[-_ ])(?<episode>\d{1,3}(?!\d+)))*))"
        ),
        // Episodes with single-digit episode numbers (S01E1, S01E5E6).
        (
            I,
            r"^(?<title>.*?)(?:(?:[-_\W](?<![()\[!]))+S?(?<season>(?<!\d+)\d{1,2}(?!\d+))(?:(?:\-|[ex]){1,2}(?<episode>\d{1}))+)+(\W+|_|$)(?!\\)"
        ),
        // iTunes: Season 1\05 Title (Quality).ext.
        (
            I,
            r"^(?:Season(?:_|-|\s|\.)(?<season>(?<!\d+)\d{1,2}(?!\d+)))(?:_|-|\s|\.)(?<episode>(?<!\d+)\d{1,2}(?!\d+))"
        ),
        // iTunes: 1-05 Title (Quality).ext.
        (I, r"^(?:(?<season>(?<!\d+)(?:\d{1,2})(?!\d+))(?:-(?<episode>\d{2,3}(?!\d+))))"),
        // Mini-series, season 1, episodes Part01, Part 01, Part.1.
        (I, r"^(?<title>.+?)(?:\W+(?:(?:(?<!\()Part\W?|(?<!\d+\W+)e)(?<episode>\d{1,2}(?!\d+|\))))+)"),
        // Mini-series, season 1, episodes Part One/Two/.../Nine.
        (
            I,
            r"^(?<title>.+?)(?:\W+(?:Part[-._ ](?<episode>One|Two|Three|Four|Five|Six|Seven|Eight|Nine)(?>[-._ ])))"
        ),
        // Anime range: Title Absolute (ep01-12).
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)?(?<title>.+?)(?:_|\s|\.)+(?:e|ep)(?<absoluteepisode>\d{2,3}(\.\d{1,2})?)-(?<absoluteepisode>(?<!\d+)\d{1,2}(\.\d{1,2})?(?!\d+|-)).*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: Title Absolute (e66).
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)?(?<title>.+?)(?:(?:_|-|\s|\.)+(?:e|ep)(?<absoluteepisode>\d{2,4}(\.\d{1,2})?))+[-_. ].*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: Title Episode Absolute (Series Title Episode 01).
        (
            I,
            r"^(?<title>.+?)[-_. ](?:Episode)(?:[-_. ]+(?<absoluteepisode>(?<!\d+)\d{2,3}(\.\d{1,2})?(?!\d+)))+.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime range: Title Absolute (1 or 2 digit absolute numbers in a range, 1-10).
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)?(?<title>.+?)[_. ]+(?<absoluteepisode>(?<!\d+)\d{1,2}(\.\d{1,2})?(?!\d+))-(?<absoluteepisode>(?<!\d+)\d{1,2}(\.\d{1,2})?(?!\d+|-)).*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: Title Episode/Episodio Absolute.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)?(?<title>.+?)[-_. ]+(?:Episode|Episodio)(?:[-_. ]+(?<absoluteepisode>(?<!\d+)\d{2,4}(\.\d{1,2})?(?!\d+|[ip])))+.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: Title [Absolute] from AniLibriaTV.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)?(?<title>.+?)(?:[-_. ]\[)(?:(?:-?)(?<absoluteepisode>(?<!\d+)\d{2,3}(\.\d{1,2})?(?!\d+|[ip])))+(?:\][-_. ]).*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Season-only releases as Title (year) - Temporada season.
        (
            I,
            r"^(?<title>.+?)[_. ]-[_. ](?:Temporada)[-_. ]?(?<season>\d{1,2}(?![_. ]?\d+))(?:[_. ]|$)+(?<extras>EXTRAS|SUBPACK)?(?!\\)"
        ),
        // Anime: Title Absolute.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)?(?<title>.+?)(?:[-_. ]+(?<absoluteepisode>(?<!\d+)\d{2,4}(\.\d{1,2})?(?!\d+|[ip])))+.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Anime: Title {Absolute}.
        (
            I,
            r"^(?:\[(?<subgroup>.+?)\][-_. ]?)?(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+(?<absoluteepisode>(?<!\d+)\d{2,3}(\.\d{1,2})?(?!\d+|[ip])))+.*?(?<hash>[(\[][0-9A-F]{8}[)\]])?$"
        ),
        // Extant, terrible multi-episode naming (extant.10708.hdtv-lol.mp4).
        (I, r"^(?<title>.+?)[-_. ](?<season>[0]?\d?)(?:(?<episode>\d{2}){2}(?!\d+))[-_. ]"),
        // Episodes without a title, single-digit episode numbers (S1E1, 1x1).
        (I, r"^(?:S?(?<season>(?<!\d+)(?:\d{1,2}|\d{4})(?!\d+))(?:(?:[-_ ]?[ex])(?<episode>\d{1}(?!\d+))))"),
        // Anime specials: OVA, opening and ending releases.
        (
            I,
            r"^\[(?<subgroup>.+?)\][-_. ]?(?<title>.+?)(?:[-_. ]+(?<special>special|ova|ovd|ncop|nced)).*?(?<hash>[(\[][0-9A-F]{8}[)\]])?(?:$|\.mkv)"
        ),
        // Episodes with a title and a 3-digit season (S001E05, 001x05E06).
        (
            I,
            r"^(?<title>.+?)(?:(?:[-_\W](?<![()\[!]))+S?(?<season>(?<!\d+)(?:\d{3})(?!\d+))(?:[ex]|\W[ex]){1,2}(?<episode>\d{2,3}(?!\d+))(?:(?:\-|[ex]|\W[ex]|_){1,2}(?<episode>\d{2,3}(?!\d+)))*)(?:[-_. ]|$)"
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
        (CS, r"^\d{6}_\d{2}$"),
        (CS, r"^[0-9a-zA-Z]{30}"),
        (CS, r"^[0-9a-zA-Z]{26}"),
        (CS, r"^[0-9a-zA-Z]{39}"),
        (CS, r"^[0-9a-zA-Z]{24}"),
    ]
);

re!(SEASON_FOLDER, CS, r"^(Season[ ._-]*\d+|Specials)$");
re!(REVERSED_TITLE, CS, r"(?:^|[-._ ])(p027|p0801|\d{2,3}E\d{2}S)[-._ ]");
re!(NORMALIZE, I, r"((?:\b|_)(?<!^)([aà](?!$)|an|the|and|or|of)(?!$)(?:\b|_))|\W|_");
re!(PERCENT, CS, r"(?<=\b\d+)%");
re!(
    SIMPLE_TITLE,
    I,
    r"(?:(480|540|576|720|1080|1440|2160)[ip]|(?<![a-z0-9])[248]k(?![a-z0-9])|[xh][\W_]?26[456]|DD\W?5\W1|[<>?*]|848x480|1280x720|1920x1080|3840x2160|4096x2160|(?<![a-f0-9])(8|10)[ -]?(b(?![a-z0-9])|bit))\s*?"
);
re!(
    SIX_DIGIT_AIR_DATE,
    I,
    r"(?<=[_.-])(?<airdate>(?<!\d)(?<airyear>[1-9]\d{1})(?<airmonth>[0-1][0-9])(?<airday>[0-3][0-9]))(?=[_.-])"
);
re!(CLEAN_QUALITY_BRACKETS, I, r"\[[a-z0-9 ._-]+\]$");
// The last year-like number of the name: `Series 2099 (2026)` is `Series 2099` of 2026.
re!(
    YEAR_IN_TITLE,
    I,
    r"^(?<title>.+?)[-_. ]+[\(\[]?(?<year>\d{4})(?!\d)[\]\)]?(?!.*[-_. ][\(\[]?\d{4}(?!\d))"
);
re!(TITLE_AND_BRACKETS, I, r"^(?<title>.+?) \((?<title>.+?)\)$");
re!(TITLE_AKA, I, r"^(?<title>.+?) AKA (?<title>.+?)$");
re!(PUNCTUATION, CS, r"[^\w\s]");
re!(ARTICLE_WORD, I, r"^(a|an|the)\s");
re!(DUPLICATE_SPACES, CS, r"\s{2,}");
re!(REQUEST_INFO, CS, r"^(?:\[.+?\])+");

/// How far ahead of today the air date in a release name may be.
const EARLY_RELEASE_DAYS: u64 = 14;

const SHORT_MONTHS: [&str; 12] =
    ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

const NUMBERS: [&str; 10] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];

/// What Sonarr reads from an episode release title.
#[derive(Debug, Clone)]
pub(crate) struct EpisodeParse {
    pub episode: ParsedEpisode,
    pub quality: QualityModel,
    pub languages: Vec<Language>,
    pub release_group: Option<String>,
    pub release_hash: Option<String>,
}

/// How a pattern's matches turned out: parsed, try the next pattern, or give up.
enum Outcome {
    Parsed(Box<ParsedEpisode>),
    Next,
    Stop,
}

fn validate(title: &str) -> bool {
    if is_password_yenc(title) || !has_letter_or_digit(title) {
        return false;
    }
    let without_extension = remove_file_extension(ReleaseKind::Episode, title);
    !REJECT_HASHED_RELEASES.iter().any(|r| r.is_match(&without_extension))
        && !SEASON_FOLDER.is_match(&without_extension)
}

/// Sonarr's `ParseTitle`.
pub(crate) fn parse_episode_title(original_title: &str) -> Option<EpisodeParse> {
    if !validate(original_title) {
        return None;
    }
    let title = if REVERSED_TITLE.is_match(original_title) {
        reverse_title(ReleaseKind::Episode, original_title)
    } else {
        original_title.to_string()
    };

    let mut release_title =
        remove_file_extension(ReleaseKind::Episode, &title).replace('【', "[").replace('】', "]");
    for (regex, replacement) in PRE_SUBSTITUTION.iter() {
        regex.try_replace(&mut release_title, replacement);
    }

    let simple_title = SIMPLE_TITLE.replace(&release_title, "");
    let simple_title = WEBSITE_PREFIX.replace(&simple_title, "");
    let simple_title = WEBSITE_POSTFIX.replace(&simple_title, "");
    let simple_title = CLEAN_TORRENT_SUFFIX.replace(&simple_title, "");
    let mut simple_title = CLEAN_QUALITY_BRACKETS.replace_with(&simple_title, |caps| {
        if parse_quality_name(ReleaseKind::Episode, caps.whole().text).quality.id != 0 {
            String::new()
        } else {
            caps.whole().text.to_string()
        }
    });

    if let Some(found) = SIX_DIGIT_AIR_DATE.captures(&simple_title) {
        let (year, month, day) = (found.value("airyear"), found.value("airmonth"), found.value("airday"));
        if month != "00" || day != "00" {
            let fixed = format!("20{year}.{month}.{day}");
            let airdate = found.value("airdate").to_string();
            simple_title = simple_title.replace(&airdate, &fixed);
        }
    }

    for regex in REPORT_TITLE.iter() {
        let matches = regex.captures_all(&simple_title);
        if matches.is_empty() {
            continue;
        }
        let mut episode = match parse_matches(&matches, &release_title) {
            Outcome::Parsed(episode) => *episode,
            Outcome::Next => continue,
            Outcome::Stop => return None,
        };
        if episode.full_season
            && episode.release_tokens.as_deref().is_some_and(|t| contains_ignore_case(t, "Special"))
        {
            episode.full_season = false;
            episode.special = true;
        }
        let languages = sonarr_languages(episode.release_tokens.as_deref().unwrap_or(""));
        let quality = parse_quality(ReleaseKind::Episode, &title);
        let mut release_group = sonarr_release_group(&release_title);
        if let Some(subgroup) = matches[0].get("subgroup").filter(|g| !g.text.trim().is_empty()) {
            release_group = Some(subgroup.text.to_string());
        }
        let release_hash = matches[0].get("hash").and_then(|hash| {
            let value = trim_chars(hash.text, &['[', ']', '(', ')']);
            if value == "1280x720" || value.trim().is_empty() { None } else { Some(value.to_string()) }
        });
        return Some(EpisodeParse { episode, quality, languages, release_group, release_hash });
    }
    None
}

re!(BRACKETED, CS, r"\[[^\[\]]+\]|\([^()]+\)|\{[^{}]+\}");
re!(YEAR_IN_BRACKETS, CS, r"[\[(]((?:19|20)\d\d)[\])]");
// What a bracket says of a release that holds one episode or a part of a season: `EP05`, `02v2`,
// `05(49)`, `Part 1`, `1 of 3`, the number of an episode in Japanese or Chinese. All of a season,
// as `12 of 12`, is none.
re!(
    PART_IN_BRACKETS,
    I,
    r"^.(?:(?:e|eps?|episodes?|part|pt|dis[ck])[ ._#]?\d{1,3}(?:v\d)?\b|\d{1,3}v\d\b|(?!480|540|576|720)\d{1,3}(?:[ ._]?\(\d{1,4}\))?.$|(\d{1,3}) ?(?:of|/) ?(?!\1\b)\d{1,3}\b|[bc]d\d.$|第? ?\d{1,4} ?[話话集回])"
);
// What a bracket says of an extra. Beside other words, as in `BD 1080p, OST`, they are what came
// with the season.
re!(
    EXTRA_IN_BRACKETS,
    I,
    r"^.(?:(?:nc|clean|creditless|textless|(?:nc)?(?:op|ed)|openings?|endings?|pv|cm|trailers?|teasers?|previews?|menus?|ost|soundtracks?|manga|novels?)\d{0,2}(?:[ ._+&,/-]+|(?=.$)))+.$"
);
// Extras and films that go by the name of a season, and packs that hold a part of one.
re!(
    NOT_A_WHOLE_SEASON,
    I,
    r"\b(?:specials?|ovas?|oads?|ovd|ncop|nced|movies?|films?|gekijouban)\b|\bvol(?:ume)?s?(?:\b|[ ._]?\d)|\b\d{1,3} ?[-~] ?\d{1,3}\b"
);

/// Sonarr's `ParseSeasonTitle`: what is left of the title without everything in brackets. A year
/// in brackets stays in the name, by which the anime-lists tell the later part of a season from
/// the first, as in `Stardust Crusaders (2015)`. It is no year of the series, and the name without
/// it is given too.
pub(crate) fn parse_season_title(title: &str) -> Option<ParsedEpisode> {
    let release_title = remove_file_extension(ReleaseKind::Episode, title);
    let is_video =
        media_extensions(ReleaseKind::Episode).iter().any(|(e, _)| title.to_lowercase().ends_with(e));
    let brackets = BRACKETED.captures_all(&release_title);
    let mut brackets = brackets.iter().map(|bracket| bracket.whole().text);
    if is_video
        || NOT_A_WHOLE_SEASON.is_match(&release_title)
        || brackets.any(|text| PART_IN_BRACKETS.is_match(text) || EXTRA_IN_BRACKETS.is_match(text))
    {
        return None;
    }
    let bare = |title: &str| DUPLICATE_SPACES.replace(&BRACKETED.replace(title, " "), " ").trim().to_string();
    let undated = bare(&release_title);
    // A bracket that is left means that the title was not told apart from the rest.
    if undated.is_empty() || undated.contains(['[', ']', '(', ')', '{', '}']) {
        return None;
    }
    let series_title = bare(&YEAR_IN_BRACKETS.replace(&release_title, " $1 "));
    Some(ParsedEpisode {
        series_title_info: SeriesTitleInfo {
            title: series_title.clone(),
            all_titles: if undated == series_title { Vec::new() } else { vec![undated.clone()] },
            title_without_year: undated,
            ..Default::default()
        },
        series_title,
        // The first and only one of its name, as in a release that adds "S01" to such a name.
        season_number: 1,
        full_season: true,
        is_season_title: true,
        ..Default::default()
    })
}

/// `ParseNumber`: digits of any script, or a number word.
fn parse_number(value: &str) -> Option<i32> {
    let normalized: String = value.nfkc().collect();
    if let Some(number) = parse_int(&normalized) {
        return Some(number);
    }
    let lower = value.to_lowercase();
    NUMBERS.iter().position(|n| *n == lower).and_then(|p| i32::try_from(p).ok())
}

/// `ParseDecimal`.
fn parse_decimal(value: &str) -> Option<f64> {
    let normalized: String = value.nfkc().collect();
    let trimmed = normalized.trim();
    if trimmed.is_empty() || !trimmed.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-' || c == '+')
    {
        return None;
    }
    trimmed.parse::<f64>().ok()
}

/// `ParseMatchCollection`.
fn parse_matches(matches: &[Caps<'_, '_>], release_title: &str) -> Outcome {
    let first_match = &matches[0];
    let series_name = first_match.value("title").replace(['.', '_'], " ");
    let series_name = trim_chars(&REQUEST_INFO.replace(&series_name, ""), &[' ']).to_string();
    let air_year = parse_int(first_match.value("airyear")).unwrap_or(0);
    let mut last_index = first_match.end_index("title");

    let mut result = ParsedEpisode::default();

    if air_year < 1900 {
        for found in matches {
            let episodes = found.all("episode");
            let absolutes = found.all("absoluteepisode");

            if let (Some(first), Some(last)) = (episodes.first(), episodes.last()) {
                let (Some(first_number), Some(last_number)) =
                    (parse_number(first.text), parse_number(last.text))
                else {
                    return Outcome::Stop;
                };
                if first_number > last_number {
                    return Outcome::Next;
                }
                result.episode_numbers = (first_number..=last_number).collect();
                last_index = last_index.max(last.end);
                if found.ok("special") {
                    result.special = true;
                }
                if found.ok("splitepisode") {
                    result.is_split_episode = true;
                }
            }

            if let (Some(first), Some(last)) = (absolutes.first(), absolutes.last()) {
                let (Some(first_number), Some(last_number)) =
                    (parse_decimal(first.text), parse_decimal(last.text))
                else {
                    return Outcome::Stop;
                };
                if first_number > last_number {
                    return Outcome::Next;
                }
                if first_number.fract() != 0.0 || last_number.fract() != 0.0 {
                    if absolutes.len() != 1 {
                        // More than one number is not allowed for specials.
                        return Outcome::Next;
                    }
                    result.special_absolute_episode_numbers = vec![first_number];
                    result.special = true;
                    last_index = last_index.max(first.end);
                } else {
                    // Whole numbers, as upstream's decimal range.
                    let (from, to) = (first_number as i64, last_number as i64);
                    result.absolute_episode_numbers =
                        (from..=to).filter_map(|n| i32::try_from(n).ok()).collect();
                    if found.ok("special") {
                        result.special = true;
                    }
                    last_index = last_index.max(last.end);
                }
            }

            if episodes.is_empty() && absolutes.is_empty() {
                // Extras and subpacks are marked so they can be filtered out.
                if !first_match.value("extras").trim().is_empty() {
                    result.is_season_extra = true;
                }
                // Partial season packs have a season part.
                let season_part = first_match.value("seasonpart");
                if !season_part.trim().is_empty() {
                    match parse_int(season_part) {
                        Some(part) => {
                            result.season_part = part;
                            result.is_partial_season = true;
                        }
                        None => return Outcome::Stop,
                    }
                } else if first_match.ok("special") {
                    result.special = true;
                } else {
                    result.full_season = true;
                }
            }

            if episodes.len() == 2
                && let Some(count) = first_match.get("episodecount")
                && episodes.last().is_some_and(|last| last.text == count.text)
            {
                result.episode_numbers = Vec::new();
                result.full_season = true;
            }
        }

        let mut seasons = Vec::new();
        for season in first_match.all("season") {
            if let Some(number) = parse_int(season.text) {
                seasons.push(number);
                last_index = last_index.max(season.end);
            }
        }
        let mut distinct = seasons.clone();
        distinct.sort_unstable();
        distinct.dedup();
        // More than one season: a multi-season release, rejected later.
        if distinct.len() > 1 {
            result.is_multi_season = true;
        }
        if let Some(first) = seasons.first() {
            result.season_number = *first;
        } else if result.absolute_episode_numbers.is_empty() && !result.episode_numbers.is_empty() {
            // No season and no absolute numbers: a mini-series, season 1.
            result.season_number = 1;
            result.is_mini_series = true;
        }
    } else {
        // A daily show.
        let (month, day) = if first_match.ok("ambiguousairmonth") && first_match.ok("ambiguousairday") {
            let (Some(month), Some(day)) = (
                parse_int(first_match.value("ambiguousairmonth")),
                parse_int(first_match.value("ambiguousairday")),
            ) else {
                return Outcome::Stop;
            };
            if day <= 12 && month <= 12 {
                // An ambiguous date: month and day cannot be told apart.
                return Outcome::Stop;
            }
            (month, day)
        } else if let Some(name) = first_match.get("shortairmonth") {
            let name = name.text.to_ascii_lowercase();
            let (Some(month), Some(day)) = (
                SHORT_MONTHS.iter().zip(1..).find(|(m, _)| **m == name),
                parse_int(first_match.value("airday")),
            ) else {
                return Outcome::Stop;
            };
            (month.1, day)
        } else {
            let (Some(month), Some(day)) =
                (parse_int(first_match.value("airmonth")), parse_int(first_match.value("airday")))
            else {
                return Outcome::Stop;
            };
            (month, day)
        };
        // Month above 12: day and month are swapped.
        let (month, day) = if month > 12 { (day, month) } else { (month, day) };
        let (Ok(month), Ok(day)) = (u32::try_from(month), u32::try_from(day)) else {
            return Outcome::Stop;
        };
        let Some(air_date) = NaiveDate::from_ymd_opt(air_year, month, day) else {
            return Outcome::Stop;
        };
        // Early releases are taken; a date further ahead is most likely a parse error.
        let latest =
            Utc::now().date_naive().checked_add_days(Days::new(EARLY_RELEASE_DAYS)).unwrap_or(NaiveDate::MAX);
        if air_date > latest {
            return Outcome::Stop;
        }
        let before_1970 = air_date.year() < 1970;
        if before_1970 && first_match.value("titleyear").trim().is_empty() {
            return Outcome::Stop;
        }
        last_index = last_index
            .max(first_match.end_index("airyear"))
            .max(first_match.end_index("airmonth"))
            .max(first_match.end_index("airday"));
        result.air_date = Some(air_date.format("%Y-%m-%d").to_string());
        if let Some(part) = first_match.get("part") {
            match parse_int(part.text) {
                Some(part) => result.daily_part = Some(part),
                None => return Outcome::Stop,
            }
        }
    }

    result.release_tokens = Some(
        if last_index < release_title.len() { tail_from(release_title, last_index) } else { release_title }
            .to_string(),
    );
    result.series_title_info = series_title_info(&series_name, first_match);
    result.series_title = series_name;
    Outcome::Parsed(Box::new(result))
}

/// The names a series title is made of when it gives several (`TitleComponentsRegex`):
/// `One (Other)`, `One AKA Other`, or any number of them with ` | ` or ` / ` in between.
fn title_components(title: &str) -> Option<Vec<String>> {
    let both = |pattern: &NetRegex| {
        let found = pattern.captures(title)?;
        Some(found.all("title").into_iter().map(|c| c.text.to_string()).collect())
    };
    let listed = |separator: &str| {
        let names: Vec<String> = title.split(separator).map(str::to_string).collect();
        (names.len() > 1 && names.iter().all(|n| !n.trim().is_empty())).then_some(names)
    };
    both(&TITLE_AND_BRACKETS).or_else(|| listed(" | ")).or_else(|| both(&TITLE_AKA)).or_else(|| listed(" / "))
}

/// `GetSeriesTitleInfo`.
fn series_title_info(title: &str, first_match: &Caps<'_, '_>) -> SeriesTitleInfo {
    let mut info = SeriesTitleInfo { title: title.to_string(), ..SeriesTitleInfo::default() };
    match YEAR_IN_TITLE.captures(title) {
        Some(found) => {
            info.title_without_year = found.value("title").to_string();
            info.year = parse_int(found.value("year"));
        }
        None => info.title_without_year = title.to_string(),
    }
    if let Some(names) = title_components(&info.title_without_year) {
        info.all_titles = names;
    } else {
        let titles = first_match.all("title");
        if titles.len() > 1 {
            info.all_titles = titles.into_iter().map(|c| c.text.replace(['.', '_'], " ")).collect();
        }
    }
    info
}

/// Sonarr's `CleanSeriesTitle`: the title as Sonarr compares it.
pub(crate) fn clean_series_title(title: &str) -> String {
    if title.trim().is_empty() || parse_long(title).is_some() {
        return title.to_string();
    }
    let title = PERCENT.replace(title, "percent");
    plain_letters(&remove_accent(&NORMALIZE.replace(&title, "").to_lowercase()))
}

/// Letters that have no accent to take off but are written with plain letters in release
/// names (part of upstream's `RemoveDiacritics`). The text is in lower case.
fn plain_letters(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            'ß' => out.push_str("ss"),
            'þ' => out.push_str("th"),
            'ð' | 'đ' => out.push('d'),
            'ø' => out.push('o'),
            'ł' => out.push('l'),
            'ħ' => out.push('h'),
            'ŧ' => out.push('t'),
            'ı' => out.push('i'),
            _ => out.push(c),
        }
    }
    out
}

/// Sonarr's `NormalizeTitle`.
pub(crate) fn normalize_title(title: &str) -> String {
    let title = PUNCTUATION.replace(title, "");
    let title = ARTICLE_WORD.replace(&title, "");
    let title = DUPLICATE_SPACES.replace(&title, " ");
    title.trim().to_lowercase()
}
