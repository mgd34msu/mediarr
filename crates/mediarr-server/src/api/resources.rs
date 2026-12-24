//! Tags, root folders, disk space and settings.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::media_settings::MediaManagementSettings;
use mediarr_core::proxy::ProxySettings;
use mediarr_core::root_folders::{DiskSpace, NewRootFolder, RootFolder};
use mediarr_core::settings::Section;
use mediarr_core::tags::{Tag, TagDetail};
use mediarr_users::Identity;
use mediarr_users::permissions as p;
use mediarr_users::settings::MediaRequestSettings;

use super::{ApiError, ApiResult, Body, Path, Query, answers};
use crate::auth::{Caller, forbidden};

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TagInput {
    /// Letters, digits and dashes, at most 100 characters; stored in lower case and in
    /// Unicode's composed form, so a letter typed as a letter and a separate accent is the
    /// same label as the accented letter.
    pub label: String,
}

/// Every tag, by label.
#[utoipa::path(
    get,
    path = "/tag",
    operation_id = "listTags",
    tag = "Tags",
    responses((status = 200, description = "The tags", body = [Tag]), answers::Internal)
)]
pub async fn list_tags(State(core): State<Core>) -> ApiResult<Vec<Tag>> {
    Ok(Json(core.tags().list().await?))
}

/// Every tag with the resources it is attached to.
#[utoipa::path(
    get,
    path = "/tag/detail",
    operation_id = "listTagDetails",
    tag = "Tags",
    responses((status = 200, description = "The tags and their use", body = [TagDetail]), answers::Internal)
)]
pub async fn tag_details(State(core): State<Core>) -> ApiResult<Vec<TagDetail>> {
    Ok(Json(core.tags().details().await?))
}

/// One tag with the resources it is attached to.
#[utoipa::path(
    get,
    path = "/tag/{id}",
    operation_id = "getTag",
    tag = "Tags",
    params(("id", description = "Id of the tag")),
    responses(
        (status = 200, description = "The tag and its use", body = TagDetail),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_tag(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<TagDetail> {
    Ok(Json(core.tags().detail(id).await?))
}

/// Creates a tag.
#[utoipa::path(
    post,
    path = "/tag",
    operation_id = "createTag",
    tag = "Tags",
    request_body = TagInput,
    responses(
        (status = 201, description = "The new tag", body = Tag),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create_tag(
    State(core): State<Core>,
    Body(input): Body<TagInput>,
) -> Result<(StatusCode, Json<Tag>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.tags().create(&input.label).await?)))
}

