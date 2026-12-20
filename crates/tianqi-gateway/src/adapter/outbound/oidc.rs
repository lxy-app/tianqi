use std::time::Duration;

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use openidconnect::{
    AccessTokenHash, AdditionalClaims, AuthorizationCode, ClientId, ClientSecret, CsrfToken,
    EndpointMaybeSet, EndpointNotSet, EndpointSet, IssuerUrl, Nonce, OAuth2TokenResponse,
    PkceCodeChallenge, RedirectUrl, Scope, TokenResponse, UserInfoUrl,
    core::{
        CoreAuthenticationFlow, CoreClient, CoreIdToken, CoreJwsSigningAlgorithm,
        CoreProviderMetadata, CoreUserInfoClaims,
    },
    reqwest,
};
use serde::Deserialize;

use crate::application::{
    identity::{IdentityApplicationError, OidcAuthorization, OidcProvider, VerifiedIdentity},
    llm::{AccessTokenVerifier, LlmError, VerifiedAccessToken},
};

const MAX_USER_INFO_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

type DexClient = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

pub(crate) struct DexOidcConfig {
    pub(crate) issuer: String,
    pub(crate) client_id: String,
    pub(crate) client_secret: String,
    pub(crate) redirect_url: String,
}

pub(crate) struct DexOidcClient {
    client: DexClient,
    client_id: ClientId,
    http_client: reqwest::Client,
    issuer: IssuerUrl,
    user_info_endpoint: UserInfoUrl,
}

impl DexOidcClient {
    pub(crate) async fn discover(config: DexOidcConfig) -> Result<Self, String> {
        let http_client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|error| error.to_string())?;
        let issuer = IssuerUrl::new(config.issuer).map_err(|error| error.to_string())?;
        let metadata = CoreProviderMetadata::discover_async(issuer.clone(), &http_client)
            .await
            .map_err(|error| error.to_string())?;
        let user_info_endpoint = metadata
            .userinfo_endpoint()
            .cloned()
            .ok_or_else(|| "Dex discovery did not provide a UserInfo endpoint".to_owned())?;
        let redirect_url =
            RedirectUrl::new(config.redirect_url).map_err(|error| error.to_string())?;
        let client_id = ClientId::new(config.client_id);
        let client = CoreClient::from_provider_metadata(
            metadata,
            client_id.clone(),
            Some(ClientSecret::new(config.client_secret)),
        )
        .set_redirect_uri(redirect_url);

        Ok(Self {
            client,
            client_id,
            http_client,
            issuer,
            user_info_endpoint,
        })
    }
}

#[async_trait]
impl AccessTokenVerifier for DexOidcClient {
    async fn verify(&self, token: &str) -> Result<VerifiedAccessToken, LlmError> {
        let response = self
            .http_client
            .get(self.user_info_endpoint.url().clone())
            .header(reqwest::header::ACCEPT, "application/json")
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| LlmError::UpstreamUnavailable)?;
        let body = read_user_info_body(response).await?;
        verify_user_info_claims(&body, &self.issuer)
    }
}

async fn read_user_info_body(mut response: reqwest::Response) -> Result<Vec<u8>, LlmError> {
    validate_user_info_status(response.status())?;
    validate_user_info_content_type(response.headers())?;
    validate_user_info_content_length(response.content_length())?;
    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => append_user_info_chunk(&mut body, &chunk)?,
            Ok(None) => return Ok(body),
            Err(_) => return Err(LlmError::UpstreamUnavailable),
        }
    }
}

fn validate_user_info_content_type(headers: &reqwest::header::HeaderMap) -> Result<(), LlmError> {
    let Some(content_type) = headers.get(reqwest::header::CONTENT_TYPE) else {
        // Match the SDK's UserInfo behavior: an absent Content-Type is treated as JSON.
        return Ok(());
    };
    let is_json = content_type
        .to_str()
        .ok()
        .and_then(|value| value.split(';').next())
        .is_some_and(|essence| essence.trim().eq_ignore_ascii_case("application/json"));
    if is_json {
        Ok(())
    } else {
        Err(LlmError::Unauthenticated)
    }
}

fn validate_user_info_status(status: reqwest::StatusCode) -> Result<(), LlmError> {
    if status.is_success() {
        Ok(())
    } else {
        // Do not consume or propagate an upstream error body. Redirects are disabled
        // on the shared client and are rejected here like every other non-2xx status.
        Err(LlmError::Unauthenticated)
    }
}

fn validate_user_info_content_length(content_length: Option<u64>) -> Result<(), LlmError> {
    if content_length.is_some_and(|length| length > MAX_USER_INFO_RESPONSE_BYTES as u64) {
        return Err(LlmError::Unauthenticated);
    }
    Ok(())
}

