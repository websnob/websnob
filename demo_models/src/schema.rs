// @generated automatically by Diesel CLI.

diesel::table! {
    use diesel::sql_types::*;

    items (id) {
        id -> Int8,
        #[max_length = 50]
        name -> Varchar,
        valid_since -> Timestamptz,
        valid_until -> Timestamptz,
        created_at -> Timestamptz,
    }
}

diesel::table! {
    use diesel::sql_types::*;

    schema_migrations (version) {
        version -> Varchar,
    }
}

diesel::table! {
    use diesel::sql_types::*;

    sessions (id) {
        id -> Int8,
        authable_id -> Int8,
        authable_type -> Text,
        token -> Text,
        created_at -> Timestamptz,
    }
}

diesel::table! {
    use diesel::sql_types::*;

    users (id) {
        id -> Int8,
        username -> Text,
        password_hash -> Text,
        created_at -> Timestamptz,
    }
}

diesel::allow_tables_to_appear_in_same_query!(items, schema_migrations, sessions, users,);
