use crate::db::SearchText;
use crate::entity_slugs::resolve_entity_slug;
use crate::error::ApiError;
use crate::routes::v1::ValueVocabulary;
use axum::extract::FromRequestParts;
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use utoipa::openapi::path::{Parameter, ParameterBuilder, ParameterIn, ParameterStyle};
use utoipa::openapi::schema::ArrayBuilder;
use utoipa::openapi::Required;
use utoipa::{IntoParams, PartialSchema};

macro_rules! declare_query_parameters {
    (@menu $vocabulary:ident) => { crate::routes::v1::ValueVocabulary::$vocabulary };
    (@menu $vocabulary:ident $menu:ident) => { crate::routes::v1::ValueVocabulary::$menu };
    (
        $visibility:vis struct $name:ident {
            $($(#[$attribute:meta])* $field_visibility:vis $field:ident: $field_type:ty),* $(,)?
        }
        $(vocabularies: { $($vocabulary_field:ident => $vocabulary:ident, $description:literal $(; example = $example:literal)? $(; menu = $menu:ident)?),* $(,)? })?
        $(parameters: { $($documented_field:ident => $parameter_description:literal),* $(,)? })?
        $(matchable: [$($matchable_key:literal),* $(,)?])?
        $(single_value_match: [$($single_value_match_key:literal),* $(,)?])?
    ) => {
        #[derive(Default, serde::Deserialize)]
        $visibility struct $name {
            $($(#[$attribute])* $field_visibility $field: $field_type),*
        }

        impl crate::query::QueryParameters for $name {
            const KEYS: &'static [&'static str] = &[$(stringify!($field)),*];
            const REPEATABLE_FIELDS: &'static [(&'static str, bool)] = &[$((stringify!($field), <$field_type as crate::query::QueryParameterType>::IS_REPEATABLE)),*];
            const MATCHABLE_KEYS: &'static [&'static str] = &[$($($matchable_key),*)?];
            const SINGLE_VALUE_MATCH_KEYS: &'static [&'static str] = &[$($($single_value_match_key),*)?];
            const EFFECT_NAME_FIELDS: &'static [(&'static str, bool)] = &[$((stringify!($field), <$field_type as crate::query::QueryParameterType>::IS_EFFECT_NAME)),*];

            fn validate_search_words(&self) -> Result<(), crate::error::ApiError> {
                $(crate::query::QueryParameterType::validate_search_words(&self.$field)?;)*
                Ok(())
            }

            fn validate_filters(&mut self, db: &rusqlite::Connection) -> Result<(), crate::error::ApiError> {
                let _ = db;
                $($(crate::query::VocabularyFilter::validate_values(
                    &mut self.$vocabulary_field, db, stringify!($vocabulary_field), crate::routes::v1::ValueVocabulary::$vocabulary,
                )?;)*)?
                Ok(())
            }
        }

        impl utoipa::IntoParams for $name {
            fn into_params(_parameter_in_provider: impl Fn() -> Option<utoipa::openapi::path::ParameterIn>) -> Vec<utoipa::openapi::path::Parameter> {
                let vocabulary_parameters = vec![$($({
                    let parameter = crate::query::vocabulary_parameter(
                    stringify!($vocabulary_field), $description, &Self::default().$vocabulary_field,
                    crate::routes::v1::ValueVocabulary::$vocabulary,
                    crate::query::declare_query_parameters!(@menu $vocabulary $($menu)?),
                );
                $(let parameter = utoipa::openapi::path::ParameterBuilder::from(parameter).example(Some(serde_json::json!($example))).build();)?
                parameter
                }),*)?];
                let mut parameters = crate::query::declared_name_parameters::<Self>();
                parameters.extend(vocabulary_parameters);
                $($(parameters.push(crate::query::optional_query_parameter(
                    stringify!($documented_field), $parameter_description, &Self::default().$documented_field,
                ));)*)?
                parameters
            }
        }
    };
}
pub(crate) use declare_query_parameters;

#[derive(Default, Deserialize)]
#[serde(transparent)]
pub(crate) struct EffectName(pub(crate) String);

impl From<String> for EffectName {
    fn from(name: String) -> Self {
        Self(name)
    }
}

pub(crate) trait QueryParameterType {
    fn validate_search_words(&self) -> Result<(), ApiError> {
        Ok(())
    }

    const IS_EFFECT_NAME: bool = false;
    const IS_REPEATABLE: bool = false;
}

