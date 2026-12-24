use rusqlite::Connection;

pub const CURRENT_SCHEMA_VERSION: i64 = 9;

pub(crate) fn migrate_v8(
    connection: &Connection,
    copy_metadata: impl FnOnce(&Connection) -> rusqlite::Result<()>,
    validate: impl FnOnce(&Connection) -> rusqlite::Result<()>,
) -> rusqlite::Result<bool> {
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version != 8 {
        return Ok(false);
    }
    transaction(connection, |connection| {
        rename_store_metadata_v8(connection)?;
        create_store_metadata_v9(connection)?;
        copy_metadata(connection)?;
        drop_store_metadata_v8(connection)?;
        create_started_facets(connection)?;
        connection.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)?;
        validate(connection)
    })?;
    Ok(true)
}

pub(crate) fn create_store_metadata_v9(connection: &Connection) -> Result<(), rusqlite::Error> {
    connection.execute_batch(
        "CREATE TABLE store_metadata (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            schema_version INTEGER NOT NULL CHECK (schema_version = 9),
            installation_id TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL CHECK (created_at_ms >= 0),
            next_global_sequence INTEGER NOT NULL CHECK (next_global_sequence >= 1),
            health TEXT NOT NULL CHECK (health = 'ok')
        );",
    )
}

fn rename_store_metadata_v8(connection: &Connection) -> Result<(), rusqlite::Error> {
    connection.execute_batch("ALTER TABLE store_metadata RENAME TO store_metadata_v8;")
}

fn drop_store_metadata_v8(connection: &Connection) -> Result<(), rusqlite::Error> {
    connection.execute_batch("DROP TABLE store_metadata_v8;")
}

pub(crate) fn create_started_facets(connection: &Connection) -> Result<(), rusqlite::Error> {
    connection.execute_batch(
        "CREATE TABLE started_facets (
            tree_id TEXT NOT NULL,
            root_seq INTEGER NOT NULL DEFAULT 1 CHECK (root_seq = 1),
            path TEXT NOT NULL,
            body TEXT NOT NULL,
            PRIMARY KEY (tree_id, path),
            FOREIGN KEY (tree_id, root_seq) REFERENCES node_events(tree_id, seq) ON DELETE CASCADE
        );",
    )
}

pub(crate) fn transaction(
    connection: &Connection,
    operation: impl FnOnce(&Connection) -> Result<(), rusqlite::Error>,
) -> Result<(), rusqlite::Error> {
    connection.execute_batch("BEGIN IMMEDIATE;")?;
    let result = operation(connection).and_then(|()| connection.execute_batch("COMMIT;"));
    if result.is_err() {
        let _ = connection.execute_batch("ROLLBACK;");
    }
    result
}
