//! The release pipeline: quality definitions, quality, release and delay profiles, custom
//! formats, naming, the parse tool and decisions on releases, per media type.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_releases::custom_formats::{self, ConditionSchema, CustomFormat, CustomFormatDraft};
use mediarr_releases::kind::ReleaseKind;
use mediarr_releases::language::Language;
use mediarr_releases::naming::{self, NamingConfig, NamingExamples, NamingToken};
use mediarr_releases::profiles::{DelayProfile, QualityDefinition, QualityProfile, ReleaseProfile};
use mediarr_releases::quality::{self, Modifier, Quality, QualitySource};
use mediarr_releases::service::{
    CustomFormatInput, DelayProfileInput, QualityDefinitionInput, QualityProfileInput, ReleaseMediaType,
    ReleaseProfileInput, Releases,
};

use mediarr_downloads::grab::GrabResult;
use mediarr_releases::decision::DecisionSource;
use mediarr_releases::parser::model::ParsedRelease;
use mediarr_releases::search::{AutomaticSearchResult, ReleaseSearch, SearchRequest, SearchedRelease};

use super::downloads::{SafeMode, Unavailable};
use super::{ApiError, ApiResult, Body, Path, Query, answers};

fn service(core: &Core) -> Result<Arc<Releases>, ApiError> {
    core.service::<Releases>().ok_or_else(|| ApiError {
        status: StatusCode::SERVICE_UNAVAILABLE,
        code: "internal",
        message: "the release pipeline is not running".into(),
    })
}

/// Names the media type a request is about.
#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct MediaTypeParam {
    /// The media type, for example `movie`.
    pub media_type: String,
}

/// A source a custom format can name, with the number it is stored as.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CatalogOption {
    pub value: i32,
    pub name: String,
}

/// Everything a media type's releases are described in: its qualities, languages, sources,
/// resolutions and modifiers, and the unit and limit of definition sizes.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseCatalog {
    pub media_type: String,
    pub kind: ReleaseKind,
    pub qualities: Vec<Quality>,
    pub languages: Vec<Language>,
    pub sources: Vec<CatalogOption>,
    pub resolutions: Vec<CatalogOption>,
    pub modifiers: Vec<CatalogOption>,
    pub size_unit: String,
    pub size_limit: f64,
}

/// The media types that have quality profiles, custom formats and naming, and the kind of
/// their releases.
#[utoipa::path(get, path = "/release/mediatype", operation_id = "releaseMediaTypes", tag = "Releases",
    responses((status = 200, description = "The media types", body = [ReleaseMediaType]), answers::Internal))]
pub async fn media_types(State(core): State<Core>) -> ApiResult<Vec<ReleaseMediaType>> {
    Ok(Json(service(&core)?.media_types().to_vec()))
}

/// What the media type's releases are described in.
#[utoipa::path(get, path = "/release/catalog", operation_id = "releaseCatalog", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "The catalog", body = ReleaseCatalog), answers::Invalid, answers::Internal))]
pub async fn catalog(State(core): State<Core>, Query(p): Query<MediaTypeParam>) -> ApiResult<ReleaseCatalog> {
    let kind = service(&core)?.kind_of(&p.media_type)?;
    let option = |value: i32, name: &str| CatalogOption { value, name: name.to_string() };
    Ok(Json(ReleaseCatalog {
        media_type: p.media_type,
        kind,
        qualities: quality::catalog(kind).to_vec(),
        languages: Language::all(),
        sources: QualitySource::for_kind(kind)
            .into_iter()
            .map(|s| option(s.upstream_id(kind), s.label()))
            .collect(),
        resolutions: if kind.is_video() {
            quality::resolutions().into_iter().map(|(v, n)| option(v, n)).collect()
        } else {
            Vec::new()
        },
        modifiers: if kind == ReleaseKind::Movie {
            Modifier::ALL.into_iter().map(|m| option(m.upstream_id(), m.label())).collect()
        } else {
            Vec::new()
        },
        size_unit: quality::size_unit(kind).to_string(),
        size_limit: quality::size_limit(kind),
    }))
}

// ----- quality definitions ------------------------------------------------------------------

