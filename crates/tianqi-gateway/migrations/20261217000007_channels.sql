-- Split provider connections into channels and allow multiple credentials per
-- channel. Existing providers each become one default channel with the same
-- name, so credentials encrypted under the old provider-name binding can still
-- be opened through their recorded aad_version = 1.

ALTER TABLE assets DROP CONSTRAINT assets_kind_check;
ALTER TABLE assets
    ADD CONSTRAINT assets_kind_check
    CHECK (kind IN ('model', 'provider', 'channel', 'route'));

CREATE TABLE channel_assets (
    asset_id uuid PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    provider_asset_id uuid NOT NULL REFERENCES provider_assets(asset_id),
    protocol text NOT NULL CHECK (
        protocol IN ('anthropic_messages', 'openai_compatible')
    ),
    base_url text NOT NULL CHECK (btrim(base_url) <> ''),
    account_label text,
    plan_label text,
    UNIQUE (asset_id, provider_asset_id)
);

CREATE TABLE channel_models (
    channel_model_id uuid PRIMARY KEY DEFAULT uuidv7(),
    channel_asset_id uuid NOT NULL,
    provider_asset_id uuid NOT NULL,
    provider_model_id uuid NOT NULL,
    upstream_model text NOT NULL CHECK (btrim(upstream_model) <> ''),
    disabled boolean NOT NULL DEFAULT false,
    position integer NOT NULL CHECK (position >= 0),
    UNIQUE (channel_asset_id, channel_model_id),
    UNIQUE (channel_asset_id, provider_model_id),
    UNIQUE (channel_asset_id, upstream_model),
    UNIQUE (channel_asset_id, position),
    FOREIGN KEY (channel_asset_id, provider_asset_id)
        REFERENCES channel_assets(asset_id, provider_asset_id),
    FOREIGN KEY (provider_asset_id, provider_model_id)
        REFERENCES provider_models(provider_asset_id, id)
);

-- A channel may reuse the same provider model with different upstream IDs in
-- different channels, so the uniqueness above stays channel-local.

INSERT INTO assets (tenant_id, kind, name, created_at, updated_at)
SELECT tenant_id, 'channel', name, now(), now()
FROM assets
WHERE kind = 'provider';

INSERT INTO channel_assets (
    asset_id, provider_asset_id, protocol, base_url, account_label, plan_label
)
SELECT channel.id, provider.id, definition.protocol, definition.base_url,
       NULL, NULL
FROM assets channel
JOIN assets provider
  ON provider.tenant_id = channel.tenant_id
 AND provider.kind = 'provider'
 AND provider.name = channel.name
JOIN provider_assets definition ON definition.asset_id = provider.id
WHERE channel.kind = 'channel';

INSERT INTO channel_models (
    channel_asset_id, provider_asset_id, provider_model_id, upstream_model,
    disabled, position
)
SELECT channel.asset_id, channel.provider_asset_id, catalog.provider_model_id,
       model.upstream_model, false, catalog.position
FROM channel_assets channel
JOIN provider_catalog catalog
  ON catalog.provider_asset_id = channel.provider_asset_id
JOIN provider_models model ON model.id = catalog.provider_model_id;

CREATE TABLE route_candidates_v2 (
    asset_id uuid NOT NULL REFERENCES route_assets(asset_id) ON DELETE CASCADE,
    channel_asset_id uuid NOT NULL,
    channel_model_id uuid,
    position integer NOT NULL CHECK (position >= 0),
    weight integer NOT NULL CHECK (weight > 0),
    PRIMARY KEY (asset_id, channel_asset_id),
    UNIQUE (asset_id, position),
    FOREIGN KEY (channel_asset_id, channel_model_id)
        REFERENCES channel_models(channel_asset_id, channel_model_id)
        ON DELETE SET NULL (channel_model_id)
);

INSERT INTO route_candidates_v2 (
    asset_id, channel_asset_id, channel_model_id, position, weight
)
SELECT candidate.asset_id, channel.asset_id, channel_model.channel_model_id,
       candidate.position, candidate.weight
FROM route_candidates candidate
JOIN channel_assets channel
  ON channel.provider_asset_id = candidate.provider_asset_id
LEFT JOIN channel_models channel_model
  ON channel_model.channel_asset_id = channel.asset_id
 AND channel_model.provider_model_id = candidate.provider_model_id
;

DROP TABLE route_candidates;
ALTER TABLE route_candidates_v2 RENAME TO route_candidates;

CREATE TABLE channel_credentials (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    channel_asset_id uuid NOT NULL REFERENCES channel_assets(asset_id) ON DELETE CASCADE,
    label text NOT NULL CHECK (btrim(label) <> ''),
    origin text NOT NULL CHECK (btrim(origin) <> ''),
    nonce bytea NOT NULL CHECK (octet_length(nonce) = 12),
    ciphertext bytea NOT NULL CHECK (octet_length(ciphertext) > 16),
    -- 1 is the legacy binding (channel/provider name + origin). New credentials
    -- use 2, which also binds the stable credential label.
    aad_version smallint NOT NULL DEFAULT 2 CHECK (aad_version IN (1, 2)),
    disabled_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    updated_by uuid REFERENCES users(id),
    UNIQUE (channel_asset_id, label)
);

INSERT INTO channel_credentials (
    channel_asset_id, label, origin, nonce, ciphertext, aad_version,
    created_at, updated_at, updated_by
)
SELECT channel.asset_id, 'default', credential.origin, credential.nonce,
       credential.ciphertext, 1, credential.updated_at,
       credential.updated_at, credential.updated_by
FROM provider_credentials credential
JOIN channel_assets channel
  ON channel.provider_asset_id = credential.provider_id;

DROP TABLE provider_credentials;

ALTER TABLE provider_assets
    DROP COLUMN protocol,
    DROP COLUMN base_url;

CREATE INDEX channel_assets_provider_idx
    ON channel_assets (provider_asset_id);
CREATE INDEX channel_models_provider_model_idx
    ON channel_models (provider_asset_id, provider_model_id);
CREATE INDEX channel_credentials_channel_idx
    ON channel_credentials (channel_asset_id, disabled_at, created_at);
CREATE INDEX route_candidates_channel_model_idx
    ON route_candidates (channel_asset_id, channel_model_id)
    WHERE channel_model_id IS NOT NULL;
