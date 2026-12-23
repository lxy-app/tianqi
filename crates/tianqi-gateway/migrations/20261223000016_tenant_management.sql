-- Tenant lifecycle metadata, OIDC identity pre-bindings, and explicit tenant
-- ownership on audit, usage, ledger, balance adjustment, and MCP execution
-- records. Existing rows keep their created_at timestamps and are assigned to
-- the default tenant; all uuid primary keys default to uuidv7().

ALTER TABLE tenants
    ADD COLUMN name text,
    ADD COLUMN description text,
    ADD COLUMN status text DEFAULT 'active',
    ADD COLUMN updated_at timestamptz DEFAULT now(),
    ADD COLUMN disabled_at timestamptz;

UPDATE tenants
SET name = slug,
    status = COALESCE(status, 'active'),
    updated_at = created_at
WHERE name IS NULL OR status IS NULL OR updated_at IS NULL;

ALTER TABLE tenants
    ALTER COLUMN name SET NOT NULL,
    ALTER COLUMN status SET NOT NULL,
    ALTER COLUMN status SET DEFAULT 'active',
    ALTER COLUMN updated_at SET NOT NULL,
    ALTER COLUMN updated_at SET DEFAULT now(),
    ADD CONSTRAINT tenants_status_check CHECK (status IN ('active', 'disabled'));

CREATE INDEX tenants_status_created_idx
    ON tenants (status, created_at DESC, id DESC);

CREATE TABLE tenant_identity_bindings (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    tenant_id uuid NOT NULL REFERENCES tenants(id),
    issuer text NOT NULL CHECK (
        btrim(issuer) <> ''
        AND char_length(issuer) <= 512
        AND issuer !~ '[[:cntrl:]]'
    ),
    subject text NOT NULL CHECK (
        btrim(subject) <> ''
        AND char_length(subject) <= 255
        AND subject !~ '[[:cntrl:]]'
    ),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (issuer, subject)
);

CREATE INDEX tenant_identity_bindings_tenant_idx
    ON tenant_identity_bindings (tenant_id, created_at DESC, id DESC);

ALTER TABLE audit_events
    ADD COLUMN tenant_id uuid REFERENCES tenants(id);

UPDATE audit_events
SET tenant_id = (SELECT id FROM tenants WHERE slug = 'default')
WHERE tenant_id IS NULL;

CREATE INDEX audit_events_tenant_time_idx
    ON audit_events (tenant_id, occurred_at DESC, id DESC)
    WHERE tenant_id IS NOT NULL;

INSERT INTO mcp_policy_state (tenant_id, current_release_id, updated_at)
SELECT id, NULL, now()
FROM tenants
ON CONFLICT (tenant_id) DO NOTHING;

ALTER TABLE message_calls
    ADD COLUMN tenant_id uuid;

UPDATE message_calls AS mc
SET tenant_id = u.tenant_id
FROM users AS u
WHERE u.id = mc.user_id AND mc.tenant_id IS NULL;

ALTER TABLE message_calls
    ALTER COLUMN tenant_id SET NOT NULL,
    ADD CONSTRAINT message_calls_tenant_id_fk
        FOREIGN KEY (tenant_id) REFERENCES tenants(id);

CREATE INDEX message_calls_tenant_created_idx
    ON message_calls (tenant_id, created_at DESC, id DESC);

ALTER TABLE money_ledger
    ADD COLUMN tenant_id uuid;

UPDATE money_ledger AS ml
SET tenant_id = u.tenant_id
FROM users AS u
WHERE u.id = ml.user_id AND ml.tenant_id IS NULL;

ALTER TABLE money_ledger
    ALTER COLUMN tenant_id SET NOT NULL,
    ADD CONSTRAINT money_ledger_tenant_id_fk
        FOREIGN KEY (tenant_id) REFERENCES tenants(id);

CREATE INDEX money_ledger_tenant_created_idx
    ON money_ledger (tenant_id, created_at DESC, id DESC);

ALTER TABLE balance_adjustments
    ADD COLUMN tenant_id uuid;

UPDATE balance_adjustments AS ba
SET tenant_id = u.tenant_id
FROM users AS u
WHERE u.id = ba.user_id AND ba.tenant_id IS NULL;

ALTER TABLE balance_adjustments
    ALTER COLUMN tenant_id SET NOT NULL,
    ADD CONSTRAINT balance_adjustments_tenant_id_fk
        FOREIGN KEY (tenant_id) REFERENCES tenants(id);

CREATE INDEX balance_adjustments_tenant_created_idx
    ON balance_adjustments (tenant_id, created_at DESC, id DESC);

ALTER TABLE mcp_execution_records
    ADD COLUMN tenant_id uuid;

UPDATE mcp_execution_records AS mer
SET tenant_id = u.tenant_id
FROM users AS u
WHERE u.id = mer.user_id AND mer.tenant_id IS NULL;

ALTER TABLE mcp_execution_records
    ALTER COLUMN tenant_id SET NOT NULL,
    ADD CONSTRAINT mcp_execution_records_tenant_id_fk
        FOREIGN KEY (tenant_id) REFERENCES tenants(id);

CREATE INDEX mcp_execution_records_tenant_created_idx
    ON mcp_execution_records (tenant_id, created_at DESC, id DESC);