/// The definitions of the media type's qualities.
#[utoipa::path(get, path = "/qualitydefinition", operation_id = "listQualityDefinitions", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "The definitions", body = [QualityDefinition]), answers::Invalid, answers::Internal))]
pub async fn definitions(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
) -> ApiResult<Vec<QualityDefinition>> {
    Ok(Json(service(&core)?.definitions(&p.media_type).await?))
}

/// Changes the titles and sizes of qualities; those not given stay as they are.
#[utoipa::path(put, path = "/qualitydefinition", operation_id = "updateQualityDefinitions", tag = "Releases", params(MediaTypeParam),
    request_body = [QualityDefinitionInput],
    responses((status = 200, description = "Every definition", body = [QualityDefinition]), answers::Invalid, answers::OtherSite,
        answers::NotFound, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn update_definitions(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
    Body(changes): Body<Vec<QualityDefinitionInput>>,
) -> ApiResult<Vec<QualityDefinition>> {
    Ok(Json(service(&core)?.update_definitions(&p.media_type, changes).await?))
}

/// One quality definition.
#[utoipa::path(get, path = "/qualitydefinition/{id}", operation_id = "getQualityDefinition", tag = "Releases",
    params(("id", description = "Id of the definition")),
    responses((status = 200, description = "The definition", body = QualityDefinition), answers::NotFound, answers::Internal))]
pub async fn definition(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<QualityDefinition> {
    Ok(Json(service(&core)?.definition(id).await?))
}

/// Changes the title and sizes of one quality definition.
#[utoipa::path(put, path = "/qualitydefinition/{id}", operation_id = "updateQualityDefinition", tag = "Releases",
    params(("id", description = "Id of the definition")),
    request_body = QualityDefinitionInput,
    responses((status = 200, description = "The definition", body = QualityDefinition), answers::Invalid, answers::OtherSite,
        answers::NotFound, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn update_definition(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<QualityDefinitionInput>,
) -> ApiResult<QualityDefinition> {
    Ok(Json(service(&core)?.update_definition(id, change).await?))
}

/// Puts every definition of the media type back to upstream's titles and sizes.
#[utoipa::path(post, path = "/qualitydefinition/reset", operation_id = "resetQualityDefinitions", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "Every definition", body = [QualityDefinition]), answers::Invalid, answers::OtherSite, answers::Internal))]
pub async fn reset_definitions(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
) -> ApiResult<Vec<QualityDefinition>> {
    Ok(Json(service(&core)?.reset_definitions(&p.media_type).await?))
}

// ----- quality profiles ---------------------------------------------------------------------

/// The quality profiles of a media type.
#[utoipa::path(get, path = "/qualityprofile", operation_id = "listQualityProfiles", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "The profiles", body = [QualityProfile]), answers::Invalid, answers::Internal))]
pub async fn quality_profiles(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
) -> ApiResult<Vec<QualityProfile>> {
    Ok(Json(service(&core)?.quality_profiles(&p.media_type).await?))
}

/// A new profile of the media type as it starts out: every quality, none allowed.
#[utoipa::path(get, path = "/qualityprofile/schema", operation_id = "qualityProfileSchema", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "The template", body = QualityProfile), answers::Invalid, answers::Internal))]
pub async fn quality_profile_schema(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
) -> ApiResult<QualityProfile> {
    Ok(Json(service(&core)?.quality_profile_schema(&p.media_type).await?))
}

/// Adds a quality profile.
#[utoipa::path(post, path = "/qualityprofile", operation_id = "createQualityProfile", tag = "Releases", params(MediaTypeParam),
    request_body = QualityProfileInput,
    responses((status = 201, description = "The new profile", body = QualityProfile), answers::Invalid, answers::OtherSite, answers::Conflict,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create_quality_profile(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
    Body(input): Body<QualityProfileInput>,
) -> Result<(StatusCode, Json<QualityProfile>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create_quality_profile(&p.media_type, input).await?)))
}

/// One quality profile.
#[utoipa::path(get, path = "/qualityprofile/{id}", operation_id = "getQualityProfile", tag = "Releases",
    params(("id", description = "Id of the profile")),
    responses((status = 200, description = "The profile", body = QualityProfile), answers::NotFound, answers::Internal))]