/// Gives a tag another label.
#[utoipa::path(
    put,
    path = "/tag/{id}",
    operation_id = "renameTag",
    tag = "Tags",
    params(("id", description = "Id of the tag")),
    request_body = TagInput,
    responses(
        (status = 200, description = "The tag with its new label", body = Tag),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn rename_tag(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<TagInput>,
) -> ApiResult<Tag> {
    Ok(Json(core.tags().rename(id, &input.label).await?))
}

/// Deletes a tag that nothing carries.
///
/// A tag that is in use is not deleted: the answer is `409`, and its message names the kinds
/// of resource that carry the tag, how many of each, and their ids. `GET /tag/detail` lists
/// the same. Take the tag off those first, then delete it.
#[utoipa::path(
    delete,
    path = "/tag/{id}",
    operation_id = "deleteTag",
    tag = "Tags",
    params(("id", description = "Id of the tag")),
    responses(
        (status = 204, description = "The tag is gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn delete_tag(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    core.tags().delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct RootFolderQuery {
    /// Only the root folders of this media type, by its id (for example `movie`).
    // An address has no way to say null: the parameter is given or it is not.
    #[param(value_type = String, required = false)]
    pub media_type: Option<String>,
    /// `true` to list, for every root folder, the folders in it that no tracked version
    /// uses. One request then answers for all root folders, and the versions are read once
    /// for all of them.
    #[serde(default)]
    #[param(required = false)]
    pub unmapped: bool,
}

/// Every root folder with its free space, by media type and then by path.
#[utoipa::path(
    get,
    path = "/rootfolder",
    operation_id = "listRootFolders",
    tag = "Root folders",
    params(RootFolderQuery),
    responses(
        (status = 200, description = "The root folders; their unmapped folders are listed only when asked for", body = [RootFolder]),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn list_root_folders(
    State(core): State<Core>,
    Query(query): Query<RootFolderQuery>,
) -> ApiResult<Vec<RootFolder>> {
    Ok(Json(core.root_folders().list_with(query.media_type.as_deref(), query.unmapped).await?))
}

/// One root folder with the folders in it that no tracked version uses.
#[utoipa::path(
    get,
    path = "/rootfolder/{id}",
    operation_id = "getRootFolder",
    tag = "Root folders",
    params(("id", description = "Id of the root folder")),
    responses(
        (status = 200, description = "The root folder", body = RootFolder),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_root_folder(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<RootFolder> {
    Ok(Json(core.root_folders().get(id).await?))
}

/// What a root folder is called.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RootFolderChange {
    /// At most 190 characters.
    pub name: String,
}

/// Renames a root folder; its path cannot be changed (add another root folder instead).
#[utoipa::path(
    put,
    path = "/rootfolder/{id}",
    operation_id = "renameRootFolder",
    tag = "Root folders",
    params(("id", description = "Id of the root folder")),
    request_body = RootFolderChange,
    responses(
        (status = 200, description = "The root folder", body = RootFolder),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn rename_root_folder(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<RootFolderChange>,
) -> ApiResult<RootFolder> {
    Ok(Json(core.root_folders().rename(id, &change.name).await?))
}

/// Makes an existing directory the home of a media type's library.
///
/// The directory must exist, be readable and, outside safe mode, writable. Nothing in it is
/// changed. Links in the path are followed, and the path that is kept and returned is where
/// they lead: two paths to one directory are one root folder.
///
/// A directory is refused (`400`) when it is, contains or lies inside the application's data
/// directory, the folder the application runs from, or a directory of the operating system,
/// and (`409`) when it is, contains or lies inside another root folder, of any media type.
/// This holds in safe mode too. The name is at most 190 characters, the path at most 1000.
#[utoipa::path(
    post,
    path = "/rootfolder",
    operation_id = "addRootFolder",
    tag = "Root folders",
    request_body = NewRootFolder,
    responses(
        (status = 201, description = "The new root folder", body = RootFolder),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn add_root_folder(
    State(core): State<Core>,
    Body(new): Body<NewRootFolder>,
) -> Result<(StatusCode, Json<RootFolder>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.root_folders().add(new).await?)))
}

/// Removes a root folder from the configuration.
///
/// Nothing on disk is touched, and versions that lived under it keep their paths.
///
/// Answered with `409` while a backup is being restored, and after a restore that requires a
/// restart, until the restart.
#[utoipa::path(
    delete,
    path = "/rootfolder/{id}",
    operation_id = "deleteRootFolder",
    tag = "Root folders",
    params(("id", description = "Id of the root folder")),
    responses(
        (status = 204, description = "The root folder is no longer configured"),
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn delete_root_folder(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    core.root_folders().delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Free space of every filesystem in use: the data directory and each root folder.
#[utoipa::path(
    get,
    path = "/diskspace",
    operation_id = "listDiskSpace",
    tag = "Root folders",
    responses((status = 200, description = "One entry per filesystem", body = [DiskSpace]), answers::Internal)
)]
pub async fn disk_space(State(core): State<Core>) -> ApiResult<Vec<DiskSpace>> {
    Ok(Json(core.root_folders().disk_space().await?))
}

/// One section of settings, as a document.
///
/// What is in it depends on the section: each section has a schema of its own among the
/// components (`history` is a `HistorySettings`, `logs` a `LogSettings`), and media types
/// bring sections of their own. A field left out when saving gets its default. A password
/// that is set is shown as `********`; sent back like that, it stays as it is.
#[derive(Debug, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(transparent)]
#[schema(value_type = std::collections::BTreeMap<String, serde_json::Value>)]
pub struct SettingsDocument(pub serde_json::Value);

/// What a password that is set is shown as.
const MASK: &str = "********";

/// The fields of a section that are never given out.
fn secret_fields(section: &str) -> &'static [&'static str] {
    match section {
        ProxySettings::KEY => &["password"],
        _ => &[],
    }
}

/// Sections that hold nothing but secrets are not served by name: each has an address of its
/// own that only says whether a secret is set.
fn served(section: &str) -> bool {
    !section.ends_with("Secrets")
}

/// A section as it is given out: a mask in place of every secret that is set.
fn masked(section: &str, mut value: serde_json::Value) -> SettingsDocument {
    for field in secret_fields(section) {
        if let Some(secret) = value.get_mut(field)
            && secret.as_str().is_some_and(|text| !text.is_empty())
        {
            *secret = MASK.into();
        }
    }
    SettingsDocument(value)
}

/// The sections that decide who reaches the server and what code an update runs are for
/// administrators. The check of the address goes by how the name is spelled there; this one
/// goes by the section that is really read or saved.
fn may_use(caller: &Identity, section: &str) -> Result<(), ApiError> {
    if matches!(section, "auth" | "updates") && !caller.has(p::ADMIN) {
        return Err(forbidden(format!("the {section} settings are for administrators")));
    }
    Ok(())
}

/// Names of the sections of settings.
#[utoipa::path(
    get,
    path = "/settings",
    operation_id = "listSettingsSections",
    tag = "Settings",
    responses((status = 200, description = "The section names, sorted", body = [String]))
)]
pub async fn settings_sections(State(core): State<Core>) -> Json<Vec<&'static str>> {
    Json(core.settings().sections().into_iter().filter(|name| served(name)).collect())
}