impl QueryParameterType for String {}
impl QueryParameterType for i64 {}
impl QueryParameterType for bool {}
impl QueryParameterType for SearchText {
    fn validate_search_words(&self) -> Result<(), ApiError> {
        let word_count = self.different_word_count();
        if word_count > SEARCH_WORD_LIMIT {
            return Err(ApiError::BadRequest(format!(
                "too many q words: {word_count}; a search takes at most {SEARCH_WORD_LIMIT}"
            )));
        }
        Ok(())
    }
}
impl QueryParameterType for EffectName {
    const IS_EFFECT_NAME: bool = true;
}
impl<T: QueryParameterType> QueryParameterType for Option<T> {
    const IS_EFFECT_NAME: bool = T::IS_EFFECT_NAME;
}
impl<T: QueryParameterType> QueryParameterType for Vec<T> {
    const IS_EFFECT_NAME: bool = T::IS_EFFECT_NAME;
    const IS_REPEATABLE: bool = true;
}

pub(crate) trait VocabularyFilter: QueryParameterType {
    const IS_ENTITY_FILTER: bool = false;
    const IGNORES_UNKNOWN_VALUES: bool = false;

    fn validate_values(
        &mut self,
        db: &Connection,
        parameter: &str,
        vocabulary: ValueVocabulary,
    ) -> Result<(), ApiError>;
}

fn validate_text_values(
    values: &mut [String],
    db: &Connection,
    parameter: &str,
    vocabulary: ValueVocabulary,
) -> Result<(), ApiError> {
    vocabulary.reject_unknown_values(db, parameter, values)?;
    for value in values.iter_mut() {
        if let std::borrow::Cow::Owned(normalized) = vocabulary.case_normalized_value(value) {
            *value = normalized;
        }
    }
    Ok(())
}

fn trimmed_filter_value(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

impl VocabularyFilter for Vec<String> {
    fn validate_values(
        &mut self,
        db: &Connection,
        parameter: &str,
        vocabulary: ValueVocabulary,
    ) -> Result<(), ApiError> {
        validate_text_values(self, db, parameter, vocabulary)
    }
}

impl VocabularyFilter for Option<String> {
    fn validate_values(
        &mut self,
        db: &Connection,
        parameter: &str,
        vocabulary: ValueVocabulary,
    ) -> Result<(), ApiError> {
        if let Some(value) = self {
            match trimmed_filter_value(value) {
                Some(trimmed) if trimmed.len() != value.len() => *value = trimmed.to_string(),
                Some(_) => {}
                None => *self = None,
            }
        }
        if let Some(value) = self {
            validate_text_values(std::slice::from_mut(value), db, parameter, vocabulary)?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct EntityFilter<const IGNORE_UNKNOWN: bool = false> {
    texts: Vec<String>,
    ids: Vec<i64>,
}

impl<const IGNORE_UNKNOWN: bool> EntityFilter<IGNORE_UNKNOWN> {
    pub(crate) fn is_present(&self) -> bool {
        !self.texts.is_empty()
    }

    pub(crate) fn ids(&self) -> &[i64] {
        &self.ids
    }
}

impl<'de, const IGNORE_UNKNOWN: bool> Deserialize<'de> for EntityFilter<IGNORE_UNKNOWN> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self { texts: repeated_key_values(deserializer)?, ids: Vec::new() })
    }
}

impl<const IGNORE_UNKNOWN: bool> QueryParameterType for EntityFilter<IGNORE_UNKNOWN> {
    const IS_REPEATABLE: bool = true;
}

impl<const IGNORE_UNKNOWN: bool> VocabularyFilter for EntityFilter<IGNORE_UNKNOWN> {
    const IS_ENTITY_FILTER: bool = true;
    const IGNORES_UNKNOWN_VALUES: bool = IGNORE_UNKNOWN;

    fn validate_values(
        &mut self,
        db: &Connection,
        parameter: &str,
        vocabulary: ValueVocabulary,
    ) -> Result<(), ApiError> {
        let kind = vocabulary
            .entity_kind()
            .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("{parameter} requires an entity vocabulary")))?;
        let mut resolved_by_text = std::collections::HashMap::<&str, (i64, String)>::new();
        let mut resolved_ids = Vec::new();
        let mut resolved_slugs = Vec::new();
        let mut unresolved = None;
        for text in &self.texts {
            let (id, slug) = if let Some(resolved) = resolved_by_text.get(text.as_str()) {
                resolved.clone()
            } else {
                let Some(entity) = resolve_entity_slug(db, kind, text)? else {
                    if IGNORE_UNKNOWN {
                        continue;
                    }
                    unresolved = Some(text);
                    break;
                };
                let resolved = (entity.id, entity.slug);
                resolved_by_text.insert(text, resolved.clone());
                resolved
            };
            resolved_ids.push(id);
            resolved_slugs.push(slug);
        }
        if let Some(index) = vocabulary.first_unknown_value_index(db, &resolved_slugs)? {
            return Err(vocabulary.unknown_value_error(db, parameter, &self.texts[index]));
        }
        if let Some(text) = unresolved {
            return Err(vocabulary.unknown_value_error(db, parameter, text));
        }
        self.ids = resolved_ids;
        Ok(())
    }
}