pub async fn quality_profile(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<QualityProfile> {
    Ok(Json(service(&core)?.quality_profile(id).await?))
}

/// Changes a quality profile.
#[utoipa::path(put, path = "/qualityprofile/{id}", operation_id = "updateQualityProfile", tag = "Releases",
    params(("id", description = "Id of the profile")), request_body = QualityProfileInput,
    responses((status = 200, description = "The changed profile", body = QualityProfile), answers::Invalid, answers::OtherSite, answers::NotFound,
        answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn update_quality_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<QualityProfileInput>,
) -> ApiResult<QualityProfile> {
    Ok(Json(service(&core)?.update_quality_profile(id, input).await?))
}

/// Deletes a quality profile no version uses.
#[utoipa::path(delete, path = "/qualityprofile/{id}", operation_id = "deleteQualityProfile", tag = "Releases",
    params(("id", description = "Id of the profile")),
    responses((status = 204, description = "Deleted"), answers::OtherSite, answers::NotFound, answers::Conflict, answers::Internal))]
pub async fn delete_quality_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    service(&core)?.delete_quality_profile(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- custom formats -----------------------------------------------------------------------

/// The custom formats of a media type.
#[utoipa::path(get, path = "/customformat", operation_id = "listCustomFormats", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "The formats", body = [CustomFormat]), answers::Invalid, answers::Internal))]
pub async fn custom_formats(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
) -> ApiResult<Vec<CustomFormat>> {
    Ok(Json(service(&core)?.custom_formats(&p.media_type).await?))
}

/// The conditions a custom format of the media type can have, with their fields.
#[utoipa::path(get, path = "/customformat/schema", operation_id = "customFormatSchema", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "The conditions", body = [ConditionSchema]), answers::Invalid, answers::Internal))]
pub async fn custom_format_schema(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
) -> ApiResult<Vec<ConditionSchema>> {
    let kind = service(&core)?.kind_of(&p.media_type)?;
    Ok(Json(custom_formats::condition_schema(kind)))
}

/// Adds a custom format.
#[utoipa::path(post, path = "/customformat", operation_id = "createCustomFormat", tag = "Releases", params(MediaTypeParam),
    request_body = CustomFormatInput,
    responses((status = 201, description = "The new format", body = CustomFormat), answers::Invalid, answers::OtherSite, answers::Conflict,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create_custom_format(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
    Body(input): Body<CustomFormatInput>,
) -> Result<(StatusCode, Json<CustomFormat>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create_custom_format(&p.media_type, input).await?)))
}

/// Imports custom formats written as upstream or the TRaSH guides export them: one format or
/// a list of them, `fields` as an object or as a list of `{name, value}`. All are added, or
/// none.
#[utoipa::path(post, path = "/customformat/import", operation_id = "importCustomFormats", tag = "Releases", params(MediaTypeParam),
    request_body(content = Object, description = "A custom format, or a list of them, as exported"),
    responses((status = 201, description = "The new formats", body = [CustomFormat]), answers::Invalid, answers::OtherSite, answers::Conflict,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn import_custom_formats(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
    Body(document): Body<serde_json::Value>,
) -> Result<(StatusCode, Json<Vec<CustomFormat>>), ApiError> {
    let releases = service(&core)?;
    let kind = releases.kind_of(&p.media_type)?;
    let drafts: Vec<CustomFormatDraft> =
        custom_formats::import_json_for(&document, kind).map_err(ApiError::invalid)?;
    let inputs = drafts
        .into_iter()
        .map(|d| CustomFormatInput {
            name: d.name,
            include_custom_format_when_renaming: d.include_custom_format_when_renaming,
            specifications: d.specifications,
        })
        .collect();
    Ok((StatusCode::CREATED, Json(releases.create_custom_formats(&p.media_type, inputs).await?)))
}

/// Ids of custom formats.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomFormatIds {
    pub ids: Vec<i64>,
}

/// A change to several custom formats; what is left out stays as it is.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomFormatBulkChange {
    pub ids: Vec<i64>,
    #[serde(default)]
    pub include_custom_format_when_renaming: Option<bool>,
}

