-- Issue #7: versioned model, provider, and route assets.
-- Requires the identity migration's tenants and users tables and PostgreSQL 18+.

CREATE TABLE assets (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    tenant_id uuid NOT NULL REFERENCES tenants(id),
    kind text NOT NULL CHECK (kind IN ('model', 'provider', 'route')),
    name text NOT NULL CHECK (btrim(name) <> ''),
    disabled_at timestamptz,
    current_version bigint CHECK (current_version IS NULL OR current_version > 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT assets_tenant_kind_name_key UNIQUE (tenant_id, kind, name)
);

CREATE TABLE asset_versions (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    asset_id uuid NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    version bigint NOT NULL CHECK (version > 0),
    state text NOT NULL CHECK (state IN ('draft', 'in_review', 'approved', 'published')),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    submitted_by uuid REFERENCES users(id),
    submitted_at timestamptz,
    reviewed_by uuid REFERENCES users(id),
    reviewed_at timestamptz,
    published_by uuid REFERENCES users(id),
    published_at timestamptz,
    CONSTRAINT asset_versions_asset_version_key UNIQUE (asset_id, version)
);

-- A nullable current_version still has to identify a version of the same asset.
ALTER TABLE assets
    ADD CONSTRAINT assets_current_version_fk
    FOREIGN KEY (id, current_version)
    REFERENCES asset_versions(asset_id, version);

-- Draft, in-review, and approved are all open versions; publishing keeps the
-- same row, so the normal review and rejection transitions do not conflict.
CREATE UNIQUE INDEX asset_versions_one_open_per_asset_idx
    ON asset_versions (asset_id)
    WHERE state IN ('draft', 'in_review', 'approved');

CREATE TABLE model_asset_versions (
    asset_id uuid NOT NULL,
    version bigint NOT NULL,
    text_chat boolean NOT NULL DEFAULT true CHECK (text_chat),
    max_context_tokens bigint NOT NULL CHECK (max_context_tokens > 0),
    max_request_bytes bigint NOT NULL CHECK (
        max_request_bytes > 0 AND max_request_bytes <= 4194304
    ),
    PRIMARY KEY (asset_id, version),
    FOREIGN KEY (asset_id, version)
        REFERENCES asset_versions(asset_id, version) ON DELETE CASCADE
);

CREATE TABLE provider_asset_versions (
    asset_id uuid NOT NULL,
    version bigint NOT NULL,
    protocol text NOT NULL CHECK (
        protocol IN ('anthropic_messages', 'openai_compatible')
    ),
    base_url text NOT NULL CHECK (btrim(base_url) <> ''),
    -- Opaque reference only. Secret material must never be stored in this table.
    credential_ref text NOT NULL CHECK (btrim(credential_ref) <> ''),
    PRIMARY KEY (asset_id, version),
    FOREIGN KEY (asset_id, version)
        REFERENCES asset_versions(asset_id, version) ON DELETE CASCADE
);

CREATE TABLE route_asset_versions (
    asset_id uuid NOT NULL,
    version bigint NOT NULL,
    model_asset_id uuid NOT NULL REFERENCES assets(id),
    PRIMARY KEY (asset_id, version),
    FOREIGN KEY (asset_id, version)
        REFERENCES asset_versions(asset_id, version) ON DELETE CASCADE
);

CREATE TABLE route_asset_candidates (
    asset_id uuid NOT NULL,
    version bigint NOT NULL,
    provider_asset_id uuid NOT NULL REFERENCES assets(id),
    position integer NOT NULL CHECK (position >= 0),
    weight integer NOT NULL CHECK (weight > 0),
    PRIMARY KEY (asset_id, version, provider_asset_id),
    CONSTRAINT route_asset_candidates_version_position_key
        UNIQUE (asset_id, version, position),
    FOREIGN KEY (asset_id, version)
        REFERENCES route_asset_versions(asset_id, version) ON DELETE CASCADE
);

CREATE TABLE asset_release_state (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    version bigint NOT NULL DEFAULT 0 CHECK (version >= 0)
);

INSERT INTO asset_release_state (version) VALUES (0);

CREATE TABLE asset_release_history (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    release_version bigint NOT NULL UNIQUE CHECK (release_version > 0),
    asset_id uuid NOT NULL,
    asset_version bigint NOT NULL CHECK (asset_version > 0),
    event_type text NOT NULL CHECK (btrim(event_type) <> ''),
    actor_user_id uuid REFERENCES users(id),
    request_id text NOT NULL CHECK (btrim(request_id) <> ''),
    -- Structured before/after data; callers must redact credential material.
    diff jsonb NOT NULL CHECK (jsonb_typeof(diff) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (asset_id, asset_version)
        REFERENCES asset_versions(asset_id, version)
);

-- Asset listing, current/published version loading, and route reverse lookups.
CREATE INDEX assets_tenant_kind_disabled_idx
    ON assets (tenant_id, kind, disabled_at, id);
CREATE INDEX asset_versions_state_asset_version_idx
    ON asset_versions (state, asset_id, version DESC);
CREATE INDEX route_asset_versions_model_asset_idx
    ON route_asset_versions (model_asset_id, asset_id, version);
CREATE INDEX route_asset_candidates_provider_asset_idx
    ON route_asset_candidates (provider_asset_id, asset_id, version);

-- Release history supports global, per-asset, and per-actor audit queries.
CREATE INDEX asset_release_history_created_idx
    ON asset_release_history (created_at DESC, id DESC);
CREATE INDEX asset_release_history_asset_created_idx
    ON asset_release_history (asset_id, created_at DESC, id DESC);
CREATE INDEX asset_release_history_asset_version_idx
    ON asset_release_history (asset_id, asset_version);
CREATE INDEX asset_release_history_actor_created_idx
    ON asset_release_history (actor_user_id, created_at DESC, id DESC);

-- Once published, every column of the version row is immutable. Updates that
-- move an open version through review, approval, rejection, or publication do
-- not have a published OLD row and therefore remain permitted.
CREATE FUNCTION prevent_published_asset_version_change()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF OLD.state = 'published' THEN
        RAISE EXCEPTION 'published asset version %.% is immutable', OLD.asset_id, OLD.version
            USING ERRCODE = '55000';
    END IF;

    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER asset_versions_published_immutable
BEFORE UPDATE OR DELETE ON asset_versions
FOR EACH ROW EXECUTE FUNCTION prevent_published_asset_version_change();

-- Detail rows and route candidates are immutable as soon as their parent
-- version is published. This also prevents adding new details after publication.
CREATE FUNCTION prevent_published_asset_detail_change()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF TG_OP IN ('UPDATE', 'DELETE') AND EXISTS (
        SELECT 1
        FROM asset_versions
        WHERE asset_id = OLD.asset_id
          AND version = OLD.version
          AND state = 'published'
    ) THEN
        RAISE EXCEPTION 'details for published asset version %.% are immutable',
            OLD.asset_id, OLD.version
            USING ERRCODE = '55000';
    END IF;

    IF TG_OP IN ('INSERT', 'UPDATE') AND EXISTS (
        SELECT 1
        FROM asset_versions
        WHERE asset_id = NEW.asset_id
          AND version = NEW.version
          AND state = 'published'
    ) THEN
        RAISE EXCEPTION 'details for published asset version %.% are immutable',
            NEW.asset_id, NEW.version
            USING ERRCODE = '55000';
    END IF;

    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER model_asset_versions_published_immutable
BEFORE INSERT OR UPDATE OR DELETE ON model_asset_versions
FOR EACH ROW EXECUTE FUNCTION prevent_published_asset_detail_change();

CREATE TRIGGER provider_asset_versions_published_immutable
BEFORE INSERT OR UPDATE OR DELETE ON provider_asset_versions
FOR EACH ROW EXECUTE FUNCTION prevent_published_asset_detail_change();

CREATE TRIGGER route_asset_versions_published_immutable
BEFORE INSERT OR UPDATE OR DELETE ON route_asset_versions
FOR EACH ROW EXECUTE FUNCTION prevent_published_asset_detail_change();

CREATE TRIGGER route_asset_candidates_published_immutable
BEFORE INSERT OR UPDATE OR DELETE ON route_asset_candidates
FOR EACH ROW EXECUTE FUNCTION prevent_published_asset_detail_change();
