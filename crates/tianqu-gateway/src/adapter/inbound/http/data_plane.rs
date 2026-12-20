use axum::http::{HeaderMap, header};

use crate::application::llm::DataPlaneCredential;

/// Extracts exactly one supported data-plane credential. Ambiguous or
/// duplicated header forms are rejected instead of selecting one.
pub(crate) fn credential(headers: &HeaderMap) -> Option<DataPlaneCredential> {
    let api_keys = headers.get_all("x-api-key");
    let mut api_keys = api_keys.iter();
    let api_key = api_keys.next().and_then(|value| value.to_str().ok());
    let authorizations = headers.get_all(header::AUTHORIZATION);
    let mut authorizations = authorizations.iter();
    let bearer = authorizations
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if api_keys.next().is_some() || authorizations.next().is_some() {
        return None;
    }
    match (api_key, bearer) {
        (Some(key), None) => Some(DataPlaneCredential::ApiKey(key.to_owned())),
        (None, Some(token)) => Some(DataPlaneCredential::Oidc(token.to_owned())),
        _ => None,
    }
}