fn append_user_info_chunk(body: &mut Vec<u8>, chunk: &[u8]) -> Result<(), LlmError> {
    if body.len().saturating_add(chunk.len()) > MAX_USER_INFO_RESPONSE_BYTES {
        return Err(LlmError::Unauthenticated);
    }
    body.extend_from_slice(chunk);
    Ok(())
}

fn verify_user_info_claims(
    body: &[u8],
    expected_issuer: &IssuerUrl,
) -> Result<VerifiedAccessToken, LlmError> {
    // The SDK's JSON parser provides typed OIDC claims, while this initial strict
    // decode also rejects trailing JSON values and non-object top-level payloads.
    let value: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| LlmError::Unauthenticated)?;
    if !value.is_object() {
        return Err(LlmError::Unauthenticated);
    }
    if value.get("iss").is_some_and(|issuer| !issuer.is_string()) {
        return Err(LlmError::Unauthenticated);
    }
    let claims = CoreUserInfoClaims::from_json::<reqwest::Error>(body, None)
        .map_err(|_| LlmError::Unauthenticated)?;
    let subject = claims.subject().as_str();
    if subject.is_empty() || subject.trim() != subject || subject.chars().any(char::is_control) {
        return Err(LlmError::Unauthenticated);
    }
    if claims
        .issuer()
        .is_some_and(|issuer| issuer != expected_issuer)
    {
        return Err(LlmError::Unauthenticated);
    }

    Ok(VerifiedAccessToken {
        issuer: expected_issuer.as_str().to_owned(),
        subject: subject.to_owned(),
    })
}

#[async_trait]
impl OidcProvider for DexOidcClient {
    fn authorization_request(&self) -> Result<OidcAuthorization, IdentityApplicationError> {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = self
            .client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scope(Scope::new("profile".to_owned()))
            .add_scope(Scope::new("email".to_owned()))
            .add_scope(Scope::new("groups".to_owned()))
            .set_pkce_challenge(challenge)
            .url();

        Ok(OidcAuthorization {
            url: url.to_string(),
            state: state.secret().clone(),
            nonce: nonce.secret().clone(),
            pkce_verifier: verifier.into_secret(),
        })
    }

    async fn exchange_code(
        &self,
        code: String,
        pkce_verifier: String,
        nonce: String,
    ) -> Result<VerifiedIdentity, IdentityApplicationError> {
        let verifier = openidconnect::PkceCodeVerifier::new(pkce_verifier);
        let token_response = self
            .client
            .exchange_code(AuthorizationCode::new(code))
            .map_err(|_| IdentityApplicationError::LoginFailed)?
            .set_pkce_verifier(verifier)
            .request_async(&self.http_client)
            .await
            .map_err(|_| IdentityApplicationError::ProviderUnavailable)?;
        let id_token = token_response
            .id_token()
            .ok_or(IdentityApplicationError::LoginFailed)?;
        let verifier = self
            .client
            .id_token_verifier()
            .set_allowed_algs([CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256]);
        let claims = id_token
            .claims(&verifier, &Nonce::new(nonce))
            .map_err(|_| IdentityApplicationError::LoginFailed)?;

        if claims.audiences().len() != 1 {
            return Err(IdentityApplicationError::LoginFailed);
        }
        if claims
            .authorized_party()
            .is_some_and(|authorized_party| authorized_party != &self.client_id)
        {
            return Err(IdentityApplicationError::LoginFailed);
        }
        if let Some(expected_hash) = claims.access_token_hash() {
            let actual_hash = AccessTokenHash::from_token(
                token_response.access_token(),
                id_token
                    .signing_alg()
                    .map_err(|_| IdentityApplicationError::LoginFailed)?,
                id_token
                    .signing_key(&verifier)
                    .map_err(|_| IdentityApplicationError::LoginFailed)?,
            )
            .map_err(|_| IdentityApplicationError::LoginFailed)?;
            if actual_hash != *expected_hash {
                return Err(IdentityApplicationError::LoginFailed);
            }
        }

        let subject = claims.subject().as_str().to_owned();
        let email = claims.email().map(|value| value.as_str().to_owned());
        let display_name = claims
            .preferred_username()
            .map(|value| value.as_str().to_owned())
            .or_else(|| email.clone())
            .unwrap_or_else(|| subject.clone());
        let groups = verified_dex_groups(id_token);

        Ok(VerifiedIdentity {
            issuer: claims.issuer().as_str().to_owned(),
            subject,
            email,
            display_name,
            groups,
        })
    }
}

#[derive(Debug, Deserialize, serde::Serialize)]
struct DexAdditionalClaims {
    #[serde(default)]
    groups: Vec<String>,
}

impl AdditionalClaims for DexAdditionalClaims {}

