CREATE TABLE case_projection_publications (
    case_id TEXT PRIMARY KEY NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    generation INTEGER NOT NULL CHECK (generation > 0),
    input_identity TEXT NOT NULL CHECK (
        length(input_identity) = 64 AND input_identity NOT GLOB '*[^0-9a-f]*'
    ),
    published INTEGER NOT NULL CHECK (published IN (0, 1))
) STRICT;
