use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};

use super::{
    cookie::{
        clear_session_cookies, login_browser_token, session_token, set_login_cookie,
        set_session_cookie,
    },
    dto::{CallbackParams, LoginParams, SessionResponse},
    middleware::request_id,
};
use crate::{adapter::inbound::http::control::error::ApiError, state::AppState};

#[utoipa::path(
    get,
    path = "/auth/login",
    tag = "Authentication",
    params(LoginParams),
    responses(
        (status = 307, description = "Redirect to Dex and bind the login attempt to the browser"),
        (status = 401, description = "Invalid return target", body = crate::adapter::inbound::http::control::error::ErrorResponse),
        (status = 503, description = "Identity service unavailable", body = crate::adapter::inbound::http::control::error::ErrorResponse)
    )
)]
pub(crate) async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<LoginParams>,
) -> Result<Response, ApiError> {
    let login = state
        .auth()?
        .start_login(params.return_to(), login_browser_token(&headers))
        .await?;
    let cookie = set_login_cookie(&login.browser_token, state.http_auth().cookie_secure)
        .ok_or_else(ApiError::authentication_failed)?;
    let mut response = Redirect::temporary(&login.authorization_url).into_response();
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    Ok(response)
}

#[utoipa::path(
    get,
    path = "/auth/callback",
    tag = "Authentication",
    params(CallbackParams),
    responses(
        (status = 303, description = "Session established; redirect to the validated local return target"),
        (status = 401, description = "Authentication failed", body = crate::adapter::inbound::http::control::error::ErrorResponse),
        (status = 429, description = "Callback rate limit exceeded", body = crate::adapter::inbound::http::control::error::ErrorResponse)
    )
)]
pub(crate) async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<CallbackParams>,
) -> Response {
    let result = async {
        let (code, state_value) = params
            .into_parts()
            .ok_or_else(ApiError::authentication_failed)?;
        let login = state
            .auth()?
            .complete_login(
                code,
                state_value,
                login_browser_token(&headers),
                session_token(&headers),
                request_id(&headers),
            )
            .await
            .map_err(|_| ApiError::authentication_failed())?;
        let cookie = set_session_cookie(
            &login.token,
            state.http_auth().cookie_secure,
            state.auth()?.absolute_timeout_seconds(),
        )
        .ok_or_else(ApiError::authentication_failed)?;
        let mut response = Redirect::to(&login.return_to).into_response();
        response.headers_mut().insert(header::SET_COOKIE, cookie);
        Ok::<Response, ApiError>(response)
    }
    .await;

    result.unwrap_or_else(IntoResponse::into_response)
}

#[utoipa::path(
    get,
    path = "/auth/session",
    tag = "Authentication",
    responses(
        (status = 200, description = "Current authenticated session", body = SessionResponse),
        (status = 401, description = "No valid session", body = crate::adapter::inbound::http::control::error::ErrorResponse),
        (status = 503, description = "Identity storage unavailable", body = crate::adapter::inbound::http::control::error::ErrorResponse)
    )
)]
pub(crate) async fn current_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<SessionResponse>, ApiError> {
    let token = session_token(&headers).ok_or_else(ApiError::unauthenticated)?;
    let session = state.auth()?.authenticate(&token).await?;
    Ok(Json(session.into()))
}

#[utoipa::path(
    post,
    path = "/auth/logout",
    tag = "Authentication",
    responses(
        (status = 204, description = "Server-side session revoked and cookie cleared"),
        (status = 403, description = "Request origin rejected", body = crate::adapter::inbound::http::control::error::ErrorResponse),
        (status = 503, description = "Logout failed; cookie retained for safe retry", body = crate::adapter::inbound::http::control::error::ErrorResponse)
    )
)]
pub(crate) async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let result = match session_token(&headers) {
        Some(token) => match state.auth() {
            Ok(auth) => auth.logout(&token, request_id(&headers)).await,
            Err(error) => Err(error),
        },
        None => Ok(()),
    };
    match result {
        Ok(()) => {
            let mut response = StatusCode::NO_CONTENT.into_response();
            for cookie in clear_session_cookies(state.http_auth().cookie_secure) {
                response.headers_mut().append(header::SET_COOKIE, cookie);
            }
            response
        }
        Err(error) => ApiError::from(error).into_response(),
    }
}
