-- Replace the cumulative token balance with CNY/USD balances denominated in
-- micro units (10^-6 of the currency major unit). Token balances have not been
-- released, so the old token tables are dropped instead of migrated or kept as
-- an archive. Model pricing is required and stored on the logical model; each
-- message call freezes the currency and unit prices it was reserved under.

ALTER TABLE model_assets
    ADD COLUMN pricing_currency text NOT NULL CHECK (pricing_currency IN ('CNY', 'USD')),
    ADD COLUMN price_input_micros bigint NOT NULL CHECK (price_input_micros >= 0),
    ADD COLUMN price_output_micros bigint NOT NULL CHECK (price_output_micros > 0),
    ADD COLUMN price_cache_creation_input_micros bigint NOT NULL CHECK (
        price_cache_creation_input_micros >= 0
    ),
    ADD COLUMN price_cache_read_input_micros bigint NOT NULL CHECK (
        price_cache_read_input_micros >= 0
    );

CREATE TABLE money_accounts (
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    currency text NOT NULL CHECK (currency IN ('CNY', 'USD')),
    balance_micros bigint NOT NULL DEFAULT 0,
    reserved_micros bigint NOT NULL DEFAULT 0 CHECK (reserved_micros >= 0),
    updated_at timestamptz NOT NULL,
    PRIMARY KEY (user_id, currency)
);

INSERT INTO money_accounts (user_id, currency, updated_at)
SELECT users.id, currency.currency, now()
FROM users
CROSS JOIN (VALUES ('CNY'), ('USD')) AS currency(currency);

CREATE TABLE balance_adjustments (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    user_id uuid NOT NULL REFERENCES users(id),
    currency text NOT NULL CHECK (currency IN ('CNY', 'USD')),
    operation_id uuid NOT NULL,
    actor_user_id uuid NOT NULL REFERENCES users(id),
    delta_micros bigint NOT NULL CHECK (delta_micros <> 0),
    request_id text NOT NULL CHECK (btrim(request_id) <> ''),
    created_at timestamptz NOT NULL,
    UNIQUE (user_id, operation_id)
);

ALTER TABLE message_calls RENAME COLUMN reserved_tokens TO max_tokens;

ALTER TABLE message_calls
    ADD COLUMN currency text NOT NULL CHECK (currency IN ('CNY', 'USD')),
    ADD COLUMN price_input_micros bigint NOT NULL CHECK (price_input_micros >= 0),
    ADD COLUMN price_output_micros bigint NOT NULL CHECK (price_output_micros > 0),
    ADD COLUMN price_cache_creation_input_micros bigint NOT NULL CHECK (
        price_cache_creation_input_micros >= 0
    ),
    ADD COLUMN price_cache_read_input_micros bigint NOT NULL CHECK (
        price_cache_read_input_micros >= 0
    ),
    ADD COLUMN reserved_micros bigint NOT NULL CHECK (reserved_micros > 0),
    ADD COLUMN charged_micros bigint CHECK (charged_micros IS NULL OR charged_micros >= 0),
    ADD COLUMN charge_basis text CHECK (
        charge_basis IN ('usage', 'reservation', 'none')
    );

-- Settlement is recorded exactly once: terminal calls carry an amount and its
-- basis, while pending or unknown calls hold only the reservation.
ALTER TABLE message_calls
    ADD CONSTRAINT message_calls_settlement_check CHECK (
        (
            status IN ('pending', 'unknown')
            AND charged_micros IS NULL
            AND charge_basis IS NULL
        )
        OR (
            status IN ('succeeded', 'failed', 'incomplete')
            AND charged_micros IS NOT NULL
            AND charge_basis IS NOT NULL
        )
    );

CREATE TABLE money_ledger (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    user_id uuid NOT NULL REFERENCES users(id),
    currency text NOT NULL CHECK (currency IN ('CNY', 'USD')),
    message_call_id uuid REFERENCES message_calls(id),
    balance_adjustment_id uuid REFERENCES balance_adjustments(id),
    kind text NOT NULL CHECK (kind IN ('reservation', 'settlement', 'release', 'adjustment')),
    balance_delta_micros bigint NOT NULL,
    reserved_delta_micros bigint NOT NULL,
    balance_after_micros bigint NOT NULL,
    reserved_after_micros bigint NOT NULL CHECK (reserved_after_micros >= 0),
    created_at timestamptz NOT NULL,
    CHECK ((message_call_id IS NULL) <> (balance_adjustment_id IS NULL)),
    UNIQUE (message_call_id, kind),
    UNIQUE (balance_adjustment_id, kind)
);

CREATE INDEX money_ledger_user_created_idx
    ON money_ledger (user_id, currency, created_at DESC, id DESC);

DROP TABLE token_ledger;
DROP TABLE quota_adjustments;
DROP TABLE token_accounts;
