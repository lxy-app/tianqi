-- Logical models are always text-chat models, so the constant capability flag
-- carries no information. Replace it with an optional display name that
-- management and data-plane catalogs can show next to the logical model ID.
-- Dropping the column also removes its column CHECK constraint.

ALTER TABLE model_assets ADD COLUMN display_name text;
ALTER TABLE model_assets DROP COLUMN text_chat;
