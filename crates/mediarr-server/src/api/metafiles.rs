//! The metadata writers: the files Kodi, Emby, Roksbox and WDTV read beside the media files.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use mediarr_core::Core;
use mediarr_metafiles::MetadataFiles;
use mediarr_metafiles::service::{ConsumerInput, ConsumerSchema, ConsumerView};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{ApiError, ApiResult, Body, Path, answers};

fn service(core: &Core) -> Result<Arc<MetadataFiles>, ApiError> {
    core.service::<MetadataFiles>()
        .ok_or_else(|| mediarr_core::Error::Internal("the metadata file writers are not running".into()).into())
}

/// The writers there are for the media types in use, each with its settings and the fields
/// they are edited with.
#[utoipa::path(
    get,
    path = "/metadata/consumer",
    operation_id = "listMetadataConsumers",
    tag = "Metadata files",
    responses(
        (status = 200, description = "The writers", body = Vec<ConsumerView>),
        answers::Internal
    )
)]
pub async fn list(State(core): State<Core>) -> ApiResult<Vec<ConsumerView>> {
    Ok(Json(service(&core)?.consumers().await?))
}

/// What each writer takes: its name, its fields and what they start as.
#[utoipa::path(
    get,
    path = "/metadata/consumer/schema",
    operation_id = "getMetadataConsumerSchema",
    tag = "Metadata files",
    responses(
        (status = 200, description = "The writers' fields", body = Vec<ConsumerSchema>),
        answers::Internal
    )
)]
pub async fn schema(State(core): State<Core>) -> ApiResult<Vec<ConsumerSchema>> {
    Ok(Json(service(&core)?.schema()))
}

/// One writer.
#[utoipa::path(
    get,
    path = "/metadata/consumer/{id}",
    operation_id = "getMetadataConsumer",
    tag = "Metadata files",
    params(("id", description = "Id of the writer")),
    responses(
        (status = 200, description = "The writer", body = ConsumerView),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<ConsumerView> {
    Ok(Json(service(&core)?.consumer(id).await?))
}

/// Turns a writer on or off and changes its settings. Settings that are left out keep their
/// values. Once the writer is on, the files of every title are brought up to date in the
/// background.
#[utoipa::path(
    put,
    path = "/metadata/consumer/{id}",
    operation_id = "updateMetadataConsumer",
    tag = "Metadata files",
    params(("id", description = "Id of the writer")),
    request_body = ConsumerInput,
    responses(
        (status = 200, description = "The writer", body = ConsumerView),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<ConsumerInput>,
) -> ApiResult<ConsumerView> {
    Ok(Json(service(&core)?.update(id, input).await?))
}

pub fn routes() -> OpenApiRouter<Core> {
    OpenApiRouter::new()
        .routes(routes!(list))
        .routes(routes!(schema))
        .routes(routes!(get, update))
}