pub(crate) fn vocabulary_parameter<T: VocabularyFilter>(
    name: &str,
    description: &str,
    _: &T,
    vocabulary: ValueVocabulary,
    menu: ValueVocabulary,
) -> Parameter {
    assert!(
        T::IS_ENTITY_FILTER == vocabulary.entity_kind().is_some(),
        "{name}: field and {vocabulary:?} must agree about entity resolution"
    );
    let parameter = if T::IS_REPEATABLE {
        repeatable_query_parameter(name, description)
    } else {
        query_parameter::<String>(name, description)
    };
    let mut extensions = utoipa::openapi::extensions::Extensions::default();
    extensions.insert("x-vocabulary".to_string(), vocabulary.extension());
    if let Some(menu) = menu.menu_extension() {
        extensions.insert("x-filter-menu".into(), menu);
    }
    if T::IGNORES_UNKNOWN_VALUES {
        extensions.insert("x-unknown-values".to_string(), serde_json::json!("ignore"));
    }
    ParameterBuilder::from(parameter).extensions(Some(extensions)).build()
}

pub(crate) fn declared_name_parameters<T: QueryParameters>() -> Vec<Parameter> {
    let mut parameters = Vec::new();
    for &(name, is_effect_name) in T::EFFECT_NAME_FIELDS {
        if is_effect_name {
            let parameter = repeatable_query_parameter(
                name,
                "Repeat effect, ladder, stat or alias names, or effect and alias slugs; `Constitution:Insight` narrows by type.",
            );
            parameters.push(
                ParameterBuilder::from(parameter)
                    .extensions(Some(
                        [
                            ("x-effect-name", serde_json::json!(true)),
                            ("x-filter-menu", ValueVocabulary::EffectNames.menu_extension().expect("effect menu")),
                        ]
                        .into_iter()
                        .collect(),
                    ))
                    .build(),
            );
        }
    }
    for key in T::MATCHABLE_KEYS {
        let mut parameter = query_parameter::<String>(
            &format!("{key}_match"),
            &format!("Use `all` to require every {}, or `any` by default.", key.replace('_', " ")),
        );
        parameter.extensions = Some([("x-match-key", *key)].into_iter().collect());
        parameters.push(parameter);
    }
    for key in T::SINGLE_VALUE_MATCH_KEYS {
        let mut parameter = query_parameter::<String>(
            &format!("{key}_match"),
            &format!("Unsupported because an item has one {key}; this parameter returns 400."),
        );
        parameter.extensions = Some(
            [("x-match-key", serde_json::json!(key)), ("x-single-value", serde_json::json!(true))]
                .into_iter()
                .collect(),
        );
        parameters.push(parameter);
    }
    parameters
}

pub(crate) struct EffectSlugParameters;

impl IntoParams for EffectSlugParameters {
    fn into_params(_parameter_in_provider: impl Fn() -> Option<ParameterIn>) -> Vec<Parameter> {
        vec![ParameterBuilder::from(query_parameter::<String>(
            "slug",
            "Current effect slug or numeric id; alias slugs redirect to their canonical effect.",
        ))
        .parameter_in(ParameterIn::Path)
        .required(Required::True)
        .extensions(Some([("x-effect-name", true)].into_iter().collect()))
        .build()]
    }
}

declare_query_parameters! {
    pub(crate) struct ListQuery {
        #[serde(default)]
        pub q: SearchText,
        pub limit: Option<i64>,
        pub offset: Option<i64>,
        #[serde(default, deserialize_with = "repeated_sort_values")]
        pub sort: Vec<String>,
    }
}

declare_query_parameters! {
    pub(crate) struct NoFilters {}
}

pub(crate) struct Unvalidated<T> {
    parameters: T,
}

impl<T: QueryParameters> Unvalidated<T> {
    pub(crate) fn validated(mut self, db: &Connection) -> Result<T, ApiError> {
        self.parameters.validate_filters(db)?;
        Ok(self.parameters)
    }
}

