use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};
use url::Url;

use super::asset::ProviderBaseUrl;

const MAX_NAME_BYTES: usize = 100;
const MAX_DESCRIPTION_BYTES: usize = 2000;
const MAX_PATH_TEMPLATE_BYTES: usize = 1024;
const MAX_REQUEST_URL_BYTES: usize = 16 * 1024;
const MAX_PATH_SEGMENTS: usize = 32;
const MAX_QUERY_PARAMETERS: usize = 32;
const MAX_SCHEMA_BYTES: usize = 64 * 1024;
const MAX_SCHEMA_PROPERTIES: usize = 64;
const MAX_ENUM_VALUES: usize = 32;
const MAX_PARAMETER_NAME_BYTES: usize = 64;
const MAX_ARGUMENT_VALUE_BYTES: usize = 4096;
const MIN_TIMEOUT_SECONDS: u32 = 1;
const MAX_TIMEOUT_SECONDS: u32 = 120;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum McpAssetError {
    #[error("the MCP asset name is invalid")]
    InvalidName,
    #[error("the REST base URL is invalid or unsafe")]
    InvalidBaseUrl,
    #[error("only the GET method is supported for read-only tools")]
    UnsupportedMethod,
    #[error("the REST operation path template is invalid")]
    InvalidPathTemplate,
    #[error("the REST operation parameter is invalid")]
    InvalidParameter,
    #[error("the REST operation declares a duplicate parameter")]
    DuplicateParameter,
    #[error("the tool description is invalid")]
    InvalidDescription,
    #[error("the tool timeout is invalid")]
    InvalidTimeout,
    #[error("the input schema is invalid")]
    InvalidInputSchema,
    #[error("the input schema uses unsupported JSON Schema keywords")]
    UnsupportedInputSchema,
    #[error("the input schema does not match the fixed REST binding")]
    SchemaBindingMismatch,
    #[error("a required tool argument is missing")]
    MissingArgument,
    #[error("an unknown tool argument was supplied")]
    UnknownArgument,
    #[error("a tool argument does not satisfy its declared schema")]
    InvalidArgument,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum McpHttpMethod {
    Get,
}

impl McpHttpMethod {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "GET" => Some(Self::Get),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum McpToolEffect {
    Read,
    Write,
}

impl McpToolEffect {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "read" => Some(Self::Read),
            "write" => Some(Self::Write),
            _ => None,
        }
    }

    pub(crate) const fn is_read_only(self) -> bool {
        matches!(self, Self::Read)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum McpRiskLevel {
    Low,
    Medium,
    High,
}

impl McpRiskLevel {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }
}

/// Validates a stable asset/service/tool name. Names are used in URLs and
/// identifiers, so only a bounded ASCII alphabet is accepted.
pub(crate) fn validate_mcp_name(value: &str) -> Result<(), McpAssetError> {
    if value.is_empty()
        || value.len() > MAX_NAME_BYTES
        || value == "."
        || value == ".."
        || value
            .bytes()
            .any(|byte| !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')))
        || !value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
    {
        return Err(McpAssetError::InvalidName);
    }
    Ok(())
}

fn validate_parameter_name(value: &str) -> Result<(), McpAssetError> {
    if value.is_empty()
        || value.len() > MAX_PARAMETER_NAME_BYTES
        || !value
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err(McpAssetError::InvalidParameter);
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct McpRestBaseUrl(Url);

impl McpRestBaseUrl {
    pub(crate) fn parse(value: &str) -> Result<Self, McpAssetError> {
        let parsed = ProviderBaseUrl::parse(value).map_err(|_| McpAssetError::InvalidBaseUrl)?;
        let mut url = parsed.url().clone();
        let path = url.path().to_owned();
        if path.contains(['{', '}']) {
            return Err(McpAssetError::InvalidBaseUrl);
        }
        if path != "/" {
            let trimmed = path.strip_suffix('/').unwrap_or(&path);
            if trimmed.ends_with('/')
                || trimmed.is_empty()
                || trimmed
                    .split('/')
                    .skip(1)
                    .any(|segment| segment.is_empty() || segment == "." || segment == "..")
            {
                return Err(McpAssetError::InvalidBaseUrl);
            }
            let trimmed = trimmed.to_owned();
            url.set_path(&trimmed);
        }
        Ok(Self(url))
    }

    pub(crate) fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub(crate) fn url(&self) -> &Url {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum McpPathSegment {
    Literal(String),
    Parameter(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct McpPathTemplate {
    raw: String,
    segments: Vec<McpPathSegment>,
    parameters: BTreeSet<String>,
}

impl McpPathTemplate {
    pub(crate) fn parse(value: &str) -> Result<Self, McpAssetError> {
        if value.is_empty()
            || value.len() > MAX_PATH_TEMPLATE_BYTES
            || !value.starts_with('/')
            || value.ends_with('/') && value.len() > 1
        {
            return Err(McpAssetError::InvalidPathTemplate);
        }

        let mut segments = Vec::new();
        let mut parameters = BTreeSet::new();
        if value != "/" {
            for segment in value.split('/').skip(1) {
                if segment.is_empty() {
                    return Err(McpAssetError::InvalidPathTemplate);
                }
                if let Some(inner) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                    validate_parameter_name(inner)?;
                    if !parameters.insert(inner.to_owned()) {
                        return Err(McpAssetError::DuplicateParameter);
                    }
                    segments.push(McpPathSegment::Parameter(inner.to_owned()));
                } else {
                    if segment.contains(['{', '}'])
                        || segment == "."
                        || segment == ".."
                        || !segment.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric()
                                || matches!(byte, b'_' | b'-' | b'.' | b'~')
                        })
                    {
                        return Err(McpAssetError::InvalidPathTemplate);
                    }
                    segments.push(McpPathSegment::Literal(segment.to_owned()));
                }
            }
            if segments.len() > MAX_PATH_SEGMENTS {
                return Err(McpAssetError::InvalidPathTemplate);
            }
        }

        Ok(Self {
            raw: value.to_owned(),
            segments,
            parameters,
        })
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.raw
    }

    pub(crate) fn segments(&self) -> &[McpPathSegment] {
        &self.segments
    }

    pub(crate) fn parameters(&self) -> &BTreeSet<String> {
        &self.parameters
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct McpRestOperationDefinition {
    pub(crate) name: String,
    pub(crate) method: McpHttpMethod,
    pub(crate) path_template: McpPathTemplate,
    pub(crate) query_parameters: Vec<String>,
}

impl McpRestOperationDefinition {
    pub(crate) fn validate(&self) -> Result<(), McpAssetError> {
        validate_mcp_name(&self.name)?;
        if self.method != McpHttpMethod::Get {
            return Err(McpAssetError::UnsupportedMethod);
        }
        if self.query_parameters.len() > MAX_QUERY_PARAMETERS {
            return Err(McpAssetError::InvalidParameter);
        }
        let mut seen = BTreeSet::new();
        for name in &self.query_parameters {
            validate_parameter_name(name)?;
            if !seen.insert(name.as_str()) {
                return Err(McpAssetError::DuplicateParameter);
            }
            if self.path_template.parameters().contains(name) {
                return Err(McpAssetError::DuplicateParameter);
            }
        }
        Ok(())
    }

    pub(crate) fn validate_binding(&self, schema: &McpInputSchema) -> Result<(), McpAssetError> {
        self.validate()?;
        let expected = self
            .path_template
            .parameters()
            .iter()
            .chain(self.query_parameters.iter())
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        let actual = schema
            .properties
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        if expected != actual {
            return Err(McpAssetError::SchemaBindingMismatch);
        }
        if self
            .path_template
            .parameters()
            .iter()
            .any(|name| !schema.required.contains(name))
        {
            return Err(McpAssetError::SchemaBindingMismatch);
        }
        Ok(())
    }

    pub(crate) fn build_url(
        &self,
        base: &McpRestBaseUrl,
        arguments: &BTreeMap<String, String>,
    ) -> Result<Url, McpAssetError> {
        self.validate()?;
        let mut url = base.url().clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| McpAssetError::InvalidPathTemplate)?;
            segments.pop_if_empty();
            for segment in self.path_template.segments() {
                match segment {
                    McpPathSegment::Literal(value) => {
                        segments.push(value);
                    }
                    McpPathSegment::Parameter(name) => {
                        let value = arguments.get(name).ok_or(McpAssetError::MissingArgument)?;
                        if value.is_empty() || value == "." || value == ".." {
                            return Err(McpAssetError::InvalidArgument);
                        }
                        segments.push(value);
                    }
                }
            }
        }
        {
            let mut query = url.query_pairs_mut();
            for name in &self.query_parameters {
                if let Some(value) = arguments.get(name) {
                    query.append_pair(name, value);
                }
            }
        }
        if url.as_str().len() > MAX_REQUEST_URL_BYTES {
            return Err(McpAssetError::InvalidArgument);
        }
        Ok(url)
    }

    pub(crate) fn validate_path_arguments(
        &self,
        arguments: &BTreeMap<String, String>,
    ) -> Result<(), McpAssetError> {
        for name in self.path_template.parameters() {
            let value = arguments.get(name).ok_or(McpAssetError::MissingArgument)?;
            if value.is_empty() || value == "." || value == ".." {
                return Err(McpAssetError::InvalidArgument);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum McpScalarType {
    String,
    Integer,
    Number,
    Boolean,
}

#[derive(Clone, Debug, PartialEq)]
struct McpScalarSchema {
    kind: McpScalarType,
    enum_values: Option<Vec<Value>>,
    min_length: Option<usize>,
    max_length: Option<usize>,
    minimum: Option<f64>,
    maximum: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct McpInputSchema {
    raw: Value,
    properties: BTreeMap<String, McpScalarSchema>,
    required: BTreeSet<String>,
}

impl McpInputSchema {
    pub(crate) fn parse(value: Value) -> Result<Self, McpAssetError> {
        let size = serde_json::to_vec(&value)
            .map_err(|_| McpAssetError::InvalidInputSchema)?
            .len();
        if size > MAX_SCHEMA_BYTES {
            return Err(McpAssetError::InvalidInputSchema);
        }
        let object = value.as_object().ok_or(McpAssetError::InvalidInputSchema)?;
        for key in object.keys() {
            if !matches!(
                key.as_str(),
                "type"
                    | "properties"
                    | "required"
                    | "additionalProperties"
                    | "description"
                    | "title"
            ) {
                return Err(McpAssetError::UnsupportedInputSchema);
            }
        }
        if object.get("type").and_then(Value::as_str) != Some("object") {
            return Err(McpAssetError::InvalidInputSchema);
        }
        if object.get("additionalProperties").and_then(Value::as_bool) != Some(false) {
            return Err(McpAssetError::InvalidInputSchema);
        }
        for key in ["description", "title"] {
            if let Some(value) = object.get(key)
                && !value.is_string()
            {
                return Err(McpAssetError::InvalidInputSchema);
            }
        }

        let properties = object
            .get("properties")
            .and_then(Value::as_object)
            .ok_or(McpAssetError::InvalidInputSchema)?;
        if properties.len() > MAX_SCHEMA_PROPERTIES {
            return Err(McpAssetError::InvalidInputSchema);
        }
        let mut parsed = BTreeMap::new();
        for (name, value) in properties {
            validate_parameter_name(name).map_err(|_| McpAssetError::InvalidInputSchema)?;
            parsed.insert(name.clone(), parse_property(value)?);
        }

        let mut required = BTreeSet::new();
        if let Some(values) = object.get("required") {
            let values = values.as_array().ok_or(McpAssetError::InvalidInputSchema)?;
            if values.len() > parsed.len() {
                return Err(McpAssetError::InvalidInputSchema);
            }
            for value in values {
                let name = value.as_str().ok_or(McpAssetError::InvalidInputSchema)?;
                if !parsed.contains_key(name) || !required.insert(name.to_owned()) {
                    return Err(McpAssetError::InvalidInputSchema);
                }
            }
        }

        Ok(Self {
            raw: value,
            properties: parsed,
            required,
        })
    }

    pub(crate) fn raw(&self) -> &Value {
        &self.raw
    }

    pub(crate) fn validate_arguments(
        &self,
        arguments: &Map<String, Value>,
    ) -> Result<BTreeMap<String, String>, McpAssetError> {
        if arguments
            .keys()
            .any(|name| !self.properties.contains_key(name))
        {
            return Err(McpAssetError::UnknownArgument);
        }
        if self
            .required
            .iter()
            .any(|name| !arguments.contains_key(name))
        {
            return Err(McpAssetError::MissingArgument);
        }

        let mut normalized = BTreeMap::new();
        for (name, schema) in &self.properties {
            let Some(value) = arguments.get(name) else {
                continue;
            };
            let text = normalize_argument(value, schema)?;
            if text.len() > MAX_ARGUMENT_VALUE_BYTES {
                return Err(McpAssetError::InvalidArgument);
            }
            normalized.insert(name.clone(), text);
        }
        Ok(normalized)
    }
}

fn parse_property(value: &Value) -> Result<McpScalarSchema, McpAssetError> {
    let object = value.as_object().ok_or(McpAssetError::InvalidInputSchema)?;
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "type"
                | "description"
                | "title"
                | "enum"
                | "minLength"
                | "maxLength"
                | "minimum"
                | "maximum"
        ) {
            return Err(McpAssetError::UnsupportedInputSchema);
        }
    }
    let kind = match object.get("type").and_then(Value::as_str) {
        Some("string") => McpScalarType::String,
        Some("integer") => McpScalarType::Integer,
        Some("number") => McpScalarType::Number,
        Some("boolean") => McpScalarType::Boolean,
        _ => return Err(McpAssetError::InvalidInputSchema),
    };
    for key in ["description", "title"] {
        if let Some(value) = object.get(key)
            && !value.is_string()
        {
            return Err(McpAssetError::InvalidInputSchema);
        }
    }
    let min_length = parse_length(object.get("minLength"))?;
    let max_length = parse_length(object.get("maxLength"))?;
    if min_length
        .zip(max_length)
        .is_some_and(|(min, max)| min > max)
    {
        return Err(McpAssetError::InvalidInputSchema);
    }
    let minimum = parse_bound(object.get("minimum"))?;
    let maximum = parse_bound(object.get("maximum"))?;
    if minimum.zip(maximum).is_some_and(|(min, max)| min > max) {
        return Err(McpAssetError::InvalidInputSchema);
    }
    if kind != McpScalarType::String && (min_length.is_some() || max_length.is_some()) {
        return Err(McpAssetError::InvalidInputSchema);
    }
    if !matches!(kind, McpScalarType::Integer | McpScalarType::Number)
        && (minimum.is_some() || maximum.is_some())
    {
        return Err(McpAssetError::InvalidInputSchema);
    }
    let enum_values = match object.get("enum") {
        Some(Value::Array(values)) if !values.is_empty() && values.len() <= MAX_ENUM_VALUES => {
            let mut seen = BTreeSet::new();
            for value in values {
                if !matches_scalar_type(value, kind) {
                    return Err(McpAssetError::InvalidInputSchema);
                }
                if !seen.insert(value.to_string()) {
                    return Err(McpAssetError::InvalidInputSchema);
                }
            }
            Some(values.clone())
        }
        Some(_) => return Err(McpAssetError::InvalidInputSchema),
        None => None,
    };

    Ok(McpScalarSchema {
        kind,
        enum_values,
        min_length,
        max_length,
        minimum,
        maximum,
    })
}

fn parse_length(value: Option<&Value>) -> Result<Option<usize>, McpAssetError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let length = value
        .as_u64()
        .and_then(|value| usize::try_from(value).ok())
        .ok_or(McpAssetError::InvalidInputSchema)?;
    Ok(Some(length))
}

fn parse_bound(value: Option<&Value>) -> Result<Option<f64>, McpAssetError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let number = value
        .as_f64()
        .filter(|number| number.is_finite())
        .ok_or(McpAssetError::InvalidInputSchema)?;
    Ok(Some(number))
}

fn matches_scalar_type(value: &Value, kind: McpScalarType) -> bool {
    match kind {
        McpScalarType::String => value.is_string(),
        McpScalarType::Integer => value.is_i64() || value.is_u64(),
        McpScalarType::Number => value.is_number(),
        McpScalarType::Boolean => value.is_boolean(),
    }
}

fn normalize_argument(value: &Value, schema: &McpScalarSchema) -> Result<String, McpAssetError> {
    let normalized = match schema.kind {
        McpScalarType::String => {
            let value = value.as_str().ok_or(McpAssetError::InvalidArgument)?;
            let length = value.chars().count();
            if schema.min_length.is_some_and(|min| length < min)
                || schema.max_length.is_some_and(|max| length > max)
            {
                return Err(McpAssetError::InvalidArgument);
            }
            value.to_owned()
        }
        McpScalarType::Integer => {
            let value = value.as_i64().ok_or(McpAssetError::InvalidArgument)?;
            let as_float = value as f64;
            if schema.minimum.is_some_and(|min| as_float < min)
                || schema.maximum.is_some_and(|max| as_float > max)
            {
                return Err(McpAssetError::InvalidArgument);
            }
            value.to_string()
        }
        McpScalarType::Number => {
            let value = value
                .as_f64()
                .filter(|value| value.is_finite())
                .ok_or(McpAssetError::InvalidArgument)?;
            if schema.minimum.is_some_and(|min| value < min)
                || schema.maximum.is_some_and(|max| value > max)
            {
                return Err(McpAssetError::InvalidArgument);
            }
            value.to_string()
        }
        McpScalarType::Boolean => {
            let value = value.as_bool().ok_or(McpAssetError::InvalidArgument)?;
            value.to_string()
        }
    };
    if !argument_matches_enum(value, schema) {
        return Err(McpAssetError::InvalidArgument);
    }
    Ok(normalized)
}

fn argument_matches_enum(value: &Value, schema: &McpScalarSchema) -> bool {
    let Some(values) = &schema.enum_values else {
        return true;
    };
    values.iter().any(|candidate| match schema.kind {
        McpScalarType::String => candidate.as_str() == value.as_str(),
        McpScalarType::Integer => candidate.as_i64() == value.as_i64(),
        McpScalarType::Number => candidate.as_f64() == value.as_f64(),
        McpScalarType::Boolean => candidate.as_bool() == value.as_bool(),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct McpToolVersionDefinition {
    pub(crate) description: Option<String>,
    pub(crate) input_schema: McpInputSchema,
    pub(crate) effect: McpToolEffect,
    pub(crate) risk_level: McpRiskLevel,
    pub(crate) rest_operation_id: uuid::Uuid,
    pub(crate) timeout_seconds: u32,
}

impl McpToolVersionDefinition {
    pub(crate) fn validate(&self) -> Result<(), McpAssetError> {
        if let Some(description) = &self.description
            && (description.is_empty()
                || description.len() > MAX_DESCRIPTION_BYTES
                || description.chars().any(char::is_control))
        {
            return Err(McpAssetError::InvalidDescription);
        }
        if self.rest_operation_id.is_nil()
            || !(MIN_TIMEOUT_SECONDS..=MAX_TIMEOUT_SECONDS).contains(&self.timeout_seconds)
        {
            return Err(McpAssetError::InvalidTimeout);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn schema() -> McpInputSchema {
        McpInputSchema::parse(json!({
            "type": "object",
            "properties": {
                "id": {"type": "integer", "minimum": 1},
                "status": {"type": "string", "enum": ["open", "closed"]},
                "include": {"type": "boolean"}
            },
            "required": ["id"],
            "additionalProperties": false
        }))
        .expect("valid schema")
    }

    #[test]
    fn path_parameters_must_be_required_and_match_schema_properties() {
        let operation = McpRestOperationDefinition {
            name: "invoice.query".to_owned(),
            method: McpHttpMethod::Get,
            path_template: McpPathTemplate::parse("/invoices/{id}").expect("path"),
            query_parameters: vec!["status".to_owned(), "include".to_owned()],
        };
        operation
            .validate_binding(&schema())
            .expect("binding is complete");

        let invalid_schema = McpInputSchema::parse(json!({
            "type": "object",
            "properties": {
                "id": {"type": "integer"},
                "status": {"type": "string"},
                "include": {"type": "boolean"}
            },
            "required": ["status"],
            "additionalProperties": false
        }))
        .expect("schema is valid on its own");
        assert_eq!(
            operation.validate_binding(&invalid_schema),
            Err(McpAssetError::SchemaBindingMismatch)
        );
    }

    #[test]
    fn arguments_are_type_checked_and_normalized_for_query_mapping() {
        let normalized = schema()
            .validate_arguments(
                &json!({"id": 42, "status": "open", "include": true})
                    .as_object()
                    .expect("object")
                    .clone(),
            )
            .expect("arguments");
        assert_eq!(
            normalized,
            BTreeMap::from([
                ("id".to_owned(), "42".to_owned()),
                ("include".to_owned(), "true".to_owned()),
                ("status".to_owned(), "open".to_owned()),
            ])
        );
    }

    #[test]
    fn unbounded_json_schema_features_are_rejected() {
        for schema in [
            json!({"type": "object", "properties": {}, "additionalProperties": true}),
            json!({
                "type": "object",
                "properties": {"filter": {"type": "object"}},
                "additionalProperties": false
            }),
            json!({
                "type": "object",
                "properties": {"id": {"$ref": "https://example.test/schema.json"}},
                "additionalProperties": false
            }),
        ] {
            assert!(McpInputSchema::parse(schema).is_err());
        }
    }

    #[test]
    fn numeric_enum_membership_uses_json_number_equality() {
        let schema = McpInputSchema::parse(json!({
            "type": "object",
            "properties": {"amount": {"type": "number", "enum": [1]}},
            "additionalProperties": false
        }))
        .expect("schema");
        let arguments = json!({"amount": 1.0});
        let normalized = schema
            .validate_arguments(arguments.as_object().expect("object"))
            .expect("1 and 1.0 are the same JSON number");
        assert_eq!(normalized.get("amount").map(String::as_str), Some("1"));
    }

    #[test]
    fn unsafe_or_ambiguous_base_urls_are_rejected() {
        for value in [
            "http://example.test",
            "https://user:password@example.test",
            "https://example.test/?query=value",
            "https://example.test/#fragment",
            "https://example.test/api//v1",
        ] {
            assert!(
                McpRestBaseUrl::parse(value).is_err(),
                "{value} must be rejected"
            );
        }
        assert!(McpRestBaseUrl::parse("http://127.0.0.1:8081/api").is_ok());
    }

    #[test]
    fn fixed_url_mapping_keeps_the_registered_prefix_and_encodes_path_values() {
        let operation = McpRestOperationDefinition {
            name: "invoice.get".to_owned(),
            method: McpHttpMethod::Get,
            path_template: McpPathTemplate::parse("/invoices/{id}").expect("path"),
            query_parameters: vec!["status".to_owned()],
        };
        let base = McpRestBaseUrl::parse("http://127.0.0.1:18080/api").expect("base URL");
        let url = operation
            .build_url(
                &base,
                &BTreeMap::from([
                    ("id".to_owned(), "a/b c".to_owned()),
                    ("status".to_owned(), "open".to_owned()),
                ]),
            )
            .expect("fixed URL");
        assert_eq!(
            url.as_str(),
            "http://127.0.0.1:18080/api/invoices/a%2Fb%20c?status=open"
        );

        for value in ["", ".", ".."] {
            assert_eq!(
                operation.build_url(
                    &base,
                    &BTreeMap::from([("id".to_owned(), value.to_owned())])
                ),
                Err(McpAssetError::InvalidArgument)
            );
        }
    }
}
