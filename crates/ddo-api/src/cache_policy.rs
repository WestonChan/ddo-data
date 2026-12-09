use axum::http::{header, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

const DATA_CACHE_CONTROL: &str = "public, max-age=300, stale-while-revalidate=3600";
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
    }
    response
}
