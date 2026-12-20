-- Generate time-ordered UUID primary keys on both new and upgraded databases.
-- Keep this as a separate migration so databases that already applied the
-- identity migration do not fail SQLx's applied-migration checksum validation.
ALTER TABLE tenants ALTER COLUMN id SET DEFAULT uuidv7();
ALTER TABLE users ALTER COLUMN id SET DEFAULT uuidv7();
ALTER TABLE "groups" ALTER COLUMN id SET DEFAULT uuidv7();
ALTER TABLE sessions ALTER COLUMN id SET DEFAULT uuidv7();
ALTER TABLE audit_events ALTER COLUMN id SET DEFAULT uuidv7();