/// One section of settings: what is saved, with defaults for anything missing.
#[utoipa::path(
    get,
    path = "/settings/{section}",
    operation_id = "getSettings",
    tag = "Settings",
    params(("section", description = "Name of the section, for example `history`")),
    responses(
        (status = 200, description = "The section", body = SettingsDocument),
        (status = 403, description = "`forbidden`: the section is for administrators", body = super::ErrorBody),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_settings(
    State(core): State<Core>,
    Caller(caller): Caller,
    Path(section): Path<String>,
) -> ApiResult<SettingsDocument> {
    may_use(&caller, &section)?;
    if !served(&section) {
        return Err(no_section(&section));
    }
    let value = core.settings().get_named(&section)?;
    Ok(Json(masked(&section, value)))
}

fn no_section(section: &str) -> ApiError {
    mediarr_core::Error::not_found(format!("settings section {section}")).into()
}

/// Saves one section of settings.
///
/// Fields that are left out get their defaults; a field of the wrong type or a value the
/// section refuses is an error and nothing is saved. A password sent as `********` keeps its
/// stored value.
///
/// The recycle bin is emptied by itself, so a folder that is or contains a root folder, or has
/// to do with a title's folder, the data directory or the system, is refused as one. So is a
/// group for imported files that this system does not have.
///
/// Answered with `409` while a backup is being restored, and after a restore that requires a
/// restart, until the restart.
#[utoipa::path(
    put,
    path = "/settings/{section}",
    operation_id = "putSettings",
    tag = "Settings",
    params(("section", description = "Name of the section, for example `history`")),
    request_body = SettingsDocument,
    responses(
        (status = 200, description = "The section as saved, complete", body = SettingsDocument),
        answers::Invalid,
        (status = 403, description = "`refused`: a page of another site asked; `forbidden`: the section is for administrators", body = super::ErrorBody),
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn put_settings(
    State(core): State<Core>,
    Caller(caller): Caller,
    Path(section): Path<String>,
    Body(SettingsDocument(mut value)): Body<SettingsDocument>,
) -> ApiResult<SettingsDocument> {
    may_use(&caller, &section)?;
    if !served(&section) {
        return Err(no_section(&section));
    }
    for field in secret_fields(&section) {
        if let Some(sent) = value.get_mut(field)
            && *sent == MASK
        {
            *sent = core.settings().get_named(&section)?[field].take();
        }
    }
    if section == MediaManagementSettings::KEY {
        let bin = value.get("recycleBin").and_then(|bin| bin.as_str()).map_or("", str::trim);
        // Only a new one is looked at: a page is saved as a whole, and one that has been wrong
        // for long must not keep the other settings from being changed.
        if !bin.is_empty() && bin != core.settings().get::<MediaManagementSettings>().recycle_bin.trim() {
            core.root_folders().check_recycle_bin(bin).await?;
        }
        // What does not parse is refused below, in the words of the section.
        if let Ok(new) = serde_json::from_value::<MediaManagementSettings>(value.clone()) {
            let before = core.settings().get::<MediaManagementSettings>();
            new.check_group(core.fs(), &before).await?;
        }
    }
    if section == MediaRequestSettings::KEY
        && let Ok(new) = serde_json::from_value::<MediaRequestSettings>(value.clone())
    {
        super::auth::users(&core)?.check_request_settings(&new).await?;
    }
    let saved = core.settings().set_named(&section, value).await?;
    Ok(Json(masked(&section, saved)))
}