/// Changes several custom formats: all of them or none.
#[utoipa::path(put, path = "/customformat/bulk", operation_id = "updateCustomFormats", tag = "Releases",
    request_body = CustomFormatBulkChange,
    responses((status = 200, description = "The formats as they are now", body = [CustomFormat]), answers::OtherSite, answers::NotFound,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Invalid, answers::Internal))]
pub async fn update_custom_formats(
    State(core): State<Core>,
    Body(change): Body<CustomFormatBulkChange>,
) -> ApiResult<Vec<CustomFormat>> {
    Ok(Json(
        service(&core)?
            .bulk_update_custom_formats(&change.ids, change.include_custom_format_when_renaming)
            .await?,
    ))
}

/// Deletes several custom formats: all of them or none.
#[utoipa::path(delete, path = "/customformat/bulk", operation_id = "deleteCustomFormats", tag = "Releases",
    request_body = CustomFormatIds,
    responses((status = 204, description = "Deleted"), answers::OtherSite, answers::NotFound,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Invalid, answers::Internal))]
pub async fn delete_custom_formats(
    State(core): State<Core>,
    Body(ids): Body<CustomFormatIds>,
) -> Result<StatusCode, ApiError> {
    service(&core)?.delete_custom_formats(&ids.ids).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// One custom format.
#[utoipa::path(get, path = "/customformat/{id}", operation_id = "getCustomFormat", tag = "Releases",
    params(("id", description = "Id of the format")),
    responses((status = 200, description = "The format", body = CustomFormat), answers::NotFound, answers::Internal))]
pub async fn custom_format(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<CustomFormat> {
    Ok(Json(service(&core)?.custom_format(id).await?))
}

/// A custom format as upstream and the TRaSH guides write it, to be imported elsewhere.
#[utoipa::path(get, path = "/customformat/{id}/export", operation_id = "exportCustomFormat", tag = "Releases",
    params(("id", description = "Id of the format")),
    responses((status = 200, description = "The format as exported", body = Object), answers::NotFound, answers::Internal))]
pub async fn export_custom_format(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> ApiResult<serde_json::Value> {
    let releases = service(&core)?;
    let format = releases.custom_format(id).await?;
    let kind = releases.kind_of(&format.media_type)?;
    Ok(Json(custom_formats::export_json_for(&format, kind)))
}

/// Changes a custom format.
#[utoipa::path(put, path = "/customformat/{id}", operation_id = "updateCustomFormat", tag = "Releases",
    params(("id", description = "Id of the format")), request_body = CustomFormatInput,
    responses((status = 200, description = "The changed format", body = CustomFormat), answers::Invalid, answers::OtherSite, answers::NotFound,
        answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn update_custom_format(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<CustomFormatInput>,
) -> ApiResult<CustomFormat> {
    Ok(Json(service(&core)?.update_custom_format(id, input).await?))
}

/// Deletes a custom format; profiles stop scoring it.
#[utoipa::path(delete, path = "/customformat/{id}", operation_id = "deleteCustomFormat", tag = "Releases",
    params(("id", description = "Id of the format")),
    responses((status = 204, description = "Deleted"), answers::OtherSite, answers::NotFound, answers::Internal))]
pub async fn delete_custom_format(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    service(&core)?.delete_custom_formats(&[id]).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- release profiles ---------------------------------------------------------------------

/// The release profiles of a media type.
#[utoipa::path(get, path = "/releaseprofile", operation_id = "listReleaseProfiles", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "The profiles", body = [ReleaseProfile]), answers::Invalid, answers::Internal))]
pub async fn release_profiles(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
) -> ApiResult<Vec<ReleaseProfile>> {
    Ok(Json(service(&core)?.release_profiles(&p.media_type).await?))
}

/// Adds a release profile.
#[utoipa::path(post, path = "/releaseprofile", operation_id = "createReleaseProfile", tag = "Releases", params(MediaTypeParam),
    request_body = ReleaseProfileInput,
    responses((status = 201, description = "The new profile", body = ReleaseProfile), answers::Invalid, answers::OtherSite,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create_release_profile(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
    Body(input): Body<ReleaseProfileInput>,
) -> Result<(StatusCode, Json<ReleaseProfile>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create_release_profile(&p.media_type, input).await?)))
}

