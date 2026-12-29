use crate::core::db::connection::DbConnection;
use crate::core::db::util::{json_to_sql_error, now_timestamp, sql_placeholders};
use crate::core::image::exif::{extract_exif_metadata, ExifMetadata};
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::time::SystemTime;
use tracing::{info, warn};

/// Persisted EXIF metadata and file signature for one image.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ImageExifEntry {
    pub file_path: String,
    pub file_size: i64,
    pub modified_time: i64,
    pub metadata: ExifMetadata,
}

/// Initializes the image EXIF cache table.
pub fn init_exif_table(connection: &Connection) -> Result<(), Box<dyn Error>> {
    match connection.execute(
        "
        CREATE TABLE IF NOT EXISTS image_exif (
            file_path TEXT PRIMARY KEY,
            file_size INTEGER NOT NULL,
            modified_time INTEGER NOT NULL,
            metadata_json TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );
        ",
        [],
    ) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    match connection.execute(
        "CREATE INDEX IF NOT EXISTS idx_image_exif_path ON image_exif(file_path);",
        [],
    ) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    Ok(())
}

/// Returns cached EXIF entries for the requested image paths.
pub fn get_exif_entries(
    connection: &Connection,
    paths: &[String],
) -> Result<Vec<ImageExifEntry>, Box<dyn Error>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }

    let placeholders = sql_placeholders(paths.len());

    let sql = format!(
        "SELECT file_path, file_size, modified_time, metadata_json FROM image_exif WHERE file_path IN ({})",
        placeholders
    );

    let mut statement = match connection.prepare(&sql) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    let rows = match statement.query_map(rusqlite::params_from_iter(paths), |row| {
        let metadata_json: String = match row.get(3) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        let metadata: ExifMetadata =
            match serde_json::from_str(&metadata_json).map_err(json_to_sql_error) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };

        Ok(ImageExifEntry {
            file_path: match row.get(0) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            file_size: match row.get(1) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            modified_time: match row.get(2) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            metadata,
        })
    }) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    let mut results = Vec::new();

    for row in rows {
        results.push(match row {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        });
    }

    Ok(results)
}

/// Inserts or updates cached EXIF entries.
pub fn upsert_exif_entries(
    connection: &mut Connection,
    entries: &[ImageExifEntry],
) -> Result<(), Box<dyn Error>> {
    if entries.is_empty() {
        return Ok(());
    }

    let timestamp = now_timestamp();
    let transaction = match connection.transaction() {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    {
        let mut statement = match transaction.prepare(
            "
            INSERT INTO image_exif (file_path, file_size, modified_time, metadata_json, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(file_path) DO UPDATE SET
                file_size=excluded.file_size,
                modified_time=excluded.modified_time,
                metadata_json=excluded.metadata_json,
                updated_at=excluded.updated_at;
            ",
        ) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };

        for entry in entries {
            let metadata_json = match serde_json::to_string(&entry.metadata) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
            match statement.execute(params![
                entry.file_path,
                entry.file_size,
                entry.modified_time,
                metadata_json,
                timestamp
            ]) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
        }
    }

    match transaction.commit() {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    info!("[exif] persisted entries count={}", entries.len());

    Ok(())
}

/// Builds a borrowed lookup map for EXIF entries by path.
pub fn map_exif_entries_by_path(rows: &[ImageExifEntry]) -> HashMap<&str, &ImageExifEntry> {
    let mut map = HashMap::new();
    for row in rows {
        map.insert(row.file_path.as_str(), row);
    }
    map
}

/// Refreshes EXIF rows by re-reading files whose signatures have changed.
pub fn refresh_exif_entries(
    db: &DbConnection,
    paths: &[String],
) -> Result<Vec<ImageExifEntry>, Box<dyn Error>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }

    let existing_entries = {
        let connection = match db
            .connection
            .lock()
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error.to_string()))
        {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        match get_exif_entries(&connection, paths) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        }
    };

    let existing_entries_map = map_exif_entries_by_path(&existing_entries);

    let mut results = Vec::with_capacity(paths.len());

    let mut pending_upserts = Vec::new();

    for path in paths {
        let Some((modified_time, file_size)) = read_file_signature(path) else {
            continue;
        };

        if let Some(existing_row) = existing_entries_map.get(path.as_str()) {
            if existing_row.modified_time == modified_time && existing_row.file_size == file_size {
                results.push((*existing_row).clone());
                continue;
            }
        }

        match extract_exif_metadata(path) {
            Ok(metadata) => {
                let entry = ImageExifEntry {
                    file_path: path.clone(),
                    file_size,
                    modified_time,
                    metadata,
                };

                pending_upserts.push(entry.clone());
                results.push(entry);
            }
            Err(error) => {
                warn!("[exif] failed to read {}: {}", path, error);
            }
        }
    }

    if !pending_upserts.is_empty() {
        let mut connection = match db
            .connection
            .lock()
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error.to_string()))
        {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
        match upsert_exif_entries(&mut *connection, &pending_upserts) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };
    }

    Ok(results)
}

fn read_file_signature(path: &str) -> Option<(i64, i64)> {
    let metadata = match fs::metadata(path).ok() {
        Some(value) => value,
        None => return None,
    };
    let modified_at = match metadata.modified().ok() {
        Some(value) => value,
        None => return None,
    };

    let modified_time = match modified_at.duration_since(SystemTime::UNIX_EPOCH).ok() {
        Some(value) => value,
        None => return None,
    }
    .as_secs() as i64;

    Some((modified_time, metadata.len() as i64))
}
