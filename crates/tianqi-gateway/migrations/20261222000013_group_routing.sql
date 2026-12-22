-- Group-scoped model routes, API key route-group binding, and Messages route
-- attribution. Existing routes, keys, and call history keep NULL group fields
-- and preserve default-route behavior. Group references intentionally keep
-- default ON DELETE NO ACTION so referenced groups cannot be silently removed
-- or unbound.

ALTER TABLE route_assets
    ADD COLUMN user_group_id uuid NULL REFERENCES "groups"(id),
    ADD COLUMN priority integer NULL,
    ADD CONSTRAINT route_assets_scope_check CHECK (
        (user_group_id IS NULL AND priority IS NULL)
        OR (
            user_group_id IS NOT NULL
            AND priority IS NOT NULL
            AND priority BETWEEN 1 AND 10000
        )
    );

CREATE INDEX route_assets_model_group_idx
    ON route_assets (model_asset_id, user_group_id);
CREATE INDEX route_assets_model_priority_idx
    ON route_assets (model_asset_id, priority);

ALTER TABLE user_api_keys
    ADD COLUMN route_group_id uuid NULL REFERENCES "groups"(id);

CREATE INDEX user_api_keys_route_group_idx
    ON user_api_keys (route_group_id)
    WHERE route_group_id IS NOT NULL;

ALTER TABLE message_calls
    ADD COLUMN matched_group_id uuid NULL REFERENCES "groups"(id),
    ADD COLUMN route_selection text NULL CHECK (
        route_selection IN ('api_key_group', 'group_priority', 'default')
    ),
    ADD COLUMN route_priority integer NULL CHECK (
        route_priority BETWEEN 1 AND 10000
    );
