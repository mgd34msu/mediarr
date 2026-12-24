//! PornoLab: a Russian semi-private forum tracker for adult content, searched through its
//! tracker.php page. Upstream marks it obsolete.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use encoding_rs::WINDOWS_1251;

use super::common::{self, ACCEPT_HTML, Meta, Page, Params, cat::*};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Privacy, Release};
use crate::native::{NativeDefinition, NativeSettings, session_in_client};
use crate::parse_util;
use crate::search::SearchQuery;
use crate::service::SchemaField;

const META: Meta = Meta {
    name: "PornoLab",
    description: "PornoLab is a Semi-Private Russian site for Adult content",
    language: "ru-RU",
    privacy: Privacy::SemiPrivate,
    links: &["https://pornolab.net/"],
};

/// Forum id, standard category, forum name.
const CATEGORIES: &[(u32, u32, &str)] = &[
    (1670, ADULT, "Эротическое видео / Erotic & Softcore"),
    (1768, ADULT, "Эротические фильмы / Erotic Movies"),
    (60, ADULT, "Документальные фильмы / Documentary & Reality"),
    (1671, ADULT, "Эротические ролики и сайтрипы / Erotic Clips & SiteRips"),
    (1644, ADULT, "Нудизм-Натуризм / Nudity"),
    (1672, ADULT, "Зарубежные порнофильмы / Full Length Movies"),
    (1111, ADULT_PACK, "Паки полных фильмов / Full Length Movies Packs"),
    (508, ADULT, "Классические фильмы / Classic"),
    (555, ADULT, "Фильмы с сюжетом / Feature & Vignettes"),
    (1845, ADULT, "Гонзо-фильмы 1991-2010 / Gonzo 1991-2010"),
    (1673, ADULT, "Гонзо-фильмы 2011-2023 / Gonzo 2011-2023"),
    (1112, ADULT, "Фильмы без сюжета 1991-2010 / All Sex & Amateur 1991-2010"),
    (1718, ADULT, "Фильмы без сюжета 2011-2023 / All Sex & Amateur 2011-2023"),
    (553, ADULT, "Лесбо-фильмы / All Girl & Solo"),
    (1143, ADULT, "Этнические фильмы / Ethnic-Themed"),
    (1646, ADULT, "Видео для телефонов и КПК / Pocket РС & Phone Video"),
    (1717, ADULT, "Зарубежные фильмы в высоком качестве (DVD&HD) / Full Length Movies High-Quality"),
    (1851, ADULT_DVD, "Эротические и Документальные видео (DVD) / Erotic, Documentary & Reality (DVD)"),
    (1713, ADULT_DVD, "Фильмы с сюжетом, Классические (DVD) / Feature & Vignetts, Classic (DVD)"),
    (512, ADULT_DVD, "Гонзо, Лесбо и Фильмы без сюжета (DVD) / Gonzo, All Girl & Solo, All Sex (DVD)"),
    (1712, ADULT, "Эротические и Документальные видео (HD Video) / Erotic, Documentary & Reality (HD Video)"),
    (1775, ADULT, "Фильмы с сюжетом, Классические (HD Video) / Feature & Vignettes, Classic (HD Video)"),
    (1450, ADULT, "Гонзо, Лесбо и Фильмы без сюжета (HD Video) / Gonzo, All Girl & Solo, All Sex (HD Video)"),
    (1674, ADULT, "Русское порно / Russian Video"),
    (902, ADULT, "Русские порнофильмы / Russian Full Length Movies"),
    (1675, ADULT_PACK, "Паки русских порнороликов / Russian Clips Packs"),
    (36, ADULT, "Сайтрипы с русскими актрисами 1991-2015 / Russian SiteRip's 1991-2015"),
    (
        1830,
        ADULT,
        "Сайтрипы с русскими актрисами 1991-2015 (HD Video) / Russian SiteRip's 1991-2015 (HD Video)",
    ),
    (1803, ADULT, "Сайтрипы с русскими актрисами 2016-2023 / Russian SiteRip's 2016-2023"),
    (
        1831,
        ADULT,
        "Сайтрипы с русскими актрисами 2016-2023 (HD Video) / Russian SiteRip's 2016-2023 (HD Video)",
    ),
    (1741, ADULT, "Русские Порноролики Разное / Russian Clips (various)"),
    (1676, ADULT, "Русское любительское видео / Russian Amateur Video"),
    (1677, ADULT, "Зарубежные порноролики / Clips"),
    (1780, ADULT_PACK, "Паки сайтрипов (HD Video) / SiteRip's Packs (HD Video)"),
    (1110, ADULT_PACK, "Паки сайтрипов (SD Video) / SiteRip's Packs (SD Video)"),
    (1678, ADULT_PACK, "Паки порнороликов по актрисам / Actresses Clips Packs"),
    (1124, ADULT, "Сайтрипы 1991-2010 (HD Video) / SiteRip's 1991-2010 (HD Video)"),
    (1784, ADULT, "Сайтрипы 2011-2012 (HD Video) / SiteRip's 2011-2012 (HD Video)"),
    (1769, ADULT, "Сайтрипы 2013 (HD Video) / SiteRip's 2013 (HD Video)"),
    (1793, ADULT, "Сайтрипы 2014 (HD Video) / SiteRip's 2014 (HD Video)"),
    (1797, ADULT, "Сайтрипы 2015 (HD Video) / SiteRip's 2015 (HD Video)"),
    (1804, ADULT, "Сайтрипы 2016 (HD Video) / SiteRip's 2016 (HD Video)"),
    (1819, ADULT, "Сайтрипы 2017 (HD Video) / SiteRip's 2017 (HD Video)"),
    (1825, ADULT, "Сайтрипы 2018 (HD Video) / SiteRip's 2018 (HD Video)"),
    (1836, ADULT, "Сайтрипы 2019 (HD Video) / SiteRip's 2019 (HD Video)"),
    (1842, ADULT, "Сайтрипы 2020 (HD Video) / SiteRip's 2020 (HD Video)"),
    (1846, ADULT, "Сайтрипы 2021 (HD Video) / SiteRip's 2021 (HD Video)"),
    (1857, ADULT, "Сайтрипы 2022 (HD Video) / SiteRip's 2022 (HD Video)"),
    (1861, ADULT, "Сайтрипы 2023 (HD Video) / SiteRip's 2023 (HD Video)"),
    (1451, ADULT, "Сайтрипы 1991-2010 / SiteRip's 1991-2010"),
    (1788, ADULT, "Сайтрипы 2011-2012 / SiteRip's 2011-2012"),
    (1789, ADULT, "Сайтрипы 2013 / SiteRip's 2013"),
    (1792, ADULT, "Сайтрипы 2014 / SiteRip's 2014"),
    (1798, ADULT, "Сайтрипы 2015 / SiteRip's 2015"),
    (1805, ADULT, "Сайтрипы 2016 / SiteRip's 2016"),
    (1820, ADULT, "Сайтрипы 2017 / SiteRip's 2017"),
    (1826, ADULT, "Сайтрипы 2018 / SiteRip's 2018"),
    (1837, ADULT, "Сайтрипы 2019 / SiteRip's 2019"),
    (1843, ADULT, "Сайтрипы 2020 / SiteRip's 2020"),
    (1847, ADULT, "Сайтрипы 2021 / SiteRip's 2021"),
    (1856, ADULT, "Сайтрипы 2022 / SiteRip's 2022"),
    (1862, ADULT, "Сайтрипы 2023 / SiteRip's 2023"),
    (1707, ADULT, "Сцены из фильмов / Movie Scenes (кроме SiteRip)"),
    (284, ADULT, "Порноролики Разное / Clips (various)"),
    (1853, ADULT, "Компиляции и Музыкальные порно клипы / Compilations & Porn Music Video (PMV)"),
    (1823, ADULT, "Порноролики в 3D и Virtual Reality (VR) / 3D & Virtual Reality Videos"),
    (1800, ADULT, "Японское и китайское порно / Japanese & Chinese Adult Video (JAV)"),
    (
        1801,
        ADULT_PACK,
        "Паки японских фильмов и сайтрипов / Full Length Japanese Movies Packs & SiteRip's Packs",
    ),
    (
        1719,
        ADULT,
        "Японские фильмы и сайтрипы (DVD и HD Video) / Japanese Movies & SiteRip's (DVD & HD Video)",
    ),
    (997, ADULT, "Японские фильмы и сайтрипы 1991-2014 / Japanese Movies & SiteRip's 1991-2014"),
    (1818, ADULT, "Японские фильмы и сайтрипы 2015-2023 / Japanese Movies & SiteRip's 2015-2023"),
    (
        1849,
        ADULT,
        "Китайские фильмы и сайтрипы (DVD и HD Video) / Chinese Movies & SiteRip's (DVD & HD Video)",
    ),
    (1815, ADULT, "Архив (Японское и китайское порно)"),
    (1723, ADULT, "Фото и журналы / Photos & Magazines"),
    (1726, ADULT, "MetArt & MetModels"),
    (883, ADULT_IMAGESET, "Эротические студии Разное / Erotic Picture Gallery (various)"),
    (1759, ADULT_IMAGESET, "Паки сайтрипов эротических студий / Erotic Picture SiteRip's Packs"),
    (1728, ADULT_IMAGESET, "Любительское фото / Amateur Picture Gallery"),
    (1729, ADULT_PACK, "Подборки по актрисам / Actresses Picture Packs"),
    (38, ADULT_IMAGESET, "Подборки сайтрипов / SiteRip's Picture Packs"),
    (1757, ADULT_IMAGESET, "Подборки сетов / Picture Sets Packs"),
    (1735, ADULT_IMAGESET, "Тематическое и нетрадиционное фото / Misc & Special Interest Picture Packs"),
    (1731, ADULT_IMAGESET, "Журналы / Magazines"),
    (1802, ADULT, "Архив (Фото)"),
    (
        1745,
        ADULT,
        "Хентай и Манга, Мультфильмы и Комиксы, Рисунки / Hentai & Manga, Cartoons & Comics, Artwork",
    ),
    (1679, ADULT, "Хентай: основной подраздел / Hentai: main subsection"),
    (1740, ADULT, "Хентай в высоком качестве (DVD и HD) / Hentai DVD & HD"),
    (1834, ADULT, "Хентай: ролики 2D / Hentai: 2D video"),
    (1752, ADULT, "Хентай: ролики 3D / Hentai: 3D video"),
    (1760, ADULT, "Хентай: Манга / Hentai: Manga"),
    (1781, ADULT, "Хентай: Арт и HCG / Hentai: Artwork & HCG"),
    (1711, ADULT, "Мультфильмы / Cartoons"),
    (1296, ADULT, "Комиксы и рисунки / Comics & Artwork"),
    (1838, ADULT, "Игры / Games"),
    (1750, ADULT, "Игры: основной подраздел / Games: main subsection"),
    (1756, ADULT, "Игры: визуальные новеллы / Games: Visual Novels"),
    (1785, ADULT, "Игры: ролевые / Games: role-playing (RPG Maker and WOLF RPG Editor)"),
    (1790, ADULT, "Игры и Софт: Анимация / Software: Animation"),
    (
        1827,
        ADULT,
        "Игры: В разработке и Демо (основной подраздел) / Games: In Progress and Demo (main subsection)",
    ),
    (
        1828,
        ADULT,
        "Игры: В разработке и Демо (ролевые) / Games: In Progress and Demo (role-playing - RPG Maker and WOLF RPG Editor)",
    ),
    (1829, ADULT, "Обсуждение игр / Games Discussion"),
    (11, ADULT, "Нетрадиционное порно / Special Interest Movies & Clips"),
    (1715, ADULT, "Транссексуалы (DVD и HD) / Transsexual (DVD & HD)"),
    (1680, ADULT, "Транссексуалы / Transsexual"),
    (1758, ADULT, "Бисексуалы / Bisexual"),
    (1682, ADULT, "БДСМ / BDSM"),
    (1733, ADULT, "Женское доминирование и страпон / Femdom & Strapon"),
    (1754, ADULT, "Подглядывание / Voyeur"),
    (1734, ADULT, "Фистинг и дилдо / Fisting & Dildo"),
    (1791, ADULT, "Беременные / Pregnant"),
    (509, ADULT, "Буккаке / Bukkake"),
    (1859, ADULT, "Гэнг-бэнг / GangBang"),
    (1685, ADULT, "Мочеиспускание / Peeing"),
    (1762, ADULT, "Фетиш / Fetish"),
    (1681, ADULT, "Дефекация / Scat"),
    (1683, ADULT, "Архив (общий)"),
    (1688, ADULT, "Гей-порно / Gay Forum"),
    (903, ADULT, "Полнометражные гей-фильмы / Full Length Movies (Gay)"),
    (1765, ADULT, "Полнометражные азиатские гей-фильмы / Full-length Asian (Gay)"),
    (1767, ADULT, "Классические гей-фильмы (до 1990 года) / Classic Gay Films (Pre-1990's)"),
    (
        1755,
        ADULT,
        "Гей-фильмы в высоком качестве (DVD и HD) / High-Quality Full Length Movies (Gay DVD & HD)",
    ),
    (
        1787,
        ADULT,
        "Азиатские гей-фильмы в высоком качестве (DVD и HD) / High-Quality Full Length Asian Movies (Gay DVD & HD)",
    ),
    (1763, ADULT_PACK, "ПАКи гей-роликов и сайтрипов / Clip's & SiteRip's Packs (Gay)"),
    (1777, ADULT, "Гей-ролики в высоком качестве (HD Video) / Gay Clips (HD Video)"),
    (1691, ADULT, "Ролики, SiteRip'ы и сцены из гей-фильмов / Clips & Movie Scenes (Gay)"),
    (1692, ADULT_IMAGESET, "Гей-журналы, фото, разное / Magazines, Photo, Rest (Gay)"),
    (1720, ADULT, "Архив (Гей-порно)"),
];

