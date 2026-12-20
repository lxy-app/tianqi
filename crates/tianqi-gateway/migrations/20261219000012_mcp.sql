-- MCP control plane, immutable tool/service/policy releases, and the read-only
-- execution audit trail. Upstream credentials and tool arguments are never
-- stored in these tables.

CREATE TABLE mcp_rest_apis (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    tenant_id uuid NOT NULL REFERENCES tenants(id),
    name text NOT NULL CHECK (btrim(name) <> ''),
    base_url text NOT NULL CHECK (btrim(base_url) <> ''),
    disabled_at timestamptz,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL
);

CREATE UNIQUE INDEX mcp_rest_apis_name_idx
    ON mcp_rest_apis (tenant_id, lower(name));
CREATE INDEX mcp_rest_apis_tenant_idx ON mcp_rest_apis (tenant_id, id);

CREATE TABLE mcp_rest_operations (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    rest_api_id uuid NOT NULL REFERENCES mcp_rest_apis(id),
    name text NOT NULL CHECK (btrim(name) <> ''),
    method text NOT NULL CHECK (method IN ('GET')),
    path_template text NOT NULL CHECK (btrim(path_template) <> ''),
    query_parameters text[] NOT NULL DEFAULT '{}',
    disabled_at timestamptz,
    created_at timestamptz NOT NULL
);

CREATE UNIQUE INDEX mcp_rest_operations_name_idx
    ON mcp_rest_operations (rest_api_id, lower(name));
CREATE INDEX mcp_rest_operations_api_idx
    ON mcp_rest_operations (rest_api_id, id);

CREATE TABLE mcp_tools (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    tenant_id uuid NOT NULL REFERENCES tenants(id),
    name text NOT NULL CHECK (btrim(name) <> ''),
    disabled_at timestamptz,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL
);

CREATE UNIQUE INDEX mcp_tools_name_idx ON mcp_tools (tenant_id, lower(name));

CREATE TABLE mcp_tool_versions (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    tool_id uuid NOT NULL REFERENCES mcp_tools(id),
    version integer NOT NULL CHECK (version > 0),
    description text,
    input_schema jsonb NOT NULL CHECK (jsonb_typeof(input_schema) = 'object'),
    effect text NOT NULL CHECK (effect IN ('read', 'write')),
    risk_level text NOT NULL CHECK (risk_level IN ('low', 'medium', 'high')),
    rest_operation_id uuid NOT NULL REFERENCES mcp_rest_operations(id),
    timeout_seconds integer NOT NULL CHECK (timeout_seconds BETWEEN 1 AND 120),
    created_at timestamptz NOT NULL,
    published_at timestamptz,
    UNIQUE (tool_id, version),
    UNIQUE (id, tool_id)
);

CREATE INDEX mcp_tool_versions_tool_idx
    ON mcp_tool_versions (tool_id, version DESC);
CREATE INDEX mcp_tool_versions_operation_idx
    ON mcp_tool_versions (rest_operation_id);

CREATE TABLE mcp_services (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    tenant_id uuid NOT NULL REFERENCES tenants(id),
    name text NOT NULL CHECK (btrim(name) <> ''),
    current_release_id uuid,
    disabled_at timestamptz,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL
);

CREATE UNIQUE INDEX mcp_services_name_idx ON mcp_services (tenant_id, lower(name));

CREATE TABLE mcp_service_versions (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    service_id uuid NOT NULL REFERENCES mcp_services(id),
    version integer NOT NULL CHECK (version > 0),
    created_at timestamptz NOT NULL,
    published_at timestamptz,
    retired_at timestamptz,
    UNIQUE (service_id, version),
    UNIQUE (id, service_id)
);

ALTER TABLE mcp_services
    ADD CONSTRAINT mcp_services_current_release_fk
    FOREIGN KEY (current_release_id, id)
    REFERENCES mcp_service_versions(id, service_id);

