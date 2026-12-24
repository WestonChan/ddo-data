use axum::http::{header, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

const DATA_CACHE_CONTROL: &str = "public, max-age=0, must-revalidate";
const SHARED_CACHE_CONTROL_HEADER: &str = "vercel-cdn-cache-control";
const SHARED_CACHE_CONTROL: &str = "public, max-age=86400, stale-while-revalidate=604800";
const SHARED_CACHE_TAG_HEADER: &str = "vercel-cache-tag";
const SHARED_CACHE_TAG: &str = "game-data";
const ERROR_CACHE_CONTROL: &str = "no-store";
const ALWAYS_REVALIDATED_CACHE_CONTROL: &str = "no-cache";
const ALWAYS_REVALIDATED_PATHS: &[&str] = &["/v1/version"];

#[allow(clippy::disallowed_types, reason = "Middleware must inspect the request before forwarding it unchanged.")]
pub(crate) async fn apply_cache_policy(request: axum::extract::Request, next: Next) -> Response {
    let is_always_revalidated = ALWAYS_REVALIDATED_PATHS.contains(&request.uri().path());
    let mut response = next.run(request).await;
    let is_error = response.status().as_u16() >= 400;
    let headers = response.headers_mut();
    if is_error {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(ERROR_CACHE_CONTROL));
        headers.remove(header::ETAG);
    } else if is_always_revalidated {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(ALWAYS_REVALIDATED_CACHE_CONTROL));
    } else if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(DATA_CACHE_CONTROL));
        headers.insert(SHARED_CACHE_CONTROL_HEADER, HeaderValue::from_static(SHARED_CACHE_CONTROL));
        headers.insert(SHARED_CACHE_TAG_HEADER, HeaderValue::from_static(SHARED_CACHE_TAG));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt;

    #[tokio::test]
    async fn a_handler_that_sets_its_own_rule_is_never_stored() {
        let router = axum::Router::new()
            .route("/", get(|| async { [(header::CACHE_CONTROL, "private")] }))
            .layer(axum::middleware::from_fn(apply_cache_policy));
        let request = axum::http::request::Builder::new().uri("/").body(Body::empty()).unwrap();
        let headers = router.oneshot(request).await.unwrap().headers().clone();
        assert_eq!(headers[header::CACHE_CONTROL], "private");
        assert_eq!(headers.get(SHARED_CACHE_CONTROL_HEADER), None);
        assert_eq!(headers.get(SHARED_CACHE_TAG_HEADER), None);
    }
}
