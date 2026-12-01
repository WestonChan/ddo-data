use anyhow::{bail, Context, Result};
use serde_json::Value;

pub const ITEM_SOCKET_CHOICES_ROUTE: &str = "/v1/items/{slug}/sockets/{sort_order}/choices";

#[derive(Debug)]
pub struct NestedCollection;

impl NestedCollection {
    pub fn for_route(route: &str) -> Result<Option<Self>> {
        if route == ITEM_SOCKET_CHOICES_ROUTE {
            Ok(Some(Self))
        } else if route.matches('{').count() > 1
            || (route.contains('{') && !route.ends_with("/{slug}") && !route.ends_with("/{id}"))
        {
            bail!("no request enumeration declared for nested route {route}")
        } else {
            Ok(None)
        }
    }

    pub fn parent_route(&self) -> &'static str {
        "/v1/items"
    }

    pub fn requests(&self, parent: &Value) -> Result<Vec<String>> {
        let slug = parent["slug"].as_str().context("socket owner has no slug")?;
        parent["augment_slots"]
            .as_array()
            .context("socket owner has no augment_slots")?
            .iter()
            .map(|socket| {
                Ok(Self::socket_path(slug, socket["sort_order"].as_i64().context("socket has no sort_order")?))
            })
            .collect()
    }

    pub async fn enumerate<F, Fut>(&self, mut fetch: F) -> Result<Vec<String>>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = Result<Value>>,
    {
        let mut offset = 0;
        let mut requests = Vec::new();
        loop {
            let page = fetch(format!("{}?view=full&include_legacy=true&limit=50&offset={offset}", self.parent_route()))
                .await?;
            let rows = page["items"].as_array().context("socket-owner page has no items")?;
            for item in rows {
                requests.extend(self.requests(item)?);
            }
            offset += rows.len();
            let total = page["total"].as_u64().context("socket-owner page has no total")? as usize;
            if offset == total {
                break;
            }
            anyhow::ensure!(!rows.is_empty() && offset < total, "socket-owner paging did not reach its total");
        }
        Ok(requests)
    }

    pub fn socket_path(slug: &str, sort_order: i64) -> String {
        ITEM_SOCKET_CHOICES_ROUTE.replace("{slug}", slug).replace("{sort_order}", &sort_order.to_string())
    }
}

async fn json_response(router: &axum::Router, path: &str) -> Result<Value> {
    use tower::ServiceExt;
    let response = router.clone().oneshot(axum::http::Request::get(path).body(axum::body::Body::empty())?).await?;
    anyhow::ensure!(response.status().is_success(), "{path}: {}", response.status());
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub async fn example_request_path(router: &axum::Router, route: &str) -> Result<String> {
    let (route, query) = route.split_once('?').map_or((route, None), |(path, query)| (path, Some(query)));
    let path = if let Some(collection) = NestedCollection::for_route(route)? {
        let mut offset = 0;
        loop {
            let page =
                json_response(router, &format!("{}?limit=10000&offset={offset}", collection.parent_route())).await?;
            let rows = page
                .as_object()
                .context("parent page is not an object")?
                .values()
                .find_map(Value::as_array)
                .context("parent page has no rows")?;
            let mut found = None;
            for row in rows {
                let slug = row["slug"].as_str().context("parent row has no slug")?;
                let detail = json_response(router, &format!("{}/{slug}", collection.parent_route())).await?;
                if let Some(path) = collection.requests(&detail)?.into_iter().next() {
                    found = Some(path);
                    break;
                }
            }
            if let Some(path) = found {
                break path;
            }
            offset += rows.len();
            anyhow::ensure!(
                !rows.is_empty() && (offset as u64) < page["total"].as_u64().unwrap_or(0),
                "{route}: no parent has this child collection"
            );
        }
    } else {
        let mut result = String::new();
        for segment in route.split('/').filter(|segment| !segment.is_empty()) {
            if let Some(key) = segment.strip_prefix('{').and_then(|part| part.strip_suffix('}')) {
                let page = json_response(router, &format!("{result}?limit=1")).await?;
                let value = page
                    .as_object()
                    .context("parent page is not an object")?
                    .values()
                    .filter_map(Value::as_array)
                    .flatten()
                    .find_map(|row| row[key].as_str())
                    .context("parent has no addressable row")?;
                result.push('/');
                result.push_str(value);
            } else {
                result.push('/');
                result.push_str(segment);
            }
        }
        result
    };
    Ok(query.map_or_else(|| path.clone(), |query| format!("{path}?{query}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_routes_require_enumeration_from_real_parent_rows() {
        assert!(NestedCollection::for_route("/v1/items/{slug}/sockets/{sort_order}/new-choices")
            .unwrap_err()
            .to_string()
            .contains("no request enumeration"));
        let collection = NestedCollection::for_route(ITEM_SOCKET_CHOICES_ROUTE).unwrap().unwrap();
        let parent = serde_json::json!({"slug":"an-item","augment_slots":[{"sort_order":0},{"sort_order":3}]});
        assert_eq!(
            collection.requests(&parent).unwrap(),
            ["/v1/items/an-item/sockets/0/choices", "/v1/items/an-item/sockets/3/choices"]
        );
        assert!(collection.requests(&serde_json::json!({"slug":"broken"})).is_err());
    }
}
