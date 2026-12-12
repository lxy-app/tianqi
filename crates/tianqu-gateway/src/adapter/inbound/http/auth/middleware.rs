use axum::{
    body::Body,
    extract::State,
    http::{HeaderValue, Method, Request, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

use super::cookie::session_token;
use crate::{
    adapter::inbound::http::control::error::ApiError, domain::identity::Principal, state::AppState,
};

pub(crate) async fn no_store(request: Request<Body>, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub(crate) async fn authenticate_admin(
    State(state): State<AppState>,
    mut request: Request<Body>,
    next: Next,
) -> Response {
    if let Err(error) = verify_write_origin(&state, &request) {
        return error.into_response();
    }
    let Some(token) = session_token(request.headers()) else {
        return ApiError::unauthenticated().into_response();
    };
    let session = match state.auth() {
        Ok(auth) => auth.authenticate(&token).await,
        Err(error) => Err(error),
    };
    match session {
        Ok(session) => {
            let principal = Principal::from(&session.user);
            if !principal.has_management_access() {
                return ApiError::forbidden().into_response();
            }
            request.extensions_mut().insert(principal);
            next.run(request).await
        }
        Err(error) => ApiError::from(error).into_response(),
    }
}

pub(crate) async fn verify_logout_origin(
    State(state): State<AppState>,
    request: Request<Body>,
    next: Next,
) -> Response {
    match verify_write_origin(&state, &request) {
        Ok(()) => next.run(request).await,
        Err(error) => error.into_response(),
    }
}

fn verify_write_origin(state: &AppState, request: &Request<Body>) -> Result<(), ApiError> {
    if matches!(
        request.method(),
        &Method::GET | &Method::HEAD | &Method::OPTIONS
    ) {
        return Ok(());
    }
    let origin_matches = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|origin| origin == state.http_auth().public_origin);
    let fetch_site_matches = request
        .headers()
        .get("sec-fetch-site")
        .and_then(|value| value.to_str().ok())
        .is_none_or(|value| value == "same-origin");
    if origin_matches && fetch_site_matches {
        Ok(())
    } else {
        Err(ApiError::csrf_rejected())
    }
}

pub(crate) fn request_id(headers: &axum::http::HeaderMap) -> String {
    headers
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty() && value.len() <= 200)
        .unwrap_or("unknown")
        .to_owned()
}
