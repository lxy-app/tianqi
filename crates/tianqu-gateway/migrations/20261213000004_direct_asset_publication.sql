-- Remove the manual review states without publishing any existing open version.
-- Published rows are immutable and must not be updated by this migration.

UPDATE asset_versions
SET state = 'draft'
WHERE state IN ('in_review', 'approved');

-- Clear legacy workflow metadata from every open version, including existing
-- drafts and the rows converted above. Published rows are deliberately excluded
-- because asset_versions_published_immutable rejects every update to them.
UPDATE asset_versions
SET submitted_by = NULL,
    submitted_at = NULL,
    reviewed_by = NULL,
    reviewed_at = NULL
WHERE state = 'draft'
  AND (
      submitted_by IS NOT NULL
      OR submitted_at IS NOT NULL
      OR reviewed_by IS NOT NULL
      OR reviewed_at IS NOT NULL
  );

-- The original inline CHECK uses PostgreSQL's default constraint name.
ALTER TABLE asset_versions
    DROP CONSTRAINT asset_versions_state_check;

ALTER TABLE asset_versions
    ADD CONSTRAINT asset_versions_state_check
    CHECK (state IN ('draft', 'published'));

DROP INDEX asset_versions_one_open_per_asset_idx;

CREATE UNIQUE INDEX asset_versions_one_open_per_asset_idx
    ON asset_versions (asset_id)
    WHERE state = 'draft';
