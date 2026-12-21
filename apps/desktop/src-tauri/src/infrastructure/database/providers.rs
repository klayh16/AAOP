//! Provider installation repository (TDS §5.4).

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{json_column, to_json};
use crate::domain::entities::{Availability, ProviderInstallation};
use crate::domain::session::Provider;
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};

const COLUMNS: &str = "id, provider, executable_path, version, availability, capabilities_json,
    last_probed_at, created_at, updated_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<ProviderInstallation> {
    Ok(ProviderInstallation {
        id: row.get("id")?,
        provider: row.get("provider")?,
        executable_path: row.get("executable_path")?,
        version: row.get("version")?,
        availability: row.get("availability")?,
        capabilities: json_column(row, "capabilities_json")?,
        last_probed_at: row.get("last_probed_at")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// Inserts or refreshes the installation for (provider, executable path).
pub fn upsert(
    conn: &Connection,
    provider: Provider,
    executable_path: &str,
    version: Option<&str>,
    availability: Availability,
    capabilities: &serde_json::Value,
) -> AppResult<ProviderInstallation> {
    let now = now_utc();
    conn.execute(
        "INSERT INTO provider_installations (id, provider, executable_path, version, availability,
            capabilities_json, last_probed_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?7)
         ON CONFLICT(provider, executable_path) DO UPDATE SET
            version = excluded.version,
            availability = excluded.availability,
            capabilities_json = excluded.capabilities_json,
            last_probed_at = excluded.last_probed_at,
            updated_at = excluded.updated_at",
        params![
            new_id(),
            provider,
            executable_path,
            version,
            availability,
            to_json(capabilities)?,
            now
        ],
    )?;
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM provider_installations WHERE provider = ?1 AND executable_path = ?2"),
        params![provider, executable_path],
        from_row,
    )
    .map_err(Into::into)
}

pub fn get(conn: &Connection, id: &str) -> AppResult<ProviderInstallation> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM provider_installations WHERE id = ?1"),
        [id],
        from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::not_found("provider installation", id))
}

/// Available installations first, then most recently probed.
pub fn list(conn: &Connection) -> AppResult<Vec<ProviderInstallation>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM provider_installations
         ORDER BY availability = 'available' DESC, last_probed_at DESC"
    ))?;
    let rows = stmt.query_map([], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::database::test_support::db;

    #[test]
    fn upsert_refreshes_the_same_row() {
        let conn = db();
        let first = upsert(
            &conn,
            Provider::ClaudeCode,
            "/bin/claude",
            Some("2.1.0"),
            Availability::Available,
            &serde_json::json!({}),
        )
        .expect("insert");
        let second = upsert(
            &conn,
            Provider::ClaudeCode,
            "/bin/claude",
            Some("2.1.353"),
            Availability::Available,
            &serde_json::json!({ "flags": {} }),
        )
        .expect("update");
        assert_eq!(first.id, second.id);
        assert_eq!(second.version.as_deref(), Some("2.1.353"));
        assert_eq!(list(&conn).expect("list").len(), 1);
    }
}
