//! Pictures, kept in the data directory and served from there.
//!
//! A picture is asked for by the address a provider lists it under. The first time, it is
//! fetched through the application's HTTP client, within the rate limit of the provider the
//! host belongs to, and stored under `metadata/images` in the data directory. After that it
//! is served from the file. Only hosts that a provider declares as serving pictures are
//! fetched from, and only over https, so the address cannot be used to make the application
//! read anything else.
//!
//! Like Sonarr's media covers, a picture can be had at a smaller height: 500 or 250 pixels
//! (the sizes of posters and headshots), 360 or 180 (fanart and screenshots), 70 or 35
//! (banners). The copy keeps the proportions, is made the first time it is asked for and is
//! stored beside the original, as JPEG of quality 92, or as PNG when the picture has
//! transparency. A picture is never made larger than it is.
//!
//! A stored picture is asked for again after thirty days, with its validators. When its
//! host cannot be reached, the stored one is served.

use std::io::Cursor;
use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, Utc};
use image::ImageFormat;
use mediarr_db::sea_orm::sea_query::{Expr, Func, OnConflict};
use mediarr_db::sea_orm::{
    ActiveValue::Set, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};
use mediarr_http::{Request, StatusCode, Url};

use crate::entity::image as image_row;
use crate::error::{Error, Result};
use crate::fetch::{Mode, Runtime};
use crate::gateway::Gateway;
use crate::settings::MetadataSettings;

/// The heights a picture can be had at, besides its own.
pub const HEIGHTS: [u32; 6] = [35, 70, 180, 250, 360, 500];
/// How long a stored picture is served without asking its host again.
const LIFETIME: Duration = Duration::from_secs(30 * 24 * 3600);
/// The largest picture that is fetched.
const LARGEST: usize = 32 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(60);
/// The file name extensions a resized copy can have.
const COPIES: [&str; 2] = ["jpg", "png"];

/// A picture ready to be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
    /// The stored picture is past its time and its host could not be asked.
    pub stale: bool,
}

fn content_type(extension: &str) -> &'static str {
    match extension {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    }
}

/// A copy of a picture at `height`, with the extension of the format it was written in.
fn resized(original: &[u8], height: u32) -> std::result::Result<(Vec<u8>, &'static str), String> {
    let picture = image::load_from_memory(original).map_err(|error| error.to_string())?;
    let width = (u64::from(picture.width()) * u64::from(height) / u64::from(picture.height().max(1))).max(1);
    let small = picture.resize_exact(width as u32, height, image::imageops::FilterType::Lanczos3);
    let mut out = Vec::new();
    if small.color().has_alpha() {
        small.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).map_err(|error| error.to_string())?;
        Ok((out, "png"))
    } else {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
        small.to_rgb8().write_with_encoder(encoder).map_err(|error| error.to_string())?;
        Ok((out, "jpg"))
    }
}

fn later(from: DateTime<Utc>, by: Duration) -> DateTime<Utc> {
    from + chrono::Duration::from_std(by).unwrap_or(chrono::Duration::MAX)
}

impl Gateway {
    fn image_folder(&self, row: &image_row::Model) -> PathBuf {
        self.fs.app_data().join("metadata").join("images").join(format!("{:02x}", row.id.rem_euclid(256)))
    }

    fn original_file(&self, row: &image_row::Model) -> PathBuf {
        self.image_folder(row).join(format!("{}.{}", row.id, row.extension))
    }

    fn copy_file(&self, row: &image_row::Model, height: u32, extension: &str) -> PathBuf {
        self.image_folder(row).join(format!("{}-{height}.{extension}", row.id))
    }

    /// The provider whose pictures are served from the host of `url`.
    fn image_host(&self, url: &Url) -> Result<&std::sync::Arc<Runtime>> {
        let host = url.host_str().unwrap_or_default();
        let serves = |runtime: &&std::sync::Arc<Runtime>| {
            runtime.provider.info().hosts.iter().any(|known| known.images && known.covers(host))
        };
        self.runtimes.iter().find(serves).filter(|_| url.scheme() == "https").ok_or_else(|| {
            Error::invalid(
                "pictures are fetched over https from the picture hosts of the metadata providers only",
            )
        })
    }

