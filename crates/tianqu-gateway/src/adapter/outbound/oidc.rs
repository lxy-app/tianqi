use std::time::Duration;

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use openidconnect::{
    AccessTokenHash, AdditionalClaims, AuthorizationCode, ClientId, ClientSecret, CsrfToken,
    EndpointMaybeSet, EndpointNotSet, EndpointSet, IssuerUrl, Nonce, OAuth2TokenResponse,
    PkceCodeChallenge, RedirectUrl, Scope, TokenResponse,
    core::{
        CoreAuthenticationFlow, CoreClient, CoreIdToken, CoreJwsSigningAlgorithm,
        CoreProviderMetadata,
    },
    reqwest,
};
use serde::Deserialize;

use crate::application::identity::{
    IdentityApplicationError, OidcAuthorization, OidcProvider, VerifiedIdentity,
};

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
        let metadata = CoreProviderMetadata::discover_async(issuer, &http_client)
            .await
            .map_err(|error| error.to_string())?;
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
        })
    }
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
}
