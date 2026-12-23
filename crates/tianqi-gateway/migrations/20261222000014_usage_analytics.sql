-- Indexes for read-only usage analytics. Call rows remain authoritative;
-- these indexes only speed up range scans and never change accounting data.
-- They are intentionally regular indexes because migrations run in the
-- startup transaction, where CREATE INDEX CONCURRENTLY is not permitted.

CREATE INDEX message_calls_created_idx
    ON message_calls (created_at DESC, id DESC);

CREATE INDEX message_calls_model_created_idx
    ON message_calls (logical_model_id, created_at DESC);

-- Unsettled calls are normally a small subset and hold reservations until
-- reconciliation, so a partial index keeps the outstanding-amount query cheap.
CREATE INDEX message_calls_unsettled_idx
    ON message_calls (created_at DESC)
    WHERE status IN ('pending', 'unknown');
