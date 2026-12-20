-- Collapse versioned assets into one current definition per asset.
-- Drafts, historical versions, release history, diffs and publication state are
-- removed. Only the current published definition of each asset is migrated;
-- assets without a current version (legacy draft-only assets) are dropped.

CREATE TABLE model_assets (
    asset_id uuid PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    text_chat boolean NOT NULL DEFAULT true CHECK (text_chat),
    max_context_tokens bigint NOT NULL CHECK (max_context_tokens > 0),
    max_request_bytes bigint NOT NULL CHECK (
        max_request_bytes > 0 AND max_request_bytes <= 4194304
    )
);

CREATE TABLE provider_assets (
    asset_id uuid PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    protocol text NOT NULL CHECK (
        protocol IN ('anthropic_messages', 'openai_compatible')
    ),
    base_url text NOT NULL CHECK (btrim(base_url) <> ''),
    display_name text
);

CREATE TABLE route_assets (
    asset_id uuid PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    model_asset_id uuid NOT NULL REFERENCES assets(id)
);

-- Current upstream model catalog for each Provider. Model identities stay in
-- provider_models so route candidates can keep stable provider_model_id values
-- even when a model is temporarily removed from the catalog.
CREATE TABLE provider_catalog (
    provider_asset_id uuid NOT NULL REFERENCES provider_assets(asset_id) ON DELETE CASCADE,
    provider_model_id uuid PRIMARY KEY,
    display_name text,
    max_context_tokens bigint NOT NULL CHECK (max_context_tokens > 0),
    max_output_tokens bigint NOT NULL CHECK (
        max_output_tokens > 0 AND max_output_tokens <= max_context_tokens
    ),
    input_modalities text[] NOT NULL CHECK (
        cardinality(input_modalities) > 0
        AND input_modalities <@ ARRAY['text', 'image']::text[]
    ),
    reasoning_enabled boolean NOT NULL DEFAULT false,
    position integer NOT NULL CHECK (position >= 0),
    UNIQUE (provider_asset_id, provider_model_id),
    UNIQUE (provider_asset_id, position),
    FOREIGN KEY (provider_asset_id, provider_model_id)
        REFERENCES provider_models(provider_asset_id, id)
);

CREATE TABLE provider_catalog_reasoning_levels (
    provider_model_id uuid NOT NULL,
    level text NOT NULL CHECK (level IN ('off', 'low', 'medium', 'high', 'max')),
    api_value text,
    position integer NOT NULL CHECK (position >= 0),
    PRIMARY KEY (provider_model_id, level),
    UNIQUE (provider_model_id, position),
    FOREIGN KEY (provider_model_id)
        REFERENCES provider_catalog(provider_model_id) ON DELETE CASCADE,
    CONSTRAINT provider_catalog_reasoning_value_check CHECK (
        (level = 'off' AND (api_value IS NULL OR btrim(api_value) <> ''))
        OR (level <> 'off' AND api_value IS NOT NULL AND btrim(api_value) <> '')
    )
);

CREATE TABLE route_candidates (
    asset_id uuid NOT NULL REFERENCES route_assets(asset_id) ON DELETE CASCADE,
    provider_asset_id uuid NOT NULL REFERENCES assets(id),
    provider_model_id uuid,
    position integer NOT NULL CHECK (position >= 0),
    weight integer NOT NULL CHECK (weight > 0),
    PRIMARY KEY (asset_id, provider_asset_id),
    CONSTRAINT route_candidates_position_key UNIQUE (asset_id, position),
    CONSTRAINT route_candidates_provider_model_fk
        FOREIGN KEY (provider_asset_id, provider_model_id)
        REFERENCES provider_models(provider_asset_id, id)
);

-- Copy the current published definition of each asset.
INSERT INTO model_assets (asset_id, text_chat, max_context_tokens, max_request_bytes)
SELECT asset.id, model.text_chat, model.max_context_tokens, model.max_request_bytes
FROM assets asset
JOIN model_asset_versions model
  ON model.asset_id = asset.id
 AND model.version = asset.current_version