CREATE TABLE mcp_service_tool_exposures (
    service_version_id uuid NOT NULL REFERENCES mcp_service_versions(id),
    tool_id uuid NOT NULL REFERENCES mcp_tools(id),
    tool_version_id uuid NOT NULL,
    public_name text NOT NULL CHECK (btrim(public_name) <> ''),
    position integer NOT NULL CHECK (position >= 0),
    PRIMARY KEY (service_version_id, public_name),
    UNIQUE (service_version_id, position),
    UNIQUE (service_version_id, tool_id),
    FOREIGN KEY (tool_version_id, tool_id)
        REFERENCES mcp_tool_versions(id, tool_id)
);

CREATE INDEX mcp_service_exposures_tool_idx
    ON mcp_service_tool_exposures (tool_version_id);

CREATE TABLE mcp_policy_releases (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    tenant_id uuid NOT NULL REFERENCES tenants(id),
    version bigint NOT NULL CHECK (version > 0),
    created_at timestamptz NOT NULL,
    published_at timestamptz NOT NULL,
    UNIQUE (tenant_id, version)
);

CREATE TABLE mcp_policy_rules (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    release_id uuid NOT NULL REFERENCES mcp_policy_releases(id),
    group_id uuid NOT NULL REFERENCES "groups"(id),
    service_id uuid NOT NULL REFERENCES mcp_services(id),
    tool_version_id uuid REFERENCES mcp_tool_versions(id),
    action text NOT NULL CHECK (
        action IN ('service.use', 'tool.discover', 'tool.invoke')
    ),
    effect text NOT NULL CHECK (effect IN ('allow', 'deny')),
    CHECK (action <> 'service.use' OR tool_version_id IS NULL),
    CHECK (action = 'service.use' OR tool_version_id IS NOT NULL)
);

CREATE UNIQUE INDEX mcp_policy_rules_tuple_idx
    ON mcp_policy_rules (
        release_id,
        group_id,
        action,
        service_id,
        COALESCE(tool_version_id, '00000000-0000-0000-0000-000000000000'::uuid)
    );
CREATE INDEX mcp_policy_rules_release_idx ON mcp_policy_rules (release_id);
CREATE INDEX mcp_policy_rules_group_idx ON mcp_policy_rules (group_id);

CREATE TABLE mcp_policy_state (
    tenant_id uuid PRIMARY KEY REFERENCES tenants(id),
    current_release_id uuid REFERENCES mcp_policy_releases(id),
    updated_at timestamptz NOT NULL
);

INSERT INTO mcp_policy_state (tenant_id, current_release_id, updated_at)
SELECT id, NULL, now() FROM tenants WHERE slug = 'default';

CREATE TABLE mcp_execution_records (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    request_id text NOT NULL CHECK (btrim(request_id) <> ''),
    user_id uuid NOT NULL REFERENCES users(id),
    agent_id text,
    auth_method text NOT NULL CHECK (auth_method IN ('oidc', 'api_key')),
    api_key_id uuid REFERENCES user_api_keys(id),
    service_id uuid NOT NULL REFERENCES mcp_services(id),
    service_release_id uuid NOT NULL REFERENCES mcp_service_versions(id),
    tool_id uuid NOT NULL REFERENCES mcp_tools(id),
    tool_version_id uuid NOT NULL REFERENCES mcp_tool_versions(id),
    policy_release_id uuid REFERENCES mcp_policy_releases(id),
    tool_name text NOT NULL CHECK (btrim(tool_name) <> ''),
    status text NOT NULL CHECK (
        status IN ('pending', 'unknown', 'succeeded', 'failed')
    ),
    error_code text,
    snapshot_revision bigint,
    created_at timestamptz NOT NULL,
    upstream_started_at timestamptz,
    ended_at timestamptz,
    duration_ms bigint CHECK (duration_ms IS NULL OR duration_ms >= 0)
);

CREATE INDEX mcp_execution_records_user_idx
    ON mcp_execution_records (user_id, created_at DESC, id DESC);
CREATE INDEX mcp_execution_records_request_idx
    ON mcp_execution_records (request_id);
CREATE INDEX mcp_execution_records_service_idx
    ON mcp_execution_records (service_id, created_at DESC, id DESC);

