-- Provider owns exactly one protocol and Base URL. Channels retain their
-- account/plan labels, model mappings and independently encrypted credentials.
-- Do not guess a connection when existing rows cannot be moved unambiguously.

LOCK TABLE provider_assets, channel_assets, channel_models IN ACCESS EXCLUSIVE MODE;

DO $$
BEGIN
    IF EXISTS (
        SELECT 1
        FROM provider_assets provider
        WHERE NOT EXISTS (
            SELECT 1
            FROM channel_assets channel
            WHERE channel.provider_asset_id = provider.asset_id
        )
    ) THEN
        RAISE EXCEPTION
            'provider connection migration requires every provider to have at least one channel';
    END IF;

    IF EXISTS (
        SELECT 1
        FROM channel_assets
        GROUP BY provider_asset_id
        HAVING COUNT(DISTINCT (protocol, base_url)) > 1
    ) THEN
        RAISE EXCEPTION
            'provider connection migration found conflicting channel protocol/base_url values; split or align them before rerunning';
    END IF;
END;
$$;

ALTER TABLE provider_assets
    ADD COLUMN protocol text,
    ADD COLUMN base_url text;

-- The checks above make this exactly one row per Provider. In particular, do
-- not use an arbitrary channel when sibling channels have different targets.
UPDATE provider_assets provider
SET protocol = connection.protocol,
    base_url = connection.base_url
FROM (
    SELECT DISTINCT provider_asset_id, protocol, base_url
    FROM channel_assets
) connection
WHERE connection.provider_asset_id = provider.asset_id;

ALTER TABLE provider_assets
    ALTER COLUMN protocol SET NOT NULL,
    ALTER COLUMN base_url SET NOT NULL,
    ADD CONSTRAINT provider_assets_protocol_check
        CHECK (protocol IN ('anthropic_messages', 'openai_compatible')),
    ADD CONSTRAINT provider_assets_base_url_check
        CHECK (btrim(base_url) <> '');

ALTER TABLE channel_assets
    DROP COLUMN protocol,
    DROP COLUMN base_url;

-- A saved Channel may switch Provider while retaining channel_model_id values.
-- A composite Channel/Provider FK would reject both possible parent/child update
-- orders. Channel membership alone is enough here; the independent
-- (provider_asset_id, provider_model_id) FK still authenticates every rebind.
ALTER TABLE channel_models
    DROP CONSTRAINT channel_models_channel_asset_id_provider_asset_id_fkey;
ALTER TABLE channel_models
    ADD CONSTRAINT channel_models_channel_asset_fkey
    FOREIGN KEY (channel_asset_id)
    REFERENCES channel_assets(asset_id)
    ON DELETE CASCADE;

-- channel_credentials, including origin, nonce, ciphertext and aad_version,
-- intentionally remain byte-for-byte unchanged.