WHERE asset.kind = 'model';

INSERT INTO provider_assets (asset_id, protocol, base_url, display_name)
SELECT asset.id, provider.protocol, provider.base_url, provider.display_name
FROM assets asset
JOIN provider_asset_versions provider
  ON provider.asset_id = asset.id
 AND provider.version = asset.current_version
WHERE asset.kind = 'provider';

INSERT INTO route_assets (asset_id, model_asset_id)
SELECT asset.id, route.model_asset_id
FROM assets asset
JOIN route_asset_versions route
  ON route.asset_id = asset.id
 AND route.version = asset.current_version
WHERE asset.kind = 'route';

INSERT INTO provider_catalog (
    provider_asset_id, provider_model_id, display_name, max_context_tokens,
    max_output_tokens, input_modalities, reasoning_enabled, position
)
SELECT version.asset_id, version.provider_model_id, version.display_name,
       version.max_context_tokens, version.max_output_tokens,
       version.input_modalities, version.reasoning_enabled, version.position
FROM provider_model_versions version
JOIN assets asset
  ON asset.id = version.asset_id
 AND asset.current_version = version.version
JOIN provider_assets provider ON provider.asset_id = version.asset_id;

INSERT INTO provider_catalog_reasoning_levels (
    provider_model_id, level, api_value, position
)
SELECT level.provider_model_id, level.level, level.api_value, level.position
FROM provider_model_reasoning_levels level
JOIN provider_model_versions version
  ON version.asset_id = level.asset_id
 AND version.version = level.version
 AND version.provider_model_id = level.provider_model_id
JOIN assets asset
  ON asset.id = version.asset_id
 AND asset.current_version = version.version
JOIN provider_assets provider ON provider.asset_id = version.asset_id;

INSERT INTO route_candidates (
    asset_id, provider_asset_id, provider_model_id, position, weight
)
SELECT candidate.asset_id, candidate.provider_asset_id,
       candidate.provider_model_id, candidate.position, candidate.weight
FROM route_asset_candidates candidate
JOIN assets asset
  ON asset.id = candidate.asset_id
 AND asset.current_version = candidate.version
JOIN route_assets route ON route.asset_id = candidate.asset_id;

-- Drop the versioned storage and publication history.
DROP TABLE asset_release_history;
ALTER TABLE assets DROP CONSTRAINT assets_current_version_fk;
ALTER TABLE assets DROP COLUMN current_version;
DROP TABLE provider_model_reasoning_levels;
DROP TABLE provider_model_versions;
DROP TABLE route_asset_candidates;
DROP TABLE route_asset_versions;
DROP TABLE provider_asset_versions;
DROP TABLE model_asset_versions;
DROP TABLE asset_versions;
DROP FUNCTION prevent_published_asset_version_change();
DROP FUNCTION prevent_published_asset_detail_change();

-- Drop legacy draft-only assets that no longer have any definition row.
DELETE FROM provider_models model
WHERE NOT EXISTS (
    SELECT 1 FROM provider_assets provider WHERE provider.asset_id = model.provider_asset_id
);
DELETE FROM assets asset
WHERE NOT EXISTS (SELECT 1 FROM model_assets model WHERE model.asset_id = asset.id)
  AND NOT EXISTS (SELECT 1 FROM provider_assets provider WHERE provider.asset_id = asset.id)
  AND NOT EXISTS (SELECT 1 FROM route_assets route WHERE route.asset_id = asset.id);

-- The remaining counter only drives local snapshot refresh deduplication and
-- status reporting. It is not an asset version or a release history.
ALTER TABLE asset_release_state RENAME TO asset_change_state;
ALTER TABLE asset_change_state RENAME COLUMN version TO revision;

CREATE INDEX provider_catalog_provider_idx
    ON provider_catalog (provider_asset_id, position);
CREATE INDEX route_assets_model_asset_idx
    ON route_assets (model_asset_id);
CREATE INDEX route_candidates_provider_model_idx
    ON route_candidates (provider_asset_id, provider_model_id)
    WHERE provider_model_id IS NOT NULL;