pub(crate) struct ApiQuery<T = NoFilters>(pub ListQuery, pub Unvalidated<T>);
pub(crate) struct ApiFilterQuery<T>(pub Unvalidated<T>);

pub(crate) trait QueryParameters: DeserializeOwned {
    const KEYS: &'static [&'static str];
    const REPEATABLE_FIELDS: &'static [(&'static str, bool)] = &[];
    const MATCHABLE_KEYS: &'static [&'static str] = &[];
    const SINGLE_VALUE_MATCH_KEYS: &'static [&'static str] = &[];
    const EFFECT_NAME_FIELDS: &'static [(&'static str, bool)] = &[];
    fn validate_search_words(&self) -> Result<(), ApiError>;
    fn validate_filters(&mut self, db: &Connection) -> Result<(), ApiError>;
}

const REPEATED_VALUE_SEPARATOR: char = '\u{1F}';
const REPEATED_VALUE_LIMIT: usize = 100;
const SEARCH_WORD_LIMIT: usize = 20;
const _: () = assert!(SEARCH_WORD_LIMIT <= u32::BITS as usize);

impl<T: QueryParameters, S: Send + Sync> FromRequestParts<S> for ApiQuery<T> {
    type Rejection = ApiError;

    #[allow(
        clippy::disallowed_types,
        reason = "Validated extractors inspect request parts to reject undeclared parameters."
    )]
    async fn from_request_parts(parts: &mut axum::http::request::Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let query_string = parts.uri.query().unwrap_or_default();
        let pairs: Vec<(String, String)> = serde_urlencoded::from_str(query_string)
            .map_err(|e| ApiError::BadRequest(format!("Failed to deserialize query string: {e}")))?;
        let mut list_pairs = Vec::new();
        let mut filter_pairs = Vec::new();
        for (key, value) in pairs {
            if ListQuery::KEYS.contains(&key.as_str()) {
                list_pairs.push((key, value));
            } else if T::KEYS.contains(&key.as_str())
                || key.strip_suffix("_match").is_some_and(|filter| T::SINGLE_VALUE_MATCH_KEYS.contains(&filter))
            {
                if let Some(filter) = key.strip_suffix("_match") {
                    if T::SINGLE_VALUE_MATCH_KEYS.contains(&filter) {
                        return Err(ApiError::BadRequest(format!("{filter} does not support a match mode")));
                    }
                    if T::MATCHABLE_KEYS.contains(&filter) && !matches!(value.as_str(), "any" | "all") {
                        return Err(ApiError::BadRequest(format!("invalid {key} {value:?}; expected any or all")));
                    }
                }
                filter_pairs.push((key, value));
            } else {
                let allowed_parameters = ListQuery::KEYS
                    .iter()
                    .chain(T::KEYS)
                    .copied()
                    .map(str::to_string)
                    .chain(T::SINGLE_VALUE_MATCH_KEYS.iter().map(|key| format!("{key}_match")))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(ApiError::BadRequest(format!(
                    "unknown query parameter {key:?}; allowed parameters: {allowed_parameters}"
                )));
            }
        }
        let list_query = query_from_pairs::<ListQuery>(list_pairs)?;
        Ok(ApiQuery(list_query, Unvalidated { parameters: query_from_pairs(filter_pairs)? }))
    }
}

impl<T: QueryParameters, S: Send + Sync> FromRequestParts<S> for ApiFilterQuery<T> {
    type Rejection = ApiError;

    #[allow(
        clippy::disallowed_types,
        reason = "Validated extractors inspect request parts to reject undeclared parameters."
    )]
    async fn from_request_parts(parts: &mut axum::http::request::Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let pairs: Vec<(String, String)> = serde_urlencoded::from_str(parts.uri.query().unwrap_or_default())
            .map_err(|error| ApiError::BadRequest(format!("Failed to deserialize query string: {error}")))?;
        for (key, _) in &pairs {
            if !T::KEYS.contains(&key.as_str()) {
                return Err(ApiError::BadRequest(format!(
                    "unknown query parameter {key:?}; allowed parameters: {}",
                    T::KEYS.join(", ")
                )));
            }
        }
        Ok(ApiFilterQuery(Unvalidated { parameters: query_from_pairs(pairs)? }))
    }
}