/// Dex groups are not part of OIDC Core claims. Decode them only after the
/// complete ID Token signature, issuer, audience, expiry and nonce verification.
fn verified_dex_groups(id_token: &CoreIdToken) -> Vec<String> {
    id_token
        .to_string()
        .split('.')
        .nth(1)
        .and_then(|payload| URL_SAFE_NO_PAD.decode(payload).ok())
        .and_then(|payload| serde_json::from_slice::<DexAdditionalClaims>(&payload).ok())
        .map_or_else(Vec::new, |claims| claims.groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_additional_claims_degrade_to_no_groups() {
        let payload = URL_SAFE_NO_PAD.encode(br#"{"groups":"unexpected"}"#);
        let token = format!("header.{payload}.signature");
        let parsed = token
            .split('.')
            .nth(1)
            .and_then(|payload| URL_SAFE_NO_PAD.decode(payload).ok())
            .and_then(|payload| serde_json::from_slice::<DexAdditionalClaims>(&payload).ok());

        assert!(parsed.is_none());
    }

    #[test]
    fn dex_groups_are_deserialized_as_a_bounded_claim_type() {
        let claims: DexAdditionalClaims =
            serde_json::from_str(r#"{"groups":["platform","audit"]}"#).expect("valid groups claim");

        assert_eq!(claims.groups, ["platform", "audit"]);
    }

    fn expected_issuer() -> IssuerUrl {
        IssuerUrl::new("https://dex.example.test/dex".to_owned()).expect("valid test issuer")
    }

    #[test]
    fn user_info_claims_use_typed_subject_and_configured_issuer_fallback() {
        let verified = verify_user_info_claims(
            br#"{
                "sub":"alice",
                "groups":["client-supplied-group"],
                "x-user":"client-supplied-user"
            }"#,
            &expected_issuer(),
        )
        .expect("UserInfo without iss uses the startup issuer");
        assert_eq!(
            verified,
            VerifiedAccessToken {
                issuer: "https://dex.example.test/dex".to_owned(),
                subject: "alice".to_owned(),
            }
        );

        let verified = verify_user_info_claims(
            br#"{"sub":"alice","iss":"https://dex.example.test/dex"}"#,
            &expected_issuer(),
        )
        .expect("a matching explicit issuer is valid");
        assert_eq!(verified.subject, "alice");
        assert_eq!(verified.issuer, "https://dex.example.test/dex");
    }

    #[test]
    fn user_info_claims_reject_missing_empty_or_malformed_subjects() {
        for body in [
            &br#"{}"#[..],
            &br#"{"sub":null}"#[..],
            &br#"{"sub":42}"#[..],
            &br#"{"sub":[]}"#[..],
            &br#"{"sub":""}"#[..],
            &br#"{"sub":"   "}"#[..],
            &br#"{"sub":" alice "}"#[..],
            &br#"{"sub":"ali\u0000ce"}"#[..],
        ] {
            assert_eq!(
                verify_user_info_claims(body, &expected_issuer()),
                Err(LlmError::Unauthenticated),
                "subject fixture must be rejected"
            );
        }
    }

    #[test]
    fn user_info_claims_require_an_exact_explicit_issuer_and_strict_json() {
        for body in [
            &br#"{"sub":"alice","iss":"https://dex.example.test/other"}"#[..],
            &br#"{"sub":"alice","iss":"https://dex.example.test/dex/"}"#[..],
            &br#"{"sub":"alice","iss":null}"#[..],
            &br#"{"sub":"alice","iss":42}"#[..],
            &br#"{"sub":"alice","iss":"not a URL"}"#[..],
            &br#"["alice"]"#[..],
            &br#"{"sub":"alice"} {"sub":"bob"}"#[..],
            &br#"{"sub":"alice"} trailing"#[..],
            b"not-json",
        ] {
            assert_eq!(
                verify_user_info_claims(body, &expected_issuer()),
                Err(LlmError::Unauthenticated),
                "issuer/JSON fixture must be rejected"
            );
        }
    }

    #[test]
    fn user_info_status_and_body_limits_fail_closed() {
        for status in [
            reqwest::StatusCode::OK,
            reqwest::StatusCode::CREATED,
            reqwest::StatusCode::NO_CONTENT,
        ] {
            assert_eq!(validate_user_info_status(status), Ok(()));
        }
        for status in [
            reqwest::StatusCode::MULTIPLE_CHOICES,
            reqwest::StatusCode::TEMPORARY_REDIRECT,
            reqwest::StatusCode::BAD_REQUEST,
            reqwest::StatusCode::UNAUTHORIZED,
            reqwest::StatusCode::FORBIDDEN,
            reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            reqwest::StatusCode::BAD_GATEWAY,
        ] {
            assert_eq!(
                validate_user_info_status(status),
                Err(LlmError::Unauthenticated)
            );
        }

        assert_eq!(validate_user_info_content_length(None), Ok(()));
        assert_eq!(
            validate_user_info_content_length(Some(MAX_USER_INFO_RESPONSE_BYTES as u64)),
            Ok(())
        );
        assert_eq!(
            validate_user_info_content_length(Some(MAX_USER_INFO_RESPONSE_BYTES as u64 + 1)),
            Err(LlmError::Unauthenticated)
        );

        let mut body = vec![0; MAX_USER_INFO_RESPONSE_BYTES - 1];
        assert_eq!(append_user_info_chunk(&mut body, &[1]), Ok(()));
        assert_eq!(body.len(), MAX_USER_INFO_RESPONSE_BYTES);
        assert_eq!(
            append_user_info_chunk(&mut body, &[1]),
            Err(LlmError::Unauthenticated)
        );

        let mut headers = reqwest::header::HeaderMap::new();
        assert_eq!(validate_user_info_content_type(&headers), Ok(()));
        for content_type in ["application/json", "Application/JSON; charset=utf-8"] {
            headers.insert(
                reqwest::header::CONTENT_TYPE,
                content_type.parse().expect("valid test Content-Type"),
            );
            assert_eq!(validate_user_info_content_type(&headers), Ok(()));
        }
        for content_type in ["text/plain", "application/jwt", "application/json-seq"] {
            headers.insert(
                reqwest::header::CONTENT_TYPE,
                content_type.parse().expect("valid test Content-Type"),
            );
            assert_eq!(
                validate_user_info_content_type(&headers),
                Err(LlmError::Unauthenticated)
            );
        }
    }

    #[tokio::test]
    async fn verifier_sends_bearer_only_to_the_discovered_user_info_get() {
        use std::sync::{Arc, Mutex};

        use axum::{
            Json, Router,
            http::{HeaderMap, Method, StatusCode, Uri, header::AUTHORIZATION},
            routing::get,
        };

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock Dex");
        let address = listener.local_addr().expect("mock Dex address");
        let issuer = format!("http://{address}/dex");
        let discovery_issuer = issuer.clone();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let observed_user_info = observed.clone();
        let app = Router::new()
            .route(
                "/dex/.well-known/openid-configuration",
                get(move || {
                    let issuer = discovery_issuer.clone();
                    async move {
                        Json(serde_json::json!({
                            "issuer": issuer.clone(),
                            "authorization_endpoint": format!("{issuer}/authorize"),
                            "token_endpoint": format!("{issuer}/token"),
                            "jwks_uri": format!("{issuer}/keys"),
                            "userinfo_endpoint": format!("{issuer}/userinfo"),
                            "response_types_supported": ["code"],
                            "subject_types_supported": ["public"],
                            "id_token_signing_alg_values_supported": ["RS256"]
                        }))
                    }
                }),
            )
            .route(
                "/dex/keys",
                get(|| async { Json(serde_json::json!({"keys": []})) }),
            )
            .route(
                "/dex/userinfo",
                get(move |method: Method, uri: Uri, headers: HeaderMap| {
                    let observed = observed_user_info.clone();
                    async move {
                        let authorization = headers
                            .get(AUTHORIZATION)
                            .and_then(|value| value.to_str().ok())
                            .map(str::to_owned);
                        observed.lock().expect("observed UserInfo request").push((
                            method,
                            uri,
                            authorization,
                        ));
                        Json(serde_json::json!({
                            "sub": "alice",
                            "groups": ["not-used-for-authorization"],
                            "x-user": "not-used-for-identity"
                        }))
                    }
                }),
            )
            .fallback(|uri: Uri| async move {
                (
                    StatusCode::NOT_FOUND,
                    format!("unexpected mock Dex request: {uri}"),
                )
            });
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve mock Dex");
        });
        let client = DexOidcClient::discover(DexOidcConfig {
            issuer: issuer.clone(),
            client_id: "tianqi-test".to_owned(),
            client_secret: "test-only-secret".to_owned(),
            redirect_url: "http://client.example.test/auth/callback".to_owned(),
        })
        .await
        .expect("discover mock Dex");

        let verified = client
            .verify("raw-test-token")
            .await
            .expect("verify UserInfo through the discovered endpoint");

        assert_eq!(
            verified,
            VerifiedAccessToken {
                issuer,
                subject: "alice".to_owned(),
            }
        );
        let observed = observed.lock().expect("observed UserInfo request");
        assert_eq!(observed.len(), 1);
        let (method, uri, authorization) = &observed[0];
        assert_eq!(*method, Method::GET);
        assert_eq!(uri.path(), "/dex/userinfo");
        assert_eq!(uri.query(), None);
        assert_eq!(authorization.as_deref(), Some("Bearer raw-test-token"));
        drop(observed);
        server.abort();
    }
}
