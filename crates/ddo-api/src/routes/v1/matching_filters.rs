use super::response_schemas::{FirstFilterValue, MatchingFilter, MatchingFiltersResponse};
use super::vocabularies::{MenuValue, VocabularySource};
use super::ValueVocabulary;
use crate::db::{RowSearch, SearchText};
use crate::error::ApiError;
use crate::query::{declare_query_parameters, ApiFilterQuery};
use crate::state::AppState;
use crate::word_groups::{matching_names, words_in};
use axum::{extract::State, Json};
use ddo_model::search_words::SearchableText;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
use utoipa_axum::{router::OpenApiRouter, routes};

struct Filter {
    parameter: String,
    menu: ValueVocabulary,
}

static FILTERS: LazyLock<BTreeMap<String, Vec<Filter>>> = LazyLock::new(|| {
    let (_, document) = super::list_routes().split_for_parts();
    let mut filters = BTreeMap::<String, Vec<Filter>>::new();
    for (path, item) in document.paths.paths {
        let Some(parameters) = item.get.and_then(|operation| operation.parameters) else { continue };
        let parameters = parameters.iter().filter_map(|parameter| match parameter {
            utoipa::openapi::RefOr::T(parameter) => Some(parameter),
            utoipa::openapi::RefOr::Ref(_) => None,
        });
        if !["q", "limit"].iter().all(|name| parameters.clone().any(|parameter| parameter.name == *name)) {
            continue;
        }
        for parameter in parameters {
            let Some(menu) = parameter.extensions.as_ref().and_then(|extensions| extensions.get("x-filter-menu"))
            else {
                continue;
            };
            let menu =
                ValueVocabulary::named(menu["vocabulary"].as_str().expect("menu vocabulary")).expect("registered menu");
            filters.entry(path.clone()).or_default().push(Filter { parameter: parameter.name.clone(), menu });
        }
    }
    filters
});

pub(super) fn filtered_lists() -> VocabularySource {
    VocabularySource::of_names(FILTERS.keys().map(String::as_str)).without_menu()
}

declare_query_parameters! {
    struct MatchingFiltersQuery {
        list: Option<String>,
        #[serde(default)]
        q: SearchText,
    }
    vocabularies: {
        list => FilteredLists, "Documented list path with filter menus, such as /v1/items, or omit for every list.",
    }
}

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(matching_filters))
}

#[utoipa::path(
    get,
    path = "/v1/matching-filters",
    tag = "search",
    summary = "List matching filters",
    description = "Finds filter menus that answer the typed words and returns each menu’s words, count and first matching value. Active filters do not affect the answer.",
    params(MatchingFiltersQuery, ("q" = Option<String>, Query, description = "Text to match against filter values, up to 20 distinct words, where empty text matches no filters.")),
    responses((status = 200, description = "Distinct words and matching filters in list and parameter order", body = MatchingFiltersResponse),
    (status = 400, description = "Unknown list or parameter, or too many words", body = crate::error::ErrorBody))
)]
async fn matching_filters(
    State(state): State<AppState>,
    ApiFilterQuery(query): ApiFilterQuery<MatchingFiltersQuery>,
) -> Result<Json<MatchingFiltersResponse>, ApiError> {
    state
        .read_db(move |db| {
            let query = query.validated(db)?;
            let filters = FILTERS
                .iter()
                .filter(|(path, _)| query.list.as_ref().is_none_or(|list| list == *path))
                .flat_map(|(path, filters)| filters.iter().map(move |filter| (path, filter)));
            let menus = filters.clone().map(|(_, filter)| filter.menu).collect::<HashSet<_>>();
            let kinds = menus
                .iter()
                .filter_map(|menu| match menu.search() {
                    RowSearch::Card(kind, _) => Some(kind),
                    RowSearch::Name(_) => None,
                    RowSearch::SlotChoice(..) => unreachable!("filter menus list all values"),
                })
                .collect();
            let Some(search) = query.q.menu_search(db, &kinds)? else {
                return Ok(Json(MatchingFiltersResponse::default()));
            };
            let mut matches_by_menu = HashMap::new();
            for menu in menus {
                let rows = menu.menu_values(db)?;
                let Some(group) = search.word_group(rows.iter().map(|row| (row.owner, row.name.as_str())))? else {
                    continue;
                };
                let words = words_in(search.words(), group.selected).map(str::to_owned).collect::<Vec<_>>();
                let first = first_filter_value(db, &rows[group.first], &words)?;
                matches_by_menu.insert(menu, (words, group.count, first));
            }
            let matching_filters = filters
                .filter_map(|(list, filter)| {
                    let (words, count, first) = matches_by_menu.get(&filter.menu)?;
                    Some(MatchingFilter {
                        list: list.clone(),
                        parameter: filter.parameter.clone(),
                        words: words.clone(),
                        count: *count,
                        first: first.clone(),
                    })
                })
                .collect();
            Ok(Json(MatchingFiltersResponse { words: search.words().to_vec(), matching_filters }))
        })
        .await
}

fn first_filter_value(
    db: &rusqlite::Connection,
    row: &MenuValue,
    words: &[String],
) -> Result<FirstFilterValue, ApiError> {
    let shown = SearchableText::of_name(&row.name);
    let matching_names = match row.owner {
        Some((kind, id)) if words.iter().any(|word| shown.ranked_word(word).is_none()) => {
            let sources = crate::searched_text::card_names(db, kind, id)?;
            matching_names(&row.name, &sources, words.iter().map(String::as_str))?
        }
        _ => Vec::new(),
    };
    Ok(FirstFilterValue { value: row.value.clone(), name: row.name.clone(), matching_names })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query_plans::ServedFixture;
    use crate::request_paths::{example_request_path, json_response};

    #[tokio::test]
    async fn every_filter_accepts_every_value_its_menu_offers() {
        for data in ["../ddo-etl/tests/fixtures/data", "../../data"] {
            let fixture = ServedFixture::from_data(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(data));
            let router = fixture.router();
            let document = json_response(&router, "/v1/openapi.json").await.unwrap();
            assert!(!FILTERS.is_empty());
            for (list, filters) in FILTERS.iter() {
                let path = example_request_path(&router, list).await.unwrap();
                let parameters = document["paths"][list]["get"]["parameters"].as_array().unwrap();
                for filter in filters {
                    let key = filter.parameter.as_str();
                    let parameter = parameters.iter().find(|parameter| parameter["name"] == key).unwrap();
                    let batch_size = parameter["schema"]["maxItems"].as_u64().unwrap_or(1) as usize;
                    let values = filter.menu.menu_values(&fixture.db).unwrap();
                    for batch in values.chunks(batch_size) {
                        let pairs = batch.iter().map(|row| (key, row.value.as_str())).collect::<Vec<_>>();
                        let query = serde_urlencoded::to_string(pairs).unwrap();
                        json_response(&router, &format!("{path}?limit=1&{query}"))
                            .await
                            .unwrap_or_else(|error| panic!("{list}?{key}: {error}"));
                    }
                }
            }
        }
    }
}