/// The mark of a page seen while logged in.
const LOGGED_IN: &str = "Вы зашли как:";

static INFO: LazyLock<IndexerInfo> =
    LazyLock::new(|| common::torrent_info(META, Params::default(), common::category_map(CATEGORIES)));

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "PornoLab",
        info: || INFO.clone(),
        fields,
        validate: common::validate_credentials,
        build,
    }
}

fn fields() -> Vec<SchemaField> {
    let mut fields = common::credential_fields();
    fields.push(common::checkbox(
        "stripRussianLetters",
        "Strip Russian Letters",
        false,
        Some("Strip Cyrillic letters from release names"),
    ));
    fields
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(PornoLab {
        base_url: settings.base_url.clone(),
        username: settings.text("username"),
        password: settings.text("password"),
        strip_russian: settings.bool("stripRussianLetters"),
    }))
}

struct PornoLab {
    base_url: String,
    username: String,
    password: String,
    strip_russian: bool,
}

impl std::fmt::Debug for PornoLab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PornoLab")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .field("strip_russian", &self.strip_russian)
            .finish_non_exhaustive()
    }
}

impl PornoLab {
    /// One row of the results; a row that cannot be read is skipped, as upstream does.
    fn parse_row(&self, page: &Page, row: usize) -> Option<Release> {
        // A release awaiting moderation has no download link yet.
        page.find(row, "a.tr-dl")?;
        let forum = page.find(row, "a.f");
        let details = page.find(row, "a.tLink")?;
        let size = page.text_of(row, "td:nth-child(6) u")?;
        let details_href = page.attr(details, "href").unwrap_or_default();
        let info_url = format!("{}forum/{details_href}", self.base_url);
        let seeders_text = page.text_of(row, "td:nth-child(7) b")?;
        let seeders = if seeders_text.trim().is_empty() { 0 } else { common::int(Some(&seeders_text)) };
        let forum_id = common::query_argument(forum.and_then(|f| page.attr(f, "href")).as_deref(), "f");
        let details_id = common::query_argument(Some(&details_href), "t").unwrap_or_default();
        let name = page.text(details);
        let title = if self.strip_russian { common::strip_cyrillic(&name, false) } else { name };
        let leechers = common::int(Some(&page.text_of(row, "td:nth-child(8)")?));
        let grabs = common::int(Some(&page.text_of(row, "td:nth-child(9)")?));
        let publish_date =
            crate::dates::from_unix(page.text_of(row, "td:nth-child(11) u")?.trim().parse().ok()?);
        let description = page.text(forum?);
        Some(Release {
            guid: Some(info_url.clone()),
            download_url: Some(format!("{}forum/dl.php?t={details_id}", self.base_url)),
            info_url: Some(info_url),
            title: Some(title),
            description: Some(description),
            categories: common::categories_of(&INFO.categories, forum_id.as_deref()),
            size: parse_util::bytes(&size),
            grabs: Some(grabs),
            seeders: Some(seeders),
            peers: Some(leechers + seeders),
            publish_date,
            download_volume_factor: Some(1.0),
            upload_volume_factor: Some(1.0),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(0),
            ..Release::default()
        })
    }
}

