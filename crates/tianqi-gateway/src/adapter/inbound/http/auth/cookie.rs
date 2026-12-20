use axum::http::{HeaderMap, HeaderValue, header};

use crate::application::identity::SessionToken;

const SESSION_COOKIE_NAME: &str = "tianqi_session";
const LOGIN_COOKIE_NAME: &str = "tianqi_login";
const LEGACY_SESSION_COOKIE_NAME: &str = "tianqu_session";
const LEGACY_LOGIN_COOKIE_NAME: &str = "tianqu_login";
const LOGIN_COOKIE_MAX_AGE_SECONDS: u64 = 600;

pub(crate) fn session_token(headers: &HeaderMap) -> Option<SessionToken> {
    token_from_cookie(headers, SESSION_COOKIE_NAME)
        .or_else(|| token_from_cookie(headers, LEGACY_SESSION_COOKIE_NAME))
}

pub(crate) fn login_browser_token(headers: &HeaderMap) -> Option<SessionToken> {
    token_from_cookie(headers, LOGIN_COOKIE_NAME)
        .or_else(|| token_from_cookie(headers, LEGACY_LOGIN_COOKIE_NAME))
}

fn token_from_cookie(headers: &HeaderMap, expected_name: &str) -> Option<SessionToken> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == expected_name)
        .and_then(|(_, value)| SessionToken::from_cookie(value))
}

pub(crate) fn set_session_cookie(
    token: &SessionToken,
    secure: bool,
    max_age_seconds: u64,
) -> Option<HeaderValue> {
    cookie_value(
        SESSION_COOKIE_NAME,
        Some(token),
        "/",
        secure,
        max_age_seconds,
    )
}

pub(crate) fn set_login_cookie(token: &SessionToken, secure: bool) -> Option<HeaderValue> {
    cookie_value(
        LOGIN_COOKIE_NAME,
        Some(token),
        "/auth",
        secure,
        LOGIN_COOKIE_MAX_AGE_SECONDS,
    )
}

pub(crate) fn clear_session_cookies(secure: bool) -> [HeaderValue; 2] {
    [
        cookie_value(SESSION_COOKIE_NAME, None, "/", secure, 0)
            .unwrap_or_else(|| HeaderValue::from_static("tianqi_session=; Path=/; Max-Age=0")),
        cookie_value(LEGACY_SESSION_COOKIE_NAME, None, "/", secure, 0)
            .unwrap_or_else(|| HeaderValue::from_static("tianqu_session=; Path=/; Max-Age=0")),
    ]
}

fn cookie_value(
    name: &str,
    token: Option<&SessionToken>,
    path: &str,
    secure: bool,
    max_age_seconds: u64,
) -> Option<HeaderValue> {
    let secure = if secure { "; Secure" } else { "" };
    let value = token.map_or("", SessionToken::expose);
    HeaderValue::from_str(&format!(
        "{name}={value}; Path={path}; HttpOnly; SameSite=Lax; Max-Age={max_age_seconds}{secure}"
    ))
    .ok()
}
