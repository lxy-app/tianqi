-- Anthropic-compatible Messages data plane, self-service API keys, group model
-- grants, cumulative token balances, and authoritative usage/accounting records.

ALTER TABLE tenants
    ADD COLUMN api_keys_enabled boolean NOT NULL DEFAULT false;

ALTER TABLE users
    ADD COLUMN api_keys_enabled boolean NOT NULL DEFAULT false;

CREATE TABLE user_api_keys (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    label text NOT NULL CHECK (btrim(label) <> ''),
    prefix text NOT NULL CHECK (btrim(prefix) <> ''),
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    created_at timestamptz NOT NULL,
    expires_at timestamptz,
    last_used_at timestamptz,
    revoked_at timestamptz
);

CREATE INDEX user_api_keys_user_idx
    ON user_api_keys (user_id, created_at DESC, id DESC);
CREATE UNIQUE INDEX user_api_keys_active_label_idx
    ON user_api_keys (user_id, lower(label))
    WHERE revoked_at IS NULL;

CREATE TABLE group_model_grants (
    group_id uuid NOT NULL REFERENCES "groups"(id) ON DELETE CASCADE,
    model_asset_id uuid NOT NULL REFERENCES assets(id),
    created_at timestamptz NOT NULL,
    PRIMARY KEY (group_id, model_asset_id)
);

CREATE INDEX group_model_grants_model_idx
    ON group_model_grants (model_asset_id, group_id);

CREATE TABLE token_accounts (
    user_id uuid PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    balance_tokens bigint NOT NULL DEFAULT 0,
    reserved_tokens bigint NOT NULL DEFAULT 0 CHECK (reserved_tokens >= 0),
    updated_at timestamptz NOT NULL
);

INSERT INTO token_accounts (user_id, updated_at)
SELECT id, now() FROM users;

CREATE TABLE message_calls (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    request_id text NOT NULL CHECK (btrim(request_id) <> ''),
    user_id uuid NOT NULL REFERENCES users(id),
    api_key_id uuid REFERENCES user_api_keys(id),
    auth_method text NOT NULL CHECK (auth_method IN ('oidc', 'api_key')),
    logical_model_id uuid NOT NULL REFERENCES assets(id),
    logical_model text NOT NULL CHECK (btrim(logical_model) <> ''),
    route_id uuid REFERENCES assets(id),
    snapshot_revision bigint,
    channel_id uuid REFERENCES assets(id),
    channel_model_id uuid REFERENCES channel_models(channel_model_id),
    credential_id uuid REFERENCES channel_credentials(id),
    status text NOT NULL CHECK (
        status IN ('pending', 'unknown', 'succeeded', 'failed', 'incomplete')
    ),
    error_code text,
    reserved_tokens bigint NOT NULL CHECK (reserved_tokens > 0),
    input_tokens bigint CHECK (input_tokens IS NULL OR input_tokens >= 0),
    output_tokens bigint CHECK (output_tokens IS NULL OR output_tokens >= 0),
    cache_creation_input_tokens bigint CHECK (
        cache_creation_input_tokens IS NULL OR cache_creation_input_tokens >= 0
    ),
    cache_read_input_tokens bigint CHECK (
        cache_read_input_tokens IS NULL OR cache_read_input_tokens >= 0
    ),
    usage_source text NOT NULL CHECK (usage_source IN ('provider', 'partial', 'missing')),
    created_at timestamptz NOT NULL,
    upstream_started_at timestamptz,
    first_byte_at timestamptz,
    ended_at timestamptz,
    ttft_ms bigint CHECK (ttft_ms IS NULL OR ttft_ms >= 0),
    duration_ms bigint CHECK (duration_ms IS NULL OR duration_ms >= 0)
);

CREATE INDEX message_calls_user_created_idx
    ON message_calls (user_id, created_at DESC, id DESC);
CREATE INDEX message_calls_request_idx ON message_calls (request_id);
CREATE INDEX message_calls_credential_created_idx
    ON message_calls (credential_id, created_at DESC)
    WHERE credential_id IS NOT NULL;

CREATE TABLE quota_adjustments (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    user_id uuid NOT NULL REFERENCES users(id),
    operation_id uuid NOT NULL,
    actor_user_id uuid NOT NULL REFERENCES users(id),
    delta_tokens bigint NOT NULL CHECK (delta_tokens <> 0),
    request_id text NOT NULL CHECK (btrim(request_id) <> ''),
    created_at timestamptz NOT NULL,
    UNIQUE (user_id, operation_id)
);

CREATE TABLE token_ledger (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    user_id uuid NOT NULL REFERENCES users(id),
    message_call_id uuid REFERENCES message_calls(id),
    quota_adjustment_id uuid REFERENCES quota_adjustments(id),
    kind text NOT NULL CHECK (kind IN ('reservation', 'settlement', 'release', 'adjustment')),
    balance_delta bigint NOT NULL,
    reserved_delta bigint NOT NULL,
    balance_after bigint NOT NULL,
    reserved_after bigint NOT NULL CHECK (reserved_after >= 0),
    created_at timestamptz NOT NULL,
    CHECK (
        (message_call_id IS NULL) <> (quota_adjustment_id IS NULL)
        OR (message_call_id IS NOT NULL AND quota_adjustment_id IS NULL)
    ),
    UNIQUE (message_call_id, kind),
    UNIQUE (quota_adjustment_id, kind)
);

CREATE INDEX token_ledger_user_created_idx
    ON token_ledger (user_id, created_at DESC, id DESC);