#[async_trait]
impl Indexer for PornoLab {
    fn info(&self) -> &IndexerInfo {
        &INFO
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = common::search_string(query);
        let nm = if term.trim().is_empty() { String::new() } else { term.replace('-', " ") };
        let mut params = vec![("o", "1".to_string()), ("s", "2".to_string()), ("nm", nm)];
        for forum in INFO.categories.to_tracker(&query.categories, false) {
            params.push(("f[]", forum));
        }
        let url = format!("{}forum/tracker.php?{}", self.base_url, common::query_string(&params));
        Ok(vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_HTML))]]])
    }

    fn parse(
        &self,
        request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        // A blocked account or address is answered with a page that has no rows.
        common::check_status(response, &request.http.url)?;
        let page = Page::parse(&response.text(WINDOWS_1251));
        Ok(page
            .find_all(page.root(), "table#tor-tbl > tbody > tr")
            .into_iter()
            .filter_map(|row| self.parse_row(&page, row))
            .collect())
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        common::is_page(response) && !response.text(WINDOWS_1251).contains(LOGGED_IN)
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let form = [
            ("login_username".to_string(), self.username.clone()),
            ("login_password".to_string(), self.password.clone()),
            ("login".to_string(), "Login".to_string()),
        ];
        let mut req =
            HttpRequest::post(format!("{}forum/login.php", self.base_url)).form(&form, WINDOWS_1251);
        req.follow_redirects = true;
        req.timeout = Some(session.timeout);
        let response = session.http.send(&req).await?;
        let text = response.text(WINDOWS_1251);
        if !text.contains(LOGGED_IN) {
            let page = Page::parse(&text);
            let message = page
                .text_of(page.root(), "h4[class=\"warnColor1 tCenter mrg_16\"]")
                .unwrap_or_else(|| "Unknown error message, please report".to_string());
            return Err(IndexerError::Auth(message));
        }
        Ok(session_in_client())
    }
}
