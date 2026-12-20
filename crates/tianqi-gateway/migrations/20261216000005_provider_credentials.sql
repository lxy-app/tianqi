-- Provider API keys are application-encrypted and stored per Provider.
-- Credential rows are independent from immutable Provider asset versions so
-- rotating a key does not require republishing the asset definition.

CREATE TABLE provider_credentials (
    provider_id uuid PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    -- Encrypted with the server-side master key. The origin is bound into the
    -- AEAD associated data so a Base URL change cannot reuse the old key
    -- silently; only the current Provider origin is allowed to decrypt it.
    origin text NOT NULL CHECK (btrim(origin) <> ''),
    nonce bytea NOT NULL CHECK (octet_length(nonce) = 12),
    ciphertext bytea NOT NULL CHECK (octet_length(ciphertext) > 16),
    updated_by uuid REFERENCES users(id),
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- Replace the old configuration-file reference with per-Provider credentials.
-- Existing Providers start unconfigured and must enter an API key once.
ALTER TABLE provider_asset_versions DROP COLUMN credential_ref;
