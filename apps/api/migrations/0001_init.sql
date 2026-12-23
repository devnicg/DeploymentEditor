CREATE TABLE users (
    id      uuid PRIMARY KEY,
    subject text NOT NULL UNIQUE,
    name    text NOT NULL,
    prefs   jsonb NOT NULL DEFAULT '{}'::jsonb
);

CREATE TABLE sessions (
    token_hash bytea PRIMARY KEY,
    user_id    uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    csrf       text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    last_seen  timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE login_states (
    state      text PRIMARY KEY,
    nonce      text NOT NULL,
    verifier   text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE projects (
    id             uuid PRIMARY KEY,
    owner_id       uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name           text NOT NULL,
    app_name       text NOT NULL DEFAULT '',
    app_version    text NOT NULL DEFAULT '',
    revision       bigint NOT NULL DEFAULT 1,
    last_generated timestamptz,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX projects_owner ON projects(owner_id, updated_at DESC);

CREATE TABLE history (
    seq        bigserial PRIMARY KEY,
    project_id uuid NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    redo       boolean NOT NULL,
    label      text NOT NULL,
    data       jsonb NOT NULL
);
CREATE INDEX history_project ON history(project_id, redo, seq DESC);

CREATE TABLE uploads (
    id         uuid PRIMARY KEY,
    user_id    uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       text NOT NULL,
    size       bigint NOT NULL,
    received   bigint NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE secrets (
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name    text NOT NULL,
    nonce   bytea NOT NULL,
    data    bytea NOT NULL,
    PRIMARY KEY (user_id, name)
);