/// One release profile.
#[utoipa::path(get, path = "/releaseprofile/{id}", operation_id = "getReleaseProfile", tag = "Releases",
    params(("id", description = "Id of the profile")),
    responses((status = 200, description = "The profile", body = ReleaseProfile), answers::NotFound, answers::Internal))]
pub async fn release_profile(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<ReleaseProfile> {
    Ok(Json(service(&core)?.release_profile(id).await?))
}

/// Changes a release profile.
#[utoipa::path(put, path = "/releaseprofile/{id}", operation_id = "updateReleaseProfile", tag = "Releases",
    params(("id", description = "Id of the profile")), request_body = ReleaseProfileInput,
    responses((status = 200, description = "The changed profile", body = ReleaseProfile), answers::Invalid, answers::OtherSite, answers::NotFound,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn update_release_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<ReleaseProfileInput>,
) -> ApiResult<ReleaseProfile> {
    Ok(Json(service(&core)?.update_release_profile(id, input).await?))
}

/// Deletes a release profile.
#[utoipa::path(delete, path = "/releaseprofile/{id}", operation_id = "deleteReleaseProfile", tag = "Releases",
    params(("id", description = "Id of the profile")),
    responses((status = 204, description = "Deleted"), answers::OtherSite, answers::NotFound, answers::Internal))]
pub async fn delete_release_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    service(&core)?.delete_release_profile(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- delay profiles -----------------------------------------------------------------------

/// The delay profiles of a media type in their order, the default last.
#[utoipa::path(get, path = "/delayprofile", operation_id = "listDelayProfiles", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "The profiles", body = [DelayProfile]), answers::Invalid, answers::Internal))]
pub async fn delay_profiles(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
) -> ApiResult<Vec<DelayProfile>> {
    Ok(Json(service(&core)?.delay_profiles(&p.media_type).await?))
}

/// Adds a delay profile, before the default one. It needs at least one tag.
#[utoipa::path(post, path = "/delayprofile", operation_id = "createDelayProfile", tag = "Releases", params(MediaTypeParam),
    request_body = DelayProfileInput,
    responses((status = 201, description = "The new profile", body = DelayProfile), answers::Invalid, answers::OtherSite,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create_delay_profile(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
    Body(input): Body<DelayProfileInput>,
) -> Result<(StatusCode, Json<DelayProfile>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create_delay_profile(&p.media_type, input).await?)))
}

/// One delay profile.
#[utoipa::path(get, path = "/delayprofile/{id}", operation_id = "getDelayProfile", tag = "Releases",
    params(("id", description = "Id of the profile")),
    responses((status = 200, description = "The profile", body = DelayProfile), answers::NotFound, answers::Internal))]
pub async fn delay_profile(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<DelayProfile> {
    Ok(Json(service(&core)?.delay_profile(id).await?))
}

/// Changes a delay profile. The default one cannot be given tags.
#[utoipa::path(put, path = "/delayprofile/{id}", operation_id = "updateDelayProfile", tag = "Releases",
    params(("id", description = "Id of the profile")), request_body = DelayProfileInput,
    responses((status = 200, description = "The changed profile", body = DelayProfile), answers::Invalid, answers::OtherSite, answers::NotFound,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn update_delay_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<DelayProfileInput>,
) -> ApiResult<DelayProfile> {
    Ok(Json(service(&core)?.update_delay_profile(id, input).await?))
}

/// Deletes a delay profile other than the default.
#[utoipa::path(delete, path = "/delayprofile/{id}", operation_id = "deleteDelayProfile", tag = "Releases",
    params(("id", description = "Id of the profile")),
    responses((status = 204, description = "Deleted"), answers::OtherSite, answers::NotFound, answers::Conflict, answers::Internal))]
pub async fn delete_delay_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    service(&core)?.delete_delay_profile(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Where a delay profile goes.
#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ReorderParams {
    /// The profile it comes right after; left out, it goes first.
    pub after: Option<i64>,
}

/// Moves a delay profile in the order; the default stays last.
#[utoipa::path(put, path = "/delayprofile/{id}/reorder", operation_id = "reorderDelayProfile", tag = "Releases",
    params(("id", description = "Id of the profile"), ReorderParams),
    responses((status = 200, description = "The profiles in their new order", body = [DelayProfile]), answers::Invalid, answers::OtherSite,
        answers::NotFound, answers::Conflict, answers::Internal))]
