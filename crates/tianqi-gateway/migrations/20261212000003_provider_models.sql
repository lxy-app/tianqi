-- Phase 1 provider model catalog and explicit route-to-upstream-model binding.
-- Existing published provider and route rows stay readable; their catalog is empty
-- and their route candidates remain unbound until a new draft is published.

ALTER TABLE provider_asset_versions
    ADD COLUMN display_name text;

CREATE TABLE provider_models (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    provider_asset_id uuid NOT NULL REFERENCES assets(id),
    upstream_model text NOT NULL CHECK (btrim(upstream_model) <> ''),
    created_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT provider_models_provider_upstream_key
        UNIQUE (provider_asset_id, upstream_model),
    CONSTRAINT provider_models_provider_id_key
        UNIQUE (provider_asset_id, id)
);

CREATE TABLE provider_model_versions (
    asset_id uuid NOT NULL,
    version bigint NOT NULL,
    provider_model_id uuid NOT NULL,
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
    PRIMARY KEY (asset_id, version, provider_model_id),
    CONSTRAINT provider_model_versions_position_key
        UNIQUE (asset_id, version, position),
    FOREIGN KEY (asset_id, version)
        REFERENCES provider_asset_versions(asset_id, version) ON DELETE CASCADE,
    FOREIGN KEY (provider_model_id)
        REFERENCES provider_models(id),
    FOREIGN KEY (asset_id, provider_model_id)
        REFERENCES provider_models(provider_asset_id, id)
);

CREATE TABLE provider_model_reasoning_levels (
    asset_id uuid NOT NULL,
    version bigint NOT NULL,
    provider_model_id uuid NOT NULL,
    level text NOT NULL CHECK (level IN ('off', 'low', 'medium', 'high', 'max')),
    api_value text,
    position integer NOT NULL CHECK (position >= 0),
    PRIMARY KEY (asset_id, version, provider_model_id, level),
    CONSTRAINT provider_model_reasoning_position_key
        UNIQUE (asset_id, version, provider_model_id, position),
    FOREIGN KEY (asset_id, version, provider_model_id)
        REFERENCES provider_model_versions(asset_id, version, provider_model_id)
        ON DELETE CASCADE,
    CONSTRAINT provider_model_reasoning_value_check CHECK (
        (level = 'off' AND (api_value IS NULL OR btrim(api_value) <> ''))
        OR (level <> 'off' AND api_value IS NOT NULL AND btrim(api_value) <> '')
    )
);

ALTER TABLE route_asset_candidates
    ADD COLUMN provider_model_id uuid;

ALTER TABLE route_asset_candidates
    ADD CONSTRAINT route_asset_candidates_provider_model_fk
    FOREIGN KEY (provider_asset_id, provider_model_id)
    REFERENCES provider_models(provider_asset_id, id);

CREATE INDEX provider_models_provider_idx
    ON provider_models (provider_asset_id, upstream_model);
CREATE INDEX provider_model_versions_model_idx
    ON provider_model_versions (provider_model_id, asset_id, version);
CREATE INDEX route_asset_candidates_provider_model_idx
    ON route_asset_candidates (provider_model_id)
    WHERE provider_model_id IS NOT NULL;

-- Detail rows are immutable after their provider version is published, using
-- the same invariant as the existing asset detail tables.
CREATE TRIGGER provider_model_versions_published_immutable
BEFORE INSERT OR UPDATE OR DELETE ON provider_model_versions
FOR EACH ROW EXECUTE FUNCTION prevent_published_asset_detail_change();

CREATE TRIGGER provider_model_reasoning_levels_published_immutable
BEFORE INSERT OR UPDATE OR DELETE ON provider_model_reasoning_levels
FOR EACH ROW EXECUTE FUNCTION prevent_published_asset_detail_change();
