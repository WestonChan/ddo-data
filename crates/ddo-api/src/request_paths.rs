use anyhow::{bail, Context, Result};
use serde_json::Value;

pub struct NestedCollection {
    route: &'static str,
}

impl NestedCollection {
    pub fn for_route(route: &str) -> Result<Option<Self>> {
        for known in ["/v1/crafting-systems/{slug}/options", "/v1/crafting-systems/{slug}/augments"] {
            if route == known {
                return Ok(Some(Self { route: known }));
            }
        }
        if route.contains('{') {
            let parts = route.split('/').collect::<Vec<_>>();
            if !matches!(parts.as_slice(), ["", "v1", kind, "{slug}" | "{id}"] if !kind.is_empty() && !kind.contains(['{', '}']))
            {
                bail!("no request enumeration declared for nested route {route}");
            }
        }
        Ok(None)
    }

    pub async fn enumerate<F, Fut>(&self, mut fetch: F) -> Result<Vec<String>>
    where
        F: FnMut(String) -> Fut,
        Fut: std::future::Future<Output = Result<Value>>,
    {
        let mut offset = 0;
        let mut result = Vec::new();
        loop {
            let page = fetch(format!("/v1/crafting-systems?limit=10000&offset={offset}")).await?;
            let rows = page["crafting_systems"].as_array().context("crafting systems page has no rows")?;
            for row in rows {
                result.push(self.route.replace("{slug}", row["slug"].as_str().context("system has no slug")?));
            }
            offset += rows.len();
            let total = page["total"].as_u64().context("crafting systems page has no total")? as usize;
            if offset == total {
                break;
            }
            anyhow::ensure!(!rows.is_empty() && offset < total, "crafting systems paging did not reach its total");
        }
        Ok(result)
    }
}

pub(crate) async fn json_response(router: &axum::Router, path: &str) -> Result<Value> {
    use tower::ServiceExt;
    let response = router
        .clone()
        .oneshot(axum::http::request::Builder::new().method("GET").uri(path).body(axum::body::Body::empty())?)
        .await?;
    anyhow::ensure!(response.status().is_success(), "{path}: {}", response.status());
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub async fn example_request_path(router: &axum::Router, route: &str) -> Result<String> {
    let (route, query) = route.split_once('?').map_or((route, None), |(path, query)| (path, Some(query)));
    NestedCollection::for_route(route)?;
    let path = {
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
    fn nested_routes_require_an_explicit_enumerator() {
        for route in [
            "/v1/items/{slug}/sockets/{sort_order}/new-choices",
            "/v1/items/undeclared/{slug}",
            "/v1/items/undeclared/{id}",
        ] {
            assert!(
                NestedCollection::for_route(route)
                    .err()
                    .is_some_and(|error| error.to_string().contains("no request enumeration")),
                "undeclared nested route accepted: {route}"
            );
        }
        for route in ["/v1/items", "/v1/items/{slug}", "/v1/items/{id}"] {
            assert!(NestedCollection::for_route(route).unwrap().is_none());
        }
        for route in ["/v1/crafting-systems/{slug}/options", "/v1/crafting-systems/{slug}/augments"] {
            assert!(NestedCollection::for_route(route).unwrap().is_some());
        }
    }
}
