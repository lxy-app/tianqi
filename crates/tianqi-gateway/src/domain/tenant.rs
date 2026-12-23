use time::OffsetDateTime;
use uuid::Uuid;

const MAX_SLUG_CHARS: usize = 32;
const MAX_NAME_CHARS: usize = 100;
const MAX_DESCRIPTION_CHARS: usize = 500;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TenantStatus {
    Active,
    Disabled,
}

impl TenantStatus {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TenantDefinition {
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
}

impl TenantDefinition {
    pub(crate) fn new(
        slug: String,
        name: String,
        description: Option<String>,
    ) -> Result<Self, TenantError> {
        let definition = Self {
            slug: slug.trim().to_owned(),
            name: name.trim().to_owned(),
            description: normalize_description(description)?,
        };
        validate_slug(&definition.slug)?;
        validate_name(&definition.name)?;
        Ok(definition)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TenantUpdate {
    pub(crate) name: String,
    pub(crate) description: Option<String>,
}

impl TenantUpdate {
    pub(crate) fn new(name: String, description: Option<String>) -> Result<Self, TenantError> {
        let name = name.trim().to_owned();
        validate_name(&name)?;
        Ok(Self {
            name,
            description: normalize_description(description)?,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Tenant {
    pub(crate) id: Uuid,
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) status: TenantStatus,
    pub(crate) api_keys_enabled: bool,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
    pub(crate) disabled_at: Option<OffsetDateTime>,
}

#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum TenantError {
    #[error("the tenant slug is invalid")]
    InvalidSlug,
    #[error("the tenant name is invalid")]
    InvalidName,
    #[error("the tenant description is invalid")]
    InvalidDescription,
}

fn validate_slug(slug: &str) -> Result<(), TenantError> {
    let length = slug.chars().count();
    if !(2..=MAX_SLUG_CHARS).contains(&length)
        || !slug
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_lowercase())
        || !slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        || slug.ends_with('-')
        || slug.contains("--")
    {
        return Err(TenantError::InvalidSlug);
    }
    Ok(())
}

fn validate_name(name: &str) -> Result<(), TenantError> {
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(TenantError::InvalidName);
    }
    Ok(())
}

fn normalize_description(description: Option<String>) -> Result<Option<String>, TenantError> {
    let description = description.and_then(|value| {
        let value = value.trim().to_owned();
        (!value.is_empty()).then_some(value)
    });
    if description.as_ref().is_some_and(|value| {
        value.chars().count() > MAX_DESCRIPTION_CHARS || value.chars().any(char::is_control)
    }) {
        return Err(TenantError::InvalidDescription);
    }
    Ok(description)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tenant_definition_normalizes_display_fields() {
        let definition = TenantDefinition::new(
            "tenant-a".to_owned(),
            "  租户 A  ".to_owned(),
            Some("  研发使用  ".to_owned()),
        )
        .expect("valid tenant");
        assert_eq!(definition.slug, "tenant-a");
        assert_eq!(definition.name, "租户 A");
        assert_eq!(definition.description.as_deref(), Some("研发使用"));
    }

    #[test]
    fn tenant_slug_is_stable_ascii_identifier() {
        for slug in [
            "a",
            "1tenant",
            "Tenant",
            "tenant_a",
            "-tenant",
            "tenant-",
            "tenant--a",
        ] {
            assert_eq!(
                TenantDefinition::new(slug.to_owned(), "Tenant".to_owned(), None),
                Err(TenantError::InvalidSlug),
                "slug should be rejected: {slug}"
            );
        }
        assert!(TenantDefinition::new("a1".to_owned(), "Tenant".to_owned(), None).is_ok());
    }

    #[test]
    fn empty_or_control_display_values_are_rejected() {
        assert_eq!(
            TenantUpdate::new(" ".to_owned(), None),
            Err(TenantError::InvalidName)
        );
        assert_eq!(
            TenantUpdate::new("Tenant".to_owned(), Some("bad\ndescription".to_owned())),
            Err(TenantError::InvalidDescription)
        );
    }
}