#[allow(
    clippy::disallowed_types,
    reason = "Decodes only the parameters already checked by the validated query extractors."
)]
fn query_from_pairs<T: QueryParameters>(pairs: Vec<(String, String)>) -> Result<T, ApiError> {
    let repeatable_keys = T::REPEATABLE_FIELDS
        .iter()
        .filter_map(|(key, is_repeatable)| is_repeatable.then_some(*key))
        .collect::<Vec<_>>();
    reject_too_many_repeated_values(&pairs, &repeatable_keys)?;
    let joined_query_string = serde_urlencoded::to_string(pairs_with_repeated_keys_joined(pairs, &repeatable_keys))
        .map_err(|e| ApiError::Internal(e.into()))?;
    let joined_uri: axum::http::Uri = format!("/?{joined_query_string}")
        .parse()
        .map_err(|e: axum::http::uri::InvalidUri| ApiError::Internal(e.into()))?;
    let axum::extract::Query(query) =
        axum::extract::Query::<T>::try_from_uri(&joined_uri).map_err(|e| ApiError::BadRequest(e.body_text()))?;
    query.validate_search_words()?;
    Ok(query)
}

fn reject_too_many_repeated_values(pairs: &[(String, String)], repeatable_keys: &[&str]) -> Result<(), ApiError> {
    for repeatable_key in repeatable_keys {
        let value_count = pairs.iter().filter(|(key, _)| key == repeatable_key).count();
        if value_count > REPEATED_VALUE_LIMIT {
            return Err(ApiError::BadRequest(format!(
                "too many {repeatable_key} values: {value_count}; a repeated parameter takes at most {REPEATED_VALUE_LIMIT}"
            )));
        }
    }
    Ok(())
}

fn search_description(searched_text: &str) -> String {
    format!(
        "Every word (up to {SEARCH_WORD_LIMIT} distinct) must match in {searched_text}, ignoring order, case and punctuation."
    )
}

fn common_list_parameters(search_description: &str) -> Vec<Parameter> {
    vec![
        query_parameter::<String>("q", search_description),
        query_parameter::<i64>("limit", "Page size, 1 to 10000; defaults to 100; out-of-range values are clamped"),
        query_parameter::<i64>("offset", "Rows to skip; defaults to 0; negative values are clamped to 0"),
        repeatable_query_parameter("sort", SORT_DESCRIPTION),
    ]
}

pub(crate) fn optional_query_parameter<T: PartialSchema>(name: &str, description: &str, _: &Option<T>) -> Parameter {
    query_parameter::<T>(name, description)
}

pub(crate) fn query_parameter<T: PartialSchema>(name: &str, description: &str) -> Parameter {
    ParameterBuilder::new()
        .name(name)
        .parameter_in(ParameterIn::Query)
        .required(Required::False)
        .description(Some(description))
        .schema(Some(T::schema()))
        .build()
}

fn repeatable_query_parameter(name: &str, description: &str) -> Parameter {
    ParameterBuilder::from(query_parameter::<String>(name, description))
        .schema(Some(ArrayBuilder::new().items(String::schema()).max_items(Some(REPEATED_VALUE_LIMIT))))
        .style(Some(ParameterStyle::Form))
        .explode(Some(true))
        .build()
}

const SORT_DESCRIPTION: &str =
    "Repeat `sort` in priority order; prefix `-` for descending; nulls sort last; an invalid field returns 400";

pub(crate) struct SearchParameters {
    searched_text: &'static str,
    matches_effect_names: bool,
}

pub(crate) const NAME_SEARCH: SearchParameters =
    SearchParameters { searched_text: "the name", matches_effect_names: false };
pub(crate) const CARD_SEARCH: SearchParameters =
    SearchParameters { searched_text: "card text and directly related names", matches_effect_names: false };
pub(crate) const EFFECT_NAME_SEARCH: SearchParameters = SearchParameters { matches_effect_names: true, ..NAME_SEARCH };

impl SearchParameters {
    pub(crate) fn within(mut self, searched_text: &'static str) -> Self {
        self.searched_text = searched_text;
        self
    }
}

pub(crate) fn list_parameters(
    sortable_fields: &[(&str, &str)],
    sort_note: &str,
    search: SearchParameters,
) -> Vec<Parameter> {
    let mut parameters = common_list_parameters(&search_description(search.searched_text));
    for parameter in &mut parameters {
        if parameter.name == "q" && search.matches_effect_names {
            parameter.extensions = Some([("x-effect-name", true)].into_iter().collect());
        } else if parameter.name == "sort" {
            parameter.description = Some(
                format!("{SORT_DESCRIPTION}; Allowed fields: {}. {sort_note}", allowed_sort_fields(sortable_fields))
                    .trim_end()
                    .to_string(),
            );
        }
    }
    parameters
}

