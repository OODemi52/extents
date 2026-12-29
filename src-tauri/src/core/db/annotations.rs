use rusqlite::{params, Connection};
use std::error::Error;
use tracing::info;

use crate::core::db::util::{now_timestamp, sql_placeholders};

/// Persisted rating and flag state for one image.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ImageAnnotationEntry {
    pub file_path: String,
    pub rating: i64,
    pub flag: String,
}

/// Batch annotation update entry for one file path.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct AnnotationEntry<T> {
    pub path: String,
    pub value: T,
}

pub type RatingEntry = AnnotationEntry<i64>;
pub type FlagEntry = AnnotationEntry<String>;

/// Initializes the image annotation table.
pub fn init_annotations_table(connection: &Connection) -> Result<(), Box<dyn Error>> {
    match connection.execute(
        "
        CREATE TABLE IF NOT EXISTS image_annotations (
            file_path TEXT PRIMARY KEY,
            rating INTEGER NOT NULL DEFAULT 0,
            flag TEXT NOT NULL DEFAULT 'unflagged',
            updated_at INTEGER NOT NULL
        );
        ",
        [],
    ) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    match connection.execute(
        "CREATE INDEX IF NOT EXISTS idx_image_annotations_path ON image_annotations(file_path);",
        [],
    ) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    Ok(())
}

/// Persists rating values for multiple image paths.
pub fn set_rating_values(
    connection: &mut Connection,
    entries: &[RatingEntry],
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
            INSERT INTO image_annotations (file_path, rating, updated_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(file_path) DO UPDATE SET
                rating=excluded.rating,
                updated_at=excluded.updated_at;
            ",
        ) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };

        for entry in entries {
            let rating_value = entry.value.clamp(0, 5);

            match statement.execute(params![entry.path, rating_value, timestamp]) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
        }
    }

    match transaction.commit() {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    info!("[annotations] persisted ratings count={}", entries.len());

    Ok(())
}

/// Persists one flag value for an image path.
pub fn set_flag_value(
    connection: &Connection,
    path: &str,
    value: &str,
) -> Result<(), Box<dyn Error>> {
    let flag_status_match = match value {
        "picked" | "rejected" | "unflagged" => value,
        _ => "unflagged",
    };

    match connection.execute(
        "
        INSERT INTO image_annotations (file_path, flag, updated_at)
        VALUES (?1, ?2, ?3)
        ON CONFLICT(file_path) DO UPDATE SET
            flag=excluded.flag,
            updated_at=excluded.updated_at;
        ",
        params![path, flag_status_match, now_timestamp()],
    ) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    info!(
        "[annotations] persisted flag path={} flag={}",
        path, flag_status_match
    );

    Ok(())
}

/// Persists flag values for multiple image paths.
pub fn set_flag_values(
    connection: &mut Connection,
    entries: &[FlagEntry],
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
            INSERT INTO image_annotations (file_path, flag, updated_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(file_path) DO UPDATE SET
                flag=excluded.flag,
                updated_at=excluded.updated_at;
            ",
        ) {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        };

        for entry in entries {
            let flag_status_match = match entry.value.as_str() {
                "picked" | "rejected" | "unflagged" => entry.value.as_str(),
                _ => "unflagged",
            };

            match statement.execute(params![entry.path, flag_status_match, timestamp]) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            };
        }
    }

    match transaction.commit() {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    info!("[annotations] persisted flags count={}", entries.len());

    Ok(())
}

/// Returns annotation values for the requested image paths.
pub fn get_annotation_values(
    connection: &Connection,
    paths: &[String],
) -> Result<Vec<ImageAnnotationEntry>, Box<dyn Error>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }

    let mut results = Vec::new();

    let placeholders = sql_placeholders(paths.len());

    let sql = format!(
        "SELECT file_path, rating, flag FROM image_annotations WHERE file_path IN ({})",
        placeholders
    );

    let mut statement = match connection.prepare(&sql) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    let rows = match statement.query_map(rusqlite::params_from_iter(paths), |row| {
        Ok(ImageAnnotationEntry {
            file_path: match row.get(0) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            rating: match row.get(1) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
            flag: match row.get(2) {
                Ok(value) => value,
                Err(error) => return Err(std::convert::From::from(error)),
            },
        })
    }) {
        Ok(value) => value,
        Err(error) => return Err(std::convert::From::from(error)),
    };

    for row in rows {
        results.push(match row {
            Ok(value) => value,
            Err(error) => return Err(std::convert::From::from(error)),
        });
    }

    Ok(results)
}
