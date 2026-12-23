use super::items::slot_choices::random_effect_choices;
use super::socket_option_sets::{option_page, OptionFilters, OPTIONS_SORT_FIELDS};
use crate::error::ApiError;
use crate::query::{declare_list_parameters, ApiQuery};
use crate::state::AppState;
use axum::{extract::State, Json};
use ddo_model::enums::SlotTypeKind;
use serde_json::Value;
use utoipa_axum::{router::OpenApiRouter, routes};

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(random_effects))
}

declare_list_parameters!(RandomEffectsParameters, OPTIONS_SORT_FIELDS, "");

#[utoipa::path(get,path="/v1/random-effects",tag="items",summary="List random effect choices",
    description="Lists options rolled when an item drops, with match evidence and item-labelled recipes and reasons.",
    params(RandomEffectsParameters,OptionFilters),
    responses((status=200,description="The paged random effects with match evidence",body=super::response_schemas::RandomEffectsPageResponse),
        (status=400,description="Unknown query key or filter value; item errors omit the accepted-value list",body=crate::error::ErrorBody)))]
async fn random_effects(
    State(state): State<AppState>,
    ApiQuery(query, filters): ApiQuery<OptionFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;
            let choices = random_effect_choices(db, &filters.slot, filters.option_set.ids())?;
            let matches = filters.resolved_matches(db, SlotTypeKind::RandomEffect)?;
            Ok(Json(option_page(db, &query, &choices, filters.item.ids(), &matches)?.into_json("random_effects")))
        })
        .await
}