macro_rules! declare_list_parameters {
    ($name:ident, $fields:expr, $note:literal) => {
        crate::query::declare_list_parameters!($name, $fields, $note, crate::query::CARD_SEARCH);
    };
    ($name:ident, $fields:expr, $note:literal, $search:expr) => {
        struct $name;

        impl utoipa::IntoParams for $name {
            fn into_params(
                _parameter_in_provider: impl Fn() -> Option<utoipa::openapi::path::ParameterIn>,
            ) -> Vec<utoipa::openapi::path::Parameter> {
                crate::query::list_parameters($fields, $note, $search)
            }
        }
    };
}
pub(crate) use declare_list_parameters;

fn pairs_with_repeated_keys_joined(pairs: Vec<(String, String)>, repeatable_keys: &[&str]) -> Vec<(String, String)> {
    let mut joined_pairs: Vec<(String, String)> = Vec::with_capacity(pairs.len());
    for (key, value) in pairs {
        let is_repeatable = repeatable_keys.contains(&key.as_str());
        let value = if is_repeatable { value.replace(REPEATED_VALUE_SEPARATOR, "") } else { value };
        let earlier_pair =
            is_repeatable.then(|| joined_pairs.iter_mut().find(|(earlier_key, _)| *earlier_key == key)).flatten();
        match earlier_pair {
            Some((_, earlier_value)) => {
                earlier_value.push(REPEATED_VALUE_SEPARATOR);
                earlier_value.push_str(&value);
            }
            None => joined_pairs.push((key, value)),
        }
    }
    joined_pairs
}

pub(crate) fn repeated_key_values<'de, D: Deserializer<'de>, T: From<String>>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    let joined_values = String::deserialize(deserializer)?;
    Ok(joined_values
        .split(REPEATED_VALUE_SEPARATOR)
        .filter_map(trimmed_filter_value)
        .map(|text| T::from(text.to_string()))
        .collect())
}

fn repeated_sort_values<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let joined_values = String::deserialize(deserializer)?;
    Ok(joined_values.split(REPEATED_VALUE_SEPARATOR).map(str::to_string).collect())
}

pub(crate) fn sort_order(
    sort_keys: &[String],
    sortable_fields: &[(&str, &str)],
    default_order: &str,
) -> Result<String, ApiError> {
    if sort_keys.is_empty() {
        return Ok(default_order.to_string());
    }
    let mut order_parts = Vec::with_capacity(sort_keys.len() * 2);
    for sort_key in sort_keys {
        let (field_name, direction) = match sort_key.strip_prefix('-') {
            Some(field_name) => (field_name, "DESC"),
            None => (sort_key.as_str(), "ASC"),
        };
        let Some((_, expression)) = sortable_fields.iter().find(|(allowed_name, _)| *allowed_name == field_name) else {
            let allowed = allowed_sort_fields(sortable_fields);
            return Err(ApiError::BadRequest(format!("invalid sort {sort_key:?}; allowed fields: {allowed}")));
        };
        order_parts.push(format!("({expression}) IS NULL"));
        order_parts.push(format!("{expression} {direction}"));
    }
    Ok(order_parts.join(", "))
}

fn allowed_sort_fields(sortable_fields: &[(&str, &str)]) -> String {
    sortable_fields.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ")
}

pub(crate) fn compare_ordered_fields(
    a: &serde_json::Value,
    b: &serde_json::Value,
    fields: &[&str],
) -> std::cmp::Ordering {
    for field in fields {
        let (a, b) = (&a[*field], &b[*field]);
        let order = match (a, b) {
            (serde_json::Value::Null, serde_json::Value::Null) => std::cmp::Ordering::Equal,
            (serde_json::Value::Null, _) => std::cmp::Ordering::Greater,
            (_, serde_json::Value::Null) => std::cmp::Ordering::Less,
            (serde_json::Value::Number(a), serde_json::Value::Number(b)) => a.as_i64().cmp(&b.as_i64()),
            (serde_json::Value::String(a), serde_json::Value::String(b)) => a.cmp(b),
            _ => unreachable!("fixed order fields must be scalar strings or integers"),
        };
        if !order.is_eq() {
            return order;
        }
    }
    std::cmp::Ordering::Equal
}

#[cfg(test)]
use crate::test_support;

#[cfg(test)]
mod vocabulary_filter_tests {
    use super::*;
    use rusqlite::Connection;