CREATE FUNCTION prevent_published_mcp_tool_version_change()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        IF OLD.published_at IS NOT NULL THEN
            RAISE EXCEPTION 'published MCP tool version % is immutable', OLD.id
                USING ERRCODE = '55000';
        END IF;
        RETURN OLD;
    END IF;

    IF OLD.published_at IS NOT NULL THEN
        RAISE EXCEPTION 'published MCP tool version % is immutable', OLD.id
            USING ERRCODE = '55000';
    END IF;
    IF NEW.tool_id <> OLD.tool_id
        OR NEW.version <> OLD.version
        OR NEW.description IS DISTINCT FROM OLD.description
        OR NEW.input_schema IS DISTINCT FROM OLD.input_schema
        OR NEW.effect <> OLD.effect
        OR NEW.risk_level <> OLD.risk_level
        OR NEW.rest_operation_id <> OLD.rest_operation_id
        OR NEW.timeout_seconds <> OLD.timeout_seconds
    THEN
        RAISE EXCEPTION 'MCP tool version content is immutable; create a new version'
            USING ERRCODE = '55000';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER mcp_tool_versions_immutable
BEFORE UPDATE OR DELETE ON mcp_tool_versions
FOR EACH ROW EXECUTE FUNCTION prevent_published_mcp_tool_version_change();

CREATE FUNCTION prevent_published_mcp_service_version_change()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF TG_OP = 'DELETE' AND OLD.published_at IS NOT NULL THEN
        RAISE EXCEPTION 'published MCP service version % is immutable', OLD.id
            USING ERRCODE = '55000';
    END IF;
    IF TG_OP = 'UPDATE' AND OLD.published_at IS NOT NULL AND (
        NEW.service_id <> OLD.service_id
        OR NEW.version <> OLD.version
        OR NEW.created_at <> OLD.created_at
        OR NEW.published_at IS DISTINCT FROM OLD.published_at
    ) THEN
        RAISE EXCEPTION 'published MCP service version % content is immutable', OLD.id
            USING ERRCODE = '55000';
    END IF;
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER mcp_service_versions_immutable
BEFORE UPDATE OR DELETE ON mcp_service_versions
FOR EACH ROW EXECUTE FUNCTION prevent_published_mcp_service_version_change();

CREATE FUNCTION prevent_published_mcp_service_exposure_change()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    parent_published timestamptz;
BEGIN
    IF TG_OP = 'DELETE' THEN
        SELECT published_at INTO parent_published
        FROM mcp_service_versions WHERE id = OLD.service_version_id;
        IF parent_published IS NOT NULL THEN
            RAISE EXCEPTION 'exposures for a published MCP service version are immutable'
                USING ERRCODE = '55000';
        END IF;
        RETURN OLD;
    END IF;

    SELECT published_at INTO parent_published
    FROM mcp_service_versions WHERE id = NEW.service_version_id;
    IF parent_published IS NOT NULL THEN
        RAISE EXCEPTION 'exposures for a published MCP service version are immutable'
            USING ERRCODE = '55000';
    END IF;
    IF TG_OP = 'UPDATE' AND OLD.service_version_id <> NEW.service_version_id THEN
        SELECT published_at INTO parent_published
        FROM mcp_service_versions WHERE id = OLD.service_version_id;
        IF parent_published IS NOT NULL THEN
            RAISE EXCEPTION 'exposures for a published MCP service version are immutable'
                USING ERRCODE = '55000';
        END IF;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER mcp_service_exposures_immutable
BEFORE INSERT OR UPDATE OR DELETE ON mcp_service_tool_exposures
FOR EACH ROW EXECUTE FUNCTION prevent_published_mcp_service_exposure_change();

CREATE FUNCTION prevent_mcp_policy_release_change()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION 'MCP policy releases are immutable'
        USING ERRCODE = '55000';
END;
$$;

CREATE TRIGGER mcp_policy_releases_immutable
BEFORE UPDATE OR DELETE ON mcp_policy_releases
FOR EACH ROW EXECUTE FUNCTION prevent_mcp_policy_release_change();

CREATE FUNCTION prevent_mcp_policy_rule_change()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE EXCEPTION 'MCP policy rules are immutable'
        USING ERRCODE = '55000';
END;
$$;

CREATE TRIGGER mcp_policy_rules_immutable
BEFORE UPDATE OR DELETE ON mcp_policy_rules
FOR EACH ROW EXECUTE FUNCTION prevent_mcp_policy_rule_change();