pub async fn reorder_delay_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(p): Query<ReorderParams>,
) -> ApiResult<Vec<DelayProfile>> {
    Ok(Json(service(&core)?.reorder_delay_profile(id, p.after).await?))
}

// ----- naming -------------------------------------------------------------------------------

/// The naming formats of a media type.
#[utoipa::path(get, path = "/naming", operation_id = "getNaming", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "The formats", body = NamingConfig), answers::Invalid, answers::Internal))]
pub async fn get_naming(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
) -> ApiResult<NamingConfig> {
    Ok(Json(service(&core)?.naming(&p.media_type).await?))
}

/// Changes the naming formats of a media type.
#[utoipa::path(put, path = "/naming", operation_id = "updateNaming", tag = "Releases", params(MediaTypeParam),
    request_body = NamingConfig,
    responses((status = 200, description = "The formats", body = NamingConfig), answers::Invalid, answers::OtherSite,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn put_naming(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
    Body(config): Body<NamingConfig>,
) -> ApiResult<NamingConfig> {
    Ok(Json(service(&core)?.set_naming(&p.media_type, config).await?))
}

/// What names the given formats make of sample titles, before they are saved.
#[utoipa::path(post, path = "/naming/preview", operation_id = "previewNaming", tag = "Releases", params(MediaTypeParam),
    request_body = NamingConfig,
    responses((status = 200, description = "Sample names", body = NamingExamples), answers::Invalid,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::OtherSite, answers::Internal))]
pub async fn preview_naming(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
    Body(config): Body<NamingConfig>,
) -> ApiResult<NamingExamples> {
    let kind = service(&core)?.kind_of(&p.media_type)?;
    Ok(Json(naming::examples(kind, &config)))
}

/// Every token the media type's formats can use, with an example of each.
#[utoipa::path(get, path = "/naming/tokens", operation_id = "namingTokens", tag = "Releases", params(MediaTypeParam),
    responses((status = 200, description = "The tokens", body = [NamingToken]), answers::Invalid, answers::Internal))]
pub async fn naming_tokens(
    State(core): State<Core>,
    Query(p): Query<MediaTypeParam>,
) -> ApiResult<Vec<NamingToken>> {
    let kind = service(&core)?.kind_of(&p.media_type)?;
    Ok(Json(naming::tokens(kind)))
}

// ----- the parse tool -----------------------------------------------------------------------

/// A release title to read.
#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ParseParams {
    /// The media type whose rules read the title, for example `movie`.
    pub media_type: String,
    /// The release title, at most 1000 characters.
    pub title: String,
    /// Score the matching custom formats with this quality profile; the media type's first
    /// profile when left out.
    #[serde(default)]
    #[param(value_type = i64, required = false)]
    pub profile_id: Option<i64>,
}

/// What a release title says, and the custom formats it matches.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ParseResult {
    pub parsed: ParsedRelease,
    /// The media type's custom formats the title matches, by name.
    pub custom_formats: Vec<CustomFormat>,
    /// Their score in the profile.
    pub custom_format_score: i32,
    /// The profile that scored them.
    #[schema(required = true)]
    pub profile_id: Option<i64>,
}

/// Reads a release title as the media type would: quality, languages, group, and what it is of.
#[utoipa::path(get, path = "/release/parse", operation_id = "parseRelease", tag = "Releases", params(ParseParams),
    responses((status = 200, description = "What the title says", body = ParseResult), answers::Invalid,
        answers::NotFound, answers::Internal))]