    declare_query_parameters! {
        struct DeclaredFilters {
            #[serde(default, deserialize_with = "repeated_key_values")]
            family: Vec<String>,
            socket: Option<String>,
            #[serde(default)]
            crafting_system: EntityFilter,
        }
        vocabularies: {
            family => AugmentSlotFamilies, "Repeat socket family names to match any family.",
            socket => AugmentSlotTypes, "Choose a case-insensitive socket label."; example = "sun",
            crafting_system => CraftingSystems, "Repeat crafting system slugs or numeric ids.",
        }
    }

    fn fixture_database() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
        ddo_etl::tree::build_from_data(&fixtures, &mut db).unwrap();
        db
    }

    async fn extracted_filters(query: &str) -> Unvalidated<DeclaredFilters> {
        let (mut parts, ()) =
            axum::http::request::Builder::new().method("GET").uri(format!("/?{query}")).body(()).unwrap().into_parts();
        let ApiQuery(_, filters) = ApiQuery::<DeclaredFilters>::from_request_parts(&mut parts, &()).await.unwrap();
        filters
    }

    fn bad_request_message(error: ApiError) -> String {
        let ApiError::BadRequest(message) = error else { panic!("expected a bad request, received {error:?}") };
        message
    }

    #[tokio::test]
    async fn both_extractors_limit_distinct_search_words() {
        for count in [20, 21] {
            let words = (1..=count).map(|word| word.to_string()).collect::<Vec<_>>().join("+");
            let (mut parts, ()) =
                axum::http::request::Builder::new().uri(format!("/?q={words}+1")).body(()).unwrap().into_parts();
            let list = ApiQuery::<NoFilters>::from_request_parts(&mut parts, &()).await;
            let filters = ApiFilterQuery::<ListQuery>::from_request_parts(&mut parts, &()).await;
            for error in [list.err(), filters.err()] {
                assert_eq!(
                    error.map(bad_request_message).as_deref(),
                    (count > 20).then_some("too many q words: 21; a search takes at most 20")
                );
            }
        }
    }

    #[tokio::test]
    async fn declared_vocabulary_filters_validate_repeated_and_optional_values() {
        let db = fixture_database();
        let families = db
            .prepare("SELECT DISTINCT family FROM augment_slot_types ORDER BY family")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let query = serde_urlencoded::to_string([("family", families[0].as_str()), ("family", "made-up")]).unwrap();
        let error = extracted_filters(&query).await.validated(&db).err().unwrap();
        assert_eq!(
            bad_request_message(error),
            format!("unknown family \"made-up\"; accepted values: {}", families.join(", "))
        );
        let labels = db
            .prepare("SELECT label FROM augment_slot_types ORDER BY family, label")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let error = extracted_filters("socket=made-up").await.validated(&db).err().unwrap();
        assert_eq!(
            bad_request_message(error),
            format!("unknown socket \"made-up\"; accepted values: {}", labels.join(", "))
        );
        let filters = extracted_filters("socket=SuN&family=&family=standard").await.validated(&db).unwrap();
        assert_eq!(filters.socket.as_deref(), Some("sun"));
        assert_eq!(filters.family, ["standard"]);
        let filters = extracted_filters("").await.validated(&db).unwrap();
        assert!(filters.family.is_empty());
        assert!(filters.socket.is_none());
        assert!(filters.crafting_system.ids().is_empty());
    }

    #[tokio::test]
    async fn both_query_extractors_require_vocabulary_validation() {
        let db = fixture_database();
        let (mut parts, ()) =
            axum::http::request::Builder::new().method("GET").uri("/?socket=made-up").body(()).unwrap().into_parts();
        let ApiFilterQuery(filters) =
            ApiFilterQuery::<DeclaredFilters>::from_request_parts(&mut parts, &()).await.unwrap();
        assert!(filters.validated(&db).is_err());
    }

    #[tokio::test]
    async fn entity_filters_resolve_current_redirected_and_numeric_addresses() {
        use rusqlite::trace::{TraceEvent, TraceEventCodes};
        use std::sync::atomic::{AtomicUsize, Ordering};

        static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
        let original = fixture_database();
        let (id, slug): (i64, String) = original
            .query_row("SELECT id, slug FROM crafting_systems ORDER BY slug LIMIT 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        let root = std::env::temp_dir().join(format!("ddo-query-redirects-{}", std::process::id()));
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
        super::test_support::copy_files(&fixtures, &root);
        std::fs::write(root.join("redirects.toml"), format!("[[redirect]]\nkind = \"crafting-systems\"\nfrom = \"former-system\"\nto = {slug:?}\nsince = \"2026-11-15\"\n")).unwrap();
        let mut db = Connection::open_in_memory().unwrap();
        ddo_etl::tree::build_from_data(&root, &mut db).unwrap();
        let query = serde_urlencoded::to_string([
            ("crafting_system", slug.clone()),
            ("crafting_system", id.to_string()),
            ("crafting_system", "former-system".to_string()),
        ])
        .unwrap();
        let filters = extracted_filters(&query).await.validated(&db).unwrap();
        assert_eq!(filters.crafting_system.ids(), [id, id, id]);
        let error = extracted_filters("crafting_system=made-up").await.validated(&db).err().unwrap();
        assert!(bad_request_message(error).starts_with("unknown crafting_system \"made-up\"; accepted values: "));
        db.trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(|event| {
                if let TraceEvent::Stmt(_, _) = event {
                    QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                }
            }),
        );
        for (address, resolution_queries) in [(slug.as_str(), 1), ("former-system", 2), (&id.to_string(), 3)] {
            for repetitions in [1, REPEATED_VALUE_LIMIT] {
                let query = serde_urlencoded::to_string(vec![("crafting_system", address); repetitions]).unwrap();
                QUERY_COUNT.store(0, Ordering::SeqCst);
                let filters = extracted_filters(&query).await.validated(&db).unwrap();
                assert_eq!(
                    QUERY_COUNT.load(Ordering::SeqCst),
                    resolution_queries + 1,
                    "{repetitions} copies of {address} resolve once and use one membership query"
                );
                assert_eq!(filters.crafting_system.ids(), vec![id; repetitions]);
            }
        }
        for repetitions in [1, 3] {
            let query = serde_urlencoded::to_string(
                (0..repetitions)
                    .flat_map(|_| [slug.clone(), "former-system".to_string(), id.to_string()])
                    .map(|address| ("crafting_system", address))
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            QUERY_COUNT.store(0, Ordering::SeqCst);
            let filters = extracted_filters(&query).await.validated(&db).unwrap();
            assert_eq!(
                QUERY_COUNT.load(Ordering::SeqCst),
                7,
                "one resolution for each distinct address and one membership query"
            );
            assert_eq!(filters.crafting_system.ids(), vec![id; 3 * repetitions]);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn vocabulary_declarations_reject_mismatched_entity_fields() {
        declare_query_parameters! {
            struct TextWithEntityVocabulary {
                #[serde(default, deserialize_with = "repeated_key_values")]
                quest: Vec<String>,
            }
            vocabularies: {
                quest => Quests, "Matches quest slugs or ids; omitted includes every quest.",
            }
        }
        declare_query_parameters! {
            struct EntityWithTextVocabulary {
                #[serde(default)]
                family: EntityFilter,
            }
            vocabularies: {
                family => AugmentSlotFamilies, "Matches a socket family; omitted includes every family.",
            }
        }
        let mut accepted = Vec::new();
        for (name, result) in [
            (
                "text field with entity vocabulary",
                std::panic::catch_unwind(|| TextWithEntityVocabulary::into_params(|| None)),
            ),
            (
                "entity field with text vocabulary",
                std::panic::catch_unwind(|| EntityWithTextVocabulary::into_params(|| None)),
            ),
        ] {
            if result.is_ok() {
                accepted.push(format!("{name}: mismatched declaration accepted"));
            }
        }
        assert!(accepted.is_empty(), "{}", accepted.join("\n"));
    }

    #[test]
    fn vocabulary_parameters_derive_repeatability_and_serving_routes() {
        let parameters = serde_json::to_value(DeclaredFilters::into_params(|| None)).unwrap();
        let parameters = parameters.as_array().unwrap();
        let family = parameters.iter().find(|parameter| parameter["name"] == "family").unwrap();
        assert_eq!(family["schema"]["type"], "array");
        assert_eq!(family["style"], "form");
        assert_eq!(family["explode"], true);
        assert_eq!(family["x-vocabulary"]["name"], "AugmentSlotFamilies");
        assert_eq!(family["x-vocabulary"]["route"], "/v1/augment-slot-types");
        assert_eq!(family["x-vocabulary"]["rows_key"], "augment_slot_types");
        assert_eq!(family["x-vocabulary"]["value_key"], "family");
        let socket = parameters.iter().find(|parameter| parameter["name"] == "socket").unwrap();
        assert_eq!(socket["schema"]["type"], "string");
        assert_eq!(socket["example"], "sun");
        assert_eq!(socket["x-vocabulary"]["value_key"], "name");
        assert!(socket.get("explode").is_none());
    }
}