    /// The picture at `url`, at its own size or at one of [`HEIGHTS`].
    pub async fn image(&self, url: &str, height: Option<u32>) -> Result<Picture> {
        if let Some(height) = height
            && !HEIGHTS.contains(&height)
        {
            return Err(Error::invalid(
                "a picture can be had at its own size or at a height of 35, 70, 180, 250, 360 or 500 pixels",
            ));
        }
        let parsed =
            Url::parse(url).map_err(|_| Error::invalid("the address of the picture is not an address"))?;
        let runtime = self.image_host(&parsed)?;
        let key = parsed.to_string();
        let known = image_row::Entity::find()
            .filter(image_row::Column::Url.eq(&key))
            .one(self.shared.db.conn())
            .await?;
        let now = mediarr_db::now();
        let mut stale = false;
        let row = match known {
            Some(row) if row.expires_at > now && self.fs.exists(&self.original_file(&row)).await => row,
            known => match self.fetch_image(runtime, &parsed, &key, known.as_ref()).await {
                Ok(row) => row,
                Err(error) => {
                    let unanswered = matches!(
                        error,
                        Error::RateLimited { .. } | Error::Unreachable { .. } | Error::Unexpected { .. }
                    );
                    match known {
                        Some(row) if unanswered && self.fs.exists(&self.original_file(&row)).await => {
                            stale = true;
                            row
                        }
                        _ => return Err(error),
                    }
                }
            },
        };
        if now - row.last_used_at > chrono::Duration::hours(1) {
            image_row::Entity::update_many()
                .col_expr(image_row::Column::LastUsedAt, Expr::value(now))
                .filter(image_row::Column::Id.eq(row.id))
                .exec(self.shared.db.conn())
                .await?;
        }
        let wanted = height.filter(|height| i64::from(*height) < i64::from(row.height));
        let Some(height) = wanted else {
            let bytes = self.fs.read(&self.original_file(&row)).await?;
            return Ok(Picture { content_type: content_type(&row.extension), bytes, stale });
        };
        for extension in COPIES {
            let file = self.copy_file(&row, height, extension);
            if self.fs.exists(&file).await {
                return Ok(Picture {
                    content_type: content_type(extension),
                    bytes: self.fs.read(&file).await?,
                    stale,
                });
            }
        }
        let original = self.fs.read(&self.original_file(&row)).await?;
        let (bytes, extension) = tokio::task::spawn_blocking(move || resized(&original, height))
            .await
            .map_err(|error| Error::Internal(format!("the picture could not be resized: {error}")))?
            .map_err(|error| Error::Internal(format!("the picture could not be resized: {error}")))?;
        self.fs.write_atomic(&self.copy_file(&row, height, extension), &bytes).await?;
        image_row::Entity::update_many()
            .col_expr(
                image_row::Column::VariantSize,
                mediarr_db::sea_orm::sea_query::ExprTrait::add(Expr::col(image_row::Column::VariantSize), bytes.len() as i64),
            )
            .filter(image_row::Column::Id.eq(row.id))
            .exec(self.shared.db.conn())
            .await?;
        Ok(Picture { content_type: content_type(extension), bytes, stale })
    }

