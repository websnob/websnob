-- migrate:up
CREATE TABLE items (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name VARCHAR(50) NOT NULL,
    valid_since TIMESTAMP WITH TIME ZONE NOT NULL,
    valid_until TIMESTAMP WITH TIME ZONE NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    CONSTRAINT items_name_unique UNIQUE (name),
    CONSTRAINT items_name_length CHECK (char_length(name) >= 1),
    CONSTRAINT valid_until_gte_valid_since CHECK (valid_until >= valid_since)
);

-- migrate:down
DROP TABLE items;
