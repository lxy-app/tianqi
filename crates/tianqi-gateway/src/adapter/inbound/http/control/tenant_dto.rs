use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::dto::format_timestamp;
use crate::{
    application::identity::tenant::{
        IdentityBinding, TenantApplicationError, TenantPage, TenantQuery, TenantSummary,
    },
    domain::tenant::{TenantDefinition, TenantError, TenantStatus, TenantUpdate},
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TenantStatusDto {
    Active,
    Disabled,
}

impl From<TenantStatus> for TenantStatusDto {
    fn from(status: TenantStatus) -> Self {
        match status {
            TenantStatus::Active => Self::Active,
            TenantStatus::Disabled => Self::Disabled,
        }
    }
}

impl From<TenantStatusDto> for TenantStatus {
    fn from(status: TenantStatusDto) -> Self {
        match status {
            TenantStatusDto::Active => Self::Active,
            TenantStatusDto::Disabled => Self::Disabled,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct TenantCountsResponse {
    pub(crate) user_count: u64,
    pub(crate) active_user_count: u64,
    pub(crate) model_count: u64,
    pub(crate) channel_count: u64,
    pub(crate) mcp_service_count: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct TenantResponse {
    pub(crate) id: Uuid,
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) status: TenantStatusDto,
    pub(crate) api_keys_enabled: bool,
    pub(crate) counts: TenantCountsResponse,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
    pub(crate) disabled_at: Option<String>,
}

impl From<TenantSummary> for TenantResponse {
    fn from(summary: TenantSummary) -> Self {
        let TenantSummary {
            tenant,
            user_count,
            active_user_count,
            model_count,
            channel_count,
            mcp_service_count,
        } = summary;
        Self {
            id: tenant.id,
            slug: tenant.slug,
            name: tenant.name,
            description: tenant.description,
            status: tenant.status.into(),
            api_keys_enabled: tenant.api_keys_enabled,
            counts: TenantCountsResponse {
                user_count,
                active_user_count,
                model_count,
                channel_count,
                mcp_service_count,
            },
            created_at: format_timestamp(tenant.created_at),
            updated_at: format_timestamp(tenant.updated_at),
            disabled_at: tenant.disabled_at.map(format_timestamp),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct TenantListResponse {
    pub(crate) items: Vec<TenantResponse>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) total: u64,
}

impl From<TenantPage> for TenantListResponse {
    fn from(page: TenantPage) -> Self {
        Self {
            items: page.items.into_iter().map(Into::into).collect(),
            page: page.page,
            page_size: page.page_size,
            total: page.total,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct TenantMutationResponse {
    pub(crate) tenant: TenantResponse,
}

impl From<TenantSummary> for TenantMutationResponse {
    fn from(summary: TenantSummary) -> Self {
        Self {
            tenant: summary.into(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateTenantRequest {
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
}

impl CreateTenantRequest {
    pub(crate) fn into_domain(self) -> Result<TenantDefinition, TenantError> {
        TenantDefinition::new(self.slug, self.name, self.description)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateTenantRequest {
    pub(crate) name: String,
    pub(crate) description: Option<String>,
}

impl UpdateTenantRequest {
    pub(crate) fn into_domain(self) -> Result<TenantUpdate, TenantError> {
        TenantUpdate::new(self.name, self.description)
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct ListTenantsParams {
    #[param(default = 1, minimum = 1)]
    #[serde(default = "default_page")]
    page: u64,
    #[param(default = 20, minimum = 1, maximum = 100)]
    #[serde(default = "default_page_size")]
    page_size: u64,
    #[param(required = false)]
    query: Option<String>,
    #[param(required = false)]
    status: Option<TenantStatusDto>,
}

impl TryFrom<ListTenantsParams> for TenantQuery {
    type Error = TenantApplicationError;

    fn try_from(params: ListTenantsParams) -> Result<Self, Self::Error> {
        if params
            .query
            .as_ref()
            .is_some_and(|query| query.chars().count() > 200)
        {
            return Err(TenantApplicationError::InvalidQuery);
        }
        Ok(Self {
            page: params.page,
            page_size: params.page_size,
            query: params
                .query
                .map(|query| query.trim().to_owned())
                .filter(|query| !query.is_empty()),
            status: params.status.map(Into::into),
        })
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct IdentityBindingResponse {
    pub(crate) id: Uuid,
    pub(crate) tenant_id: Uuid,
    pub(crate) issuer: String,
    pub(crate) subject: String,
    pub(crate) created_at: String,
}

impl From<IdentityBinding> for IdentityBindingResponse {
    fn from(binding: IdentityBinding) -> Self {
        Self {
            id: binding.id,
            tenant_id: binding.tenant_id,
            issuer: binding.issuer,
            subject: binding.subject,
            created_at: format_timestamp(binding.created_at),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct IdentityBindingListResponse {
    pub(crate) items: Vec<IdentityBindingResponse>,
}

impl From<Vec<IdentityBinding>> for IdentityBindingListResponse {
    fn from(bindings: Vec<IdentityBinding>) -> Self {
        Self {
            items: bindings.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateIdentityBindingRequest {
    pub(crate) issuer: String,
    pub(crate) subject: String,
}

const fn default_page() -> u64 {
    1
}

const fn default_page_size() -> u64 {
    20
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use time::OffsetDateTime;

    use super::*;
    use crate::domain::tenant::Tenant;

    #[test]
    fn requests_reject_unknown_fields_and_clear_description() {
        assert!(
            serde_json::from_value::<CreateTenantRequest>(json!({
                "slug": "tenant-a",
                "name": "Tenant A",
                "api_keys_enabled": true
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<UpdateTenantRequest>(json!({
                "name": "Tenant A",
                "slug": "tenant-b"
            }))
            .is_err()
        );

        let missing: UpdateTenantRequest =
            serde_json::from_value(json!({"name": "  Tenant A  "})).expect("valid update");
        let missing = missing.into_domain().expect("valid domain update");
        assert_eq!(missing.name, "Tenant A");
        assert_eq!(missing.description, None);

        let null: UpdateTenantRequest = serde_json::from_value(json!({
            "name": "Tenant A",
            "description": null
        }))
        .expect("valid update");
        assert_eq!(
            null.into_domain().expect("valid domain update").description,
            None
        );

        let create: CreateTenantRequest = serde_json::from_value(json!({
            "slug": " tenant-a ",
            "name": " Tenant A ",
            "description": " "
        }))
        .expect("valid create");
        let definition = create.into_domain().expect("valid definition");
        assert_eq!(definition.slug, "tenant-a");
        assert_eq!(definition.description, None);
    }

    #[test]
    fn list_params_apply_defaults_and_validate_search() {
        let defaults: ListTenantsParams =
            serde_json::from_value(json!({})).expect("defaults apply");
        assert_eq!(defaults.page, 1);
        assert_eq!(defaults.page_size, 20);

        let query = TenantQuery::try_from(ListTenantsParams {
            page: 2,
            page_size: 50,
            query: Some("  acme  ".to_owned()),
            status: Some(TenantStatusDto::Disabled),
        })
        .expect("valid query");
        assert_eq!(query.page, 2);
        assert_eq!(query.page_size, 50);
        assert_eq!(query.query.as_deref(), Some("acme"));
        assert_eq!(query.status, Some(TenantStatus::Disabled));

        assert_eq!(
            TenantQuery::try_from(ListTenantsParams {
                page: 1,
                page_size: 20,
                query: Some("q".repeat(201)),
                status: None,
            }),
            Err(TenantApplicationError::InvalidQuery)
        );
    }

    #[test]
    fn tenant_response_serializes_confirmed_contract_shape() {
        let now = OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("valid timestamp");
        let tenant_id = Uuid::from_u128(42);
        let response = TenantResponse::from(TenantSummary {
            tenant: Tenant {
                id: tenant_id,
                slug: "tenant-a".to_owned(),
                name: "Tenant A".to_owned(),
                description: Some("Research".to_owned()),
                status: TenantStatus::Disabled,
                api_keys_enabled: false,
                created_at: now,
                updated_at: now,
                disabled_at: Some(now),
            },
            user_count: 7,
            active_user_count: 5,
            model_count: 3,
            channel_count: 2,
            mcp_service_count: 4,
        });
        let value = serde_json::to_value(response).expect("serializes");
        assert_eq!(value["id"], json!(tenant_id.to_string()));
        assert_eq!(value["slug"], "tenant-a");
        assert_eq!(value["status"], "disabled");
        assert_eq!(value["api_keys_enabled"], false);
        assert_eq!(value["counts"]["user_count"], 7);
        assert_eq!(value["counts"]["active_user_count"], 5);
        assert_eq!(value["counts"]["model_count"], 3);
        assert_eq!(value["counts"]["channel_count"], 2);
        assert_eq!(value["counts"]["mcp_service_count"], 4);
        assert_eq!(value["created_at"], "2023-11-14T22:13:20Z");
        assert_eq!(value["disabled_at"], "2023-11-14T22:13:20Z");
        assert!(value.get("user_count").is_none());
    }

    #[test]
    fn identity_binding_responses_serialize_expected_fields() {
        let binding = IdentityBinding {
            id: Uuid::from_u128(7),
            tenant_id: Uuid::from_u128(8),
            issuer: "https://idp.example.test".to_owned(),
            subject: "subject-1".to_owned(),
            created_at: OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("timestamp"),
        };
        let list = IdentityBindingListResponse::from(vec![binding]);
        let value = serde_json::to_value(list).expect("serializes");
        assert_eq!(value["items"].as_array().map(Vec::len), Some(1));
        assert_eq!(value["items"][0]["issuer"], "https://idp.example.test");
        assert_eq!(value["items"][0]["subject"], "subject-1");
        assert_eq!(value["items"][0]["created_at"], "2023-11-14T22:13:20Z");
    }
}