    /// Fetches a picture from its host and stores it, or confirms the stored one.
    async fn fetch_image(
        &self,
        runtime: &std::sync::Arc<Runtime>,
        url: &Url,
        key: &str,
        known: Option<&image_row::Model>,
    ) -> Result<image_row::Model> {
        let name = runtime.provider.info().name.to_string();
        let unexpected =
            |detail: String| Error::Unexpected { provider: name.clone(), detail: runtime.redact(&detail) };
        let session = self.session(runtime, Mode::Normal);
        let patience =
            Duration::from_secs(self.shared.settings.get::<MetadataSettings>().longest_wait_seconds);
        session.wait(patience).await?;
        let (agent, _) = self.shared.user_agent(runtime);
        let mut headers = vec![("accept", "image/*".to_string()), ("user-agent", agent)];
        // The stored file can only be confirmed while it is still there.
        if let Some(row) = known
            && self.fs.exists(&self.original_file(row)).await
        {
            headers.extend(row.etag.clone().map(|etag| ("if-none-match", etag)));
            headers.extend(row.last_modified.clone().map(|modified| ("if-modified-since", modified)));
        }
        let mut request =
            Request::get(url.as_str()).map_err(|error| unexpected(error.to_string()))?.timeout(TIMEOUT);
        for (header, value) in &headers {
            request = request.header(header, value).map_err(|error| unexpected(error.to_string()))?;
        }
        let mut response = self.shared.http.execute(request).await.map_err(|error| Error::Unreachable {
            provider: name.clone(),
            detail: runtime.redact(&error.to_string()),
        })?;
        let status = response.status();
        let header = |name: &str| {
            response.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_string)
        };
        let now = mediarr_db::now();
        if status == StatusCode::NOT_MODIFIED
            && let Some(row) = known
        {
            image_row::Entity::update_many()
                .col_expr(image_row::Column::ExpiresAt, Expr::value(later(now, LIFETIME)))
                .filter(image_row::Column::Id.eq(row.id))
                .exec(self.shared.db.conn())
                .await?;
            return Ok(image_row::Model { expires_at: later(now, LIFETIME), ..row.clone() });
        }
        if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
            return Err(Error::not_found(format!("the picture at {name}")));
        }
        if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE {
            let seconds = header("retry-after").and_then(|value| value.trim().parse().ok()).unwrap_or(5);
            let retry_after = Duration::from_secs(seconds);
            runtime.limiter.hold(retry_after);
            return Err(Error::RateLimited { provider: name, retry_after });
        }
        if !status.is_success() {
            return Err(unexpected(format!("its picture host answered {status}")));
        }
        let (etag, last_modified) = (header("etag"), header("last-modified"));
        let mut bytes: Vec<u8> = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if bytes.len() + chunk.len() > LARGEST => {
                    return Err(unexpected("the picture is larger than any picture should be".into()));
                }
                Ok(Some(chunk)) => bytes.extend_from_slice(&chunk),
                Ok(None) => break,
                Err(error) => {
                    return Err(Error::Unreachable {
                        provider: name,
                        detail: runtime.redact(&error.to_string()),
                    });
                }
            }
        }
        let extension = match image::guess_format(&bytes) {
            Ok(ImageFormat::Jpeg) => "jpg",
            Ok(ImageFormat::Png) => "png",
            Ok(ImageFormat::WebP) => "webp",
            _ => {
                return Err(unexpected(
                    "what its picture host sent is not a JPEG, PNG or WebP picture".into(),
                ));
            }
        };
        let (width, height) = image::ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .map_err(|error| unexpected(error.to_string()))?
            .into_dimensions()
            .map_err(|error| unexpected(format!("the picture cannot be read: {error}")))?;
        if let Some(row) = known {
            self.remove_image_files(row).await;
        }
        let row = image_row::ActiveModel {
            url: Set(key.to_string()),
            provider: Set(runtime.id().to_string()),
            content_type: Set(content_type(extension).to_string()),
            extension: Set(extension.to_string()),
            width: Set(i32::try_from(width).unwrap_or(i32::MAX)),
            height: Set(i32::try_from(height).unwrap_or(i32::MAX)),
            size: Set(bytes.len() as i64),
            variant_size: Set(0),
            etag: Set(etag),
            last_modified: Set(last_modified),
            fetched_at: Set(now),
            expires_at: Set(later(now, LIFETIME)),
            last_used_at: Set(now),
            ..Default::default()
        };
        image_row::Entity::insert(row)
            .on_conflict(
                OnConflict::column(image_row::Column::Url)
                    .update_columns([
                        image_row::Column::Provider,
                        image_row::Column::ContentType,
                        image_row::Column::Extension,
                        image_row::Column::Width,
                        image_row::Column::Height,
                        image_row::Column::Size,
                        image_row::Column::VariantSize,
                        image_row::Column::Etag,
                        image_row::Column::LastModified,
                        image_row::Column::FetchedAt,
                        image_row::Column::ExpiresAt,
                        image_row::Column::LastUsedAt,
                    ])
                    .to_owned(),
            )
            .exec(self.shared.db.conn())
            .await?;
        let row = image_row::Entity::find()
            .filter(image_row::Column::Url.eq(key))
            .one(self.shared.db.conn())
            .await?
            .ok_or_else(|| Error::Internal("the picture was stored and is not there".into()))?;
        self.fs.create_dir_all(&self.image_folder(&row)).await?;
        self.fs.write_atomic(&self.original_file(&row), &bytes).await?;
        Ok(row)
    }

    /// Removes the stored original of a picture and every copy made of it.
    async fn remove_image_files(&self, row: &image_row::Model) {
        let mut files = vec![self.original_file(row)];
        for extension in ["jpg", "png", "webp"].into_iter().filter(|extension| *extension != row.extension) {
            files.push(self.image_folder(row).join(format!("{}.{extension}", row.id)));
        }
        for height in HEIGHTS {
            files.extend(COPIES.into_iter().map(|extension| self.copy_file(row, height, extension)));
        }
        for file in files {
            if self.fs.exists(&file).await
                && let Err(error) = self.fs.remove_file(&file).await
            {
                tracing::warn!(file = %file.display(), %error, "a stored picture could not be removed");
            }
        }
    }

    async fn remove_images(&self, rows: Vec<image_row::Model>) -> Result<u64> {
        let mut removed = 0;
        for row in rows {
            self.remove_image_files(&row).await;
            removed +=
                image_row::Entity::delete_by_id(row.id).exec(self.shared.db.conn()).await?.rows_affected;
        }
        Ok(removed)
    }

    /// How many pictures are kept and how many bytes they take, copies included.
    pub(crate) async fn image_totals(&self) -> Result<(i64, i64)> {
        let count = image_row::Entity::find().count(self.shared.db.conn()).await?;
        let sums: Option<(Option<i64>, Option<i64>)> = image_row::Entity::find()
            .select_only()
            .column_as(Expr::from(Func::cast_as(Func::sum(Expr::col(image_row::Column::Size)), "bigint")), "size")
            .column_as(Expr::from(Func::cast_as(Func::sum(Expr::col(image_row::Column::VariantSize)), "bigint")), "variant_size")
            .into_tuple()
            .one(self.shared.db.conn())
            .await?;
        let (size, copies) = sums.unwrap_or_default();
        Ok((i64::try_from(count).unwrap_or(i64::MAX), size.unwrap_or(0) + copies.unwrap_or(0)))
    }

    /// Removes every stored picture, or those of one provider.
    pub(crate) async fn purge_images(&self, provider: Option<&str>) -> Result<u64> {
        let mut removed = 0;
        loop {
            let mut query = image_row::Entity::find();
            if let Some(provider) = provider {
                query = query.filter(image_row::Column::Provider.eq(provider));
            }
            let rows =
                query.order_by_asc(image_row::Column::Id).limit(200).all(self.shared.db.conn()).await?;
            if rows.is_empty() {
                return Ok(removed);
            }
            removed += self.remove_images(rows).await?;
        }
    }

    /// Removes pictures nobody asked for in `keep`, then the least recently used ones until
    /// at most `max_bytes` are kept.
    pub(crate) async fn prune_images(&self, keep: Duration, max_bytes: u64) -> Result<u64> {
        let cutoff = mediarr_db::now() - chrono::Duration::from_std(keep).unwrap_or(chrono::Duration::MAX);
        let mut removed = 0;
        loop {
            let rows = image_row::Entity::find()
                .filter(image_row::Column::LastUsedAt.lte(cutoff))
                .limit(200)
                .all(self.shared.db.conn())
                .await?;
            if rows.is_empty() {
                break;
            }
            removed += self.remove_images(rows).await?;
        }
        loop {
            let total = u64::try_from(self.image_totals().await?.1).unwrap_or(0);
            if total <= max_bytes {
                break;
            }
            let rows = image_row::Entity::find()
                .order_by_asc(image_row::Column::LastUsedAt)
                .order_by_asc(image_row::Column::Id)
                .limit(50)
                .all(self.shared.db.conn())
                .await?;
            if rows.is_empty() {
                break;
            }
            let mut over = total - max_bytes;
            let mut going = Vec::new();
            for row in rows {
                if over == 0 {
                    break;
                }
                over = over.saturating_sub(u64::try_from(row.size + row.variant_size).unwrap_or(0).max(1));
                going.push(row);
            }
            removed += self.remove_images(going).await?;
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32, alpha: bool) -> Vec<u8> {
        let mut out = Vec::new();
        if alpha {
            let image = image::RgbaImage::from_fn(width, height, |x, y| {
                image::Rgba([x as u8, y as u8, 90, (x % 2 * 255) as u8])
            });
            image.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        } else {
            let image = image::RgbImage::from_fn(width, height, |x, y| image::Rgb([x as u8, y as u8, 90]));
            image.write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg).unwrap();
        }
        out
    }

    #[test]
    fn a_copy_has_the_height_asked_for_and_the_proportions_of_the_original() {
        let (bytes, extension) = resized(&picture(400, 600, false), 250).unwrap();
        assert_eq!(extension, "jpg");
        assert_eq!(image::guess_format(&bytes).unwrap(), ImageFormat::Jpeg);
        let copy = image::load_from_memory(&bytes).unwrap();
        assert_eq!((copy.width(), copy.height()), (166, 250));

        // A wide banner keeps its width in proportion too.
        let (bytes, _) = resized(&picture(758, 140, false), 35).unwrap();
        let copy = image::load_from_memory(&bytes).unwrap();
        assert_eq!((copy.width(), copy.height()), (189, 35));
    }

    #[test]
    fn a_picture_with_transparency_stays_transparent() {
        let (bytes, extension) = resized(&picture(200, 200, true), 70).unwrap();
        assert_eq!(extension, "png");
        let copy = image::load_from_memory(&bytes).unwrap();
        assert!(copy.color().has_alpha());
        assert_eq!((copy.width(), copy.height()), (70, 70));
    }

    #[test]
    fn bytes_that_are_not_a_picture_are_refused() {
        assert!(resized(b"<html>not a picture</html>", 70).is_err());
    }
}
