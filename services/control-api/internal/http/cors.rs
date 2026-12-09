//! CORS for the public API (T103). The dev UI (`http://localhost:8081`) calls control-api
//! (`http://localhost:8080`) across origins. Only origins in `cors_allowed_origins` get headers.
//! The layer wraps the `/v1` routes only; `/internal/v1` never gets CORS headers.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;

use super::AppState;

/// Request headers a browser may send: the JSON body type, the SSE resume ID, and the header that
/// the generated UI client adds to every request (`x-ms-useragent`, from `@typespec/ts-http-runtime`).
const ALLOWED_HEADERS: &str = "content-type, last-event-id, x-ms-useragent";

fn allowed_origin(state: &AppState, headers: &HeaderMap) -> Option<HeaderValue> {
    let origin = headers.get(header::ORIGIN)?;
    let text = origin.to_str().ok()?;
    state
        .config
        .cors_allowed_origins
        .iter()
        .any(|o| o == text)
        .then(|| origin.clone())
}

pub(crate) async fn layer(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let origin = allowed_origin(&state, req.headers());
    let preflight = req.method() == Method::OPTIONS
        && req
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    let mut res = match (&origin, preflight) {
        (Some(_), true) => {
            let mut r = Response::new(axum::body::Body::empty());
            *r.status_mut() = StatusCode::NO_CONTENT;
            let h = r.headers_mut();
            h.insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST"),
            );
            h.insert(
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static(ALLOWED_HEADERS),
            );
            h.insert(
                header::ACCESS_CONTROL_MAX_AGE,
                HeaderValue::from_static("600"),
            );
            r
        }
        _ => next.run(req).await,
    };
    if let Some(origin) = origin {
        let h = res.headers_mut();
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    }
    res.headers_mut()
        .append(header::VARY, HeaderValue::from_static("origin"));
    res
}
