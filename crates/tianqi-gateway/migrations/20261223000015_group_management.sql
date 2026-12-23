-- Local group management: groups are either synchronized from the IdP or
-- maintained locally. Name uniqueness is scoped per (tenant, source) so a
-- local group never collides with an IdP group of the same name during login
-- synchronization. Local memberships are preserved by OIDC sync.

ALTER TABLE "groups"
    ADD COLUMN source text NOT NULL DEFAULT 'idp' CHECK (source IN ('idp', 'local')),
    ADD COLUMN updated_at timestamptz NOT NULL DEFAULT now();

UPDATE "groups" SET updated_at = created_at;

ALTER TABLE "groups"
    DROP CONSTRAINT groups_tenant_id_name_key,
    ADD CONSTRAINT groups_tenant_id_source_name_key UNIQUE (tenant_id, source, name);

-- Support local-group delete reference checks without sequential scans.
CREATE INDEX route_assets_user_group_idx
    ON route_assets (user_group_id)
    WHERE user_group_id IS NOT NULL;
CREATE INDEX message_calls_matched_group_idx
    ON message_calls (matched_group_id)
    WHERE matched_group_id IS NOT NULL;
