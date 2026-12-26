use crate::error::ApiError;
use crate::query::{declare_list_parameters, ApiQuery};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::{ModifierSource, SearchedKind};
use serde_json::Value;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(guild_buffs)).routes(routes!(optional_buffs))
}

pub(crate) static GUILD_BUFFS: crate::db::CardList = crate::db::CardList {
    kind: SearchedKind::GuildBuff,
    select_sql: "SELECT id, name, description, guild_level FROM guild_buffs",
    modifiers: Some(ModifierSource::GuildBuff),
};

const GUILD_BUFFS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("guild_level", "listed.guild_level"),
    ("description", "description"),
];

declare_list_parameters!(GuildBuffsParameters, GUILD_BUFFS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/guild-buffs",
    tag = "buffs",
    summary = "List guild buffs",
    description = "Lists guild buffs with unlock levels and modifiers.",
    params(
        GuildBuffsParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `guild_buffs` page", body = crate::routes::v1::response_schemas::GuildBuffsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn guild_buffs(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    GUILD_BUFFS.page(state, query, "listed.guild_level, listed.name", GUILD_BUFFS_SORT_FIELDS).await
}

pub(crate) static OPTIONAL_BUFFS: crate::db::CardList = crate::db::CardList {
    kind: SearchedKind::OptionalBuff,
    select_sql: "SELECT id, name, icon, description FROM optional_buffs",
    modifiers: Some(ModifierSource::OptionalBuff),
};

const OPTIONAL_BUFFS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("description", "description"),
    ("icon", "icon"),
];

declare_list_parameters!(OptionalBuffsParameters, OPTIONAL_BUFFS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/optional-buffs",
    tag = "buffs",
    summary = "List optional buffs",
    description = "Lists optional planner buffs with their modifiers.",
    params(
        OptionalBuffsParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `optional_buffs` page", body = crate::routes::v1::response_schemas::OptionalBuffsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn optional_buffs(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    OPTIONAL_BUFFS.page(state, query, "listed.name", OPTIONAL_BUFFS_SORT_FIELDS).await
}