pub async fn parse_release(State(core): State<Core>, Query(p): Query<ParseParams>) -> ApiResult<ParseResult> {
    let releases = service(&core)?;
    let kind = releases.kind_of(&p.media_type)?;
    let title = p.title.trim();
    if title.is_empty() || title.chars().count() > 1000 {
        return Err(mediarr_core::Error::invalid("a release title is 1 to 1000 characters").into());
    }
    let parsed = mediarr_releases::parser::parse(kind, title);
    let formats = releases.custom_formats(&p.media_type).await?;
    let input = custom_formats::FormatInput::from_release(&parsed, 0, 0, &parsed.languages, None, None);
    let matched: Vec<CustomFormat> =
        custom_formats::matching(&formats, &input, kind).into_iter().cloned().collect();
    let profile = match p.profile_id {
        Some(id) => {
            let profile = releases.quality_profile(id).await?;
            if profile.media_type != p.media_type {
                return Err(mediarr_core::Error::invalid(format!(
                    "quality profile {id} is not of {}",
                    p.media_type
                ))
                .into());
            }
            Some(profile)
        }
        None => releases.quality_profiles(&p.media_type).await?.into_iter().next(),
    };
    let ids: Vec<i64> = matched.iter().map(|f| f.id).collect();
    Ok(Json(ParseResult {
        custom_format_score: profile.as_ref().map_or(0, |pr| pr.format_score(&ids)),
        profile_id: profile.map(|pr| pr.id),
        custom_formats: matched,
        parsed,
    }))
}

// ----- searching for a title's releases -------------------------------------------------------

fn search(core: &Core) -> Result<Arc<ReleaseSearch>, ApiError> {
    core.service::<ReleaseSearch>().ok_or_else(|| ApiError {
        status: StatusCode::SERVICE_UNAVAILABLE,
        code: "internal",
        message: "the release search is not running".into(),
    })
}

/// Searches the indexers for releases of a title, or of some of its episodes or albums, and
/// says of each whether it is wanted and why not; best first. Grabs nothing.
#[utoipa::path(post, path = "/release/search", operation_id = "searchReleases", tag = "Releases",
    request_body = SearchRequest,
    responses((status = 200, description = "The releases found, best first", body = [SearchedRelease]),
        answers::Invalid, answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape,
        answers::OtherSite,
        answers::Internal))]
pub async fn search_releases(
    State(core): State<Core>,
    Body(request): Body<SearchRequest>,
) -> ApiResult<Vec<SearchedRelease>> {
    Ok(Json(search(&core)?.interactive(&request).await?))
}

/// Decides on a release sent from outside (from autobrr and the like) and grabs it when the
/// library wants it, as an RSS sync would (upstream's release push).
#[utoipa::path(post, path = "/release/push", operation_id = "pushRelease", tag = "Releases",
    request_body = mediarr_releases::search::PushedRelease,
    responses((status = 200, description = "What became of it", body = mediarr_releases::search::PushResult),
        answers::Invalid, answers::OtherSite, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape,
        answers::Internal))]
pub async fn push_release(
    State(core): State<Core>,
    Body(pushed): Body<mediarr_releases::search::PushedRelease>,
) -> ApiResult<mediarr_releases::search::PushResult> {
    Ok(Json(search(&core)?.push(pushed).await?))
}

/// The key of a release a search found.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseGrabInput {
    pub key: String,
}

/// Sends a release a search found to a download client, whether or not it was approved.
/// Refused in safe mode.
#[utoipa::path(post, path = "/release/grab", operation_id = "grabFoundRelease", tag = "Releases",
    request_body = ReleaseGrabInput,
    responses((status = 201, description = "The grab", body = GrabResult), answers::Invalid, SafeMode,
        answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson,
        answers::BodyOfWrongShape, Unavailable, answers::OtherSite, answers::Internal))]
pub async fn grab_found_release(
    State(core): State<Core>,
    Body(input): Body<ReleaseGrabInput>,
) -> Result<(StatusCode, Json<GrabResult>), ApiError> {
    Ok((StatusCode::CREATED, Json(search(&core)?.grab(&input.key).await?)))
}

/// Searches for a title, or some of its episodes or albums, and grabs the best approved
/// release of each. Refused in safe mode when there is something to grab.
#[utoipa::path(post, path = "/release/search/automatic", operation_id = "searchAndGrab", tag = "Releases",
    request_body = SearchRequest,
    responses((status = 200, description = "What the search did", body = AutomaticSearchResult),
        answers::Invalid, answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape,
        answers::OtherSite,
        answers::Internal))]
pub async fn search_and_grab(
    State(core): State<Core>,
    Body(request): Body<SearchRequest>,
) -> ApiResult<AutomaticSearchResult> {
    Ok(Json(search(&core)?.automatic(&request, DecisionSource::UserInvokedSearch).await?))
}
