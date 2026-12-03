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
        if route.matches('{').count() > 1
            || (route.contains('{') && !route.ends_with("/{slug}") && !route.ends_with("/{id}"))
        {
            bail!("no request enumeration declared for nested route {route}");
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

pub fn ensure_simple_route(route: &str) -> Result<()> {
    if NestedCollection::for_route(route)?.is_some() {
        bail!("nested route requires enumeration: {route}");
    }
    Ok(())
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
        assert!(ensure_simple_route("/v1/items/{slug}/sockets/{sort_order}/new-choices")
            .unwrap_err()
            .to_string()
            .contains("no request enumeration"));
    }
}
