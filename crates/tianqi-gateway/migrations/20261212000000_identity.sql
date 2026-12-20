CREATE TABLE tenants (
    id uuid PRIMARY KEY,
    slug text NOT NULL UNIQUE,
    created_at timestamptz NOT NULL
);

INSERT INTO tenants (id, slug, created_at)
VALUES ('00000000-0000-0000-0000-000000000001', 'default', NOW());

CREATE TABLE users (
    id uuid PRIMARY KEY,
    tenant_id uuid NOT NULL REFERENCES tenants(id),
    issuer text NOT NULL,
    subject text NOT NULL,
    email text,
    display_name text NOT NULL,
    source text NOT NULL,
    status text NOT NULL CHECK (status IN ('active', 'disabled')),
    last_login_at timestamptz,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    UNIQUE (issuer, subject)
);

CREATE TABLE "groups" (
    id uuid PRIMARY KEY,
    tenant_id uuid NOT NULL REFERENCES tenants(id),
    name text NOT NULL,
    created_at timestamptz NOT NULL,
    UNIQUE (tenant_id, name)
);

CREATE TABLE user_group_memberships (
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    group_id uuid NOT NULL REFERENCES "groups"(id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL,
    PRIMARY KEY (user_id, group_id)
);

CREATE TABLE user_roles (
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role text NOT NULL CHECK (role IN ('platform_admin', 'auditor', 'viewer')),
    created_at timestamptz NOT NULL,
    PRIMARY KEY (user_id, role)
);

CREATE TABLE login_attempts (
    state_hash bytea PRIMARY KEY CHECK (octet_length(state_hash) = 32),
    browser_hash bytea NOT NULL CHECK (octet_length(browser_hash) = 32),
    nonce text NOT NULL,
    pkce_verifier text NOT NULL,
    return_to text NOT NULL,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL
);

CREATE TABLE sessions (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash bytea NOT NULL UNIQUE CHECK (octet_length(token_hash) = 32),
    created_at timestamptz NOT NULL,
    last_seen_at timestamptz NOT NULL,
    idle_expires_at timestamptz NOT NULL,
    absolute_expires_at timestamptz NOT NULL,
    revoked_at timestamptz
);

CREATE TABLE audit_events (
    id uuid PRIMARY KEY,
    event_type text NOT NULL,
    actor_user_id uuid REFERENCES users(id),
    subject_user_id uuid REFERENCES users(id),
    result text NOT NULL,
    request_id text NOT NULL,
    occurred_at timestamptz NOT NULL,
    details jsonb NOT NULL
);

CREATE INDEX users_tenant_status_idx ON users (tenant_id, status);
CREATE INDEX users_email_idx ON users (lower(email));
CREATE INDEX users_display_name_idx ON users (lower(display_name));
CREATE INDEX users_created_id_idx ON users (created_at DESC, id DESC);
CREATE INDEX user_group_memberships_group_user_idx
    ON user_group_memberships (group_id, user_id);
CREATE INDEX user_roles_role_user_idx ON user_roles (role, user_id);
CREATE INDEX login_attempts_expires_at_idx ON login_attempts (expires_at);
CREATE INDEX sessions_user_active_idx ON sessions (user_id) WHERE revoked_at IS NULL;
CREATE INDEX sessions_idle_expires_at_idx ON sessions (idle_expires_at);
CREATE INDEX audit_events_subject_time_idx
    ON audit_events (subject_user_id, occurred_at DESC, id DESC);
CREATE INDEX audit_events_actor_time_idx
    ON audit_events (actor_user_id, occurred_at DESC, id DESC);
CREATE INDEX audit_events_time_idx ON audit_events (occurred_at DESC, id DESC);
