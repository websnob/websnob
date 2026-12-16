-- migrate:up
-- Sessions live in an encrypted cookie; signing out moves the user's epoch past every cookie's.
ALTER TABLE users ADD COLUMN session_epoch BIGINT NOT NULL DEFAULT 0;
DROP TABLE sessions;

-- migrate:down
CREATE TABLE sessions (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    authable_id BIGINT NOT NULL,
    authable_type TEXT NOT NULL,
    token TEXT NOT NULL UNIQUE,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now()
);
ALTER TABLE users DROP COLUMN session_epoch;
