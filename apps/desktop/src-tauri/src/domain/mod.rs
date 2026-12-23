//! Domain model (TDS §5, §6). No I/O here: persistence lives in `infrastructure`.

pub mod approval_rules;
pub mod command_analysis;
pub mod entities;
pub mod plan;
pub mod session;
pub mod task;

use chrono::{SecondsFormat, Utc};
use uuid::Uuid;

/// Declares a string-backed enum whose wire and database form is `snake_case`.
///
/// Generates `ALL`, `as_str`, `FromStr`, `Display` and rusqlite `ToSql`/`FromSql`, so a value
/// that is not a known variant fails loudly instead of being coerced.
macro_rules! str_enum {
    ($(#[$meta:meta])* pub enum $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }
        }

        impl std::str::FromStr for $name {
            type Err = $crate::domain::UnknownVariant;
            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value {
                    $($text => Ok($name::$variant),)+
                    other => Err($crate::domain::UnknownVariant {
                        kind: stringify!($name),
                        value: other.to_owned(),
                    }),
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl rusqlite::types::ToSql for $name {
            fn to_sql(&self, a: rusqlite::types::Assign) -> rusqlite::Result<()> {
                rusqlite::types::ToSql::to_sql(self.as_str(), a)
            }
        }

        impl rusqlite::types::FromSql for $name {
            fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
                value.as_str()?.parse().map_err(|e| rusqlite::types::FromSqlError::Other(Box::new(e)))
            }
        }
    };
}
pub(crate) use str_enum;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind} value: {value:?}")]
pub struct UnknownVariant {
    pub kind: &'static str,
    pub value: String,
}

/// Application-owned IDs are UUIDv7: unique and roughly time-ordered.
pub fn new_id() -> String {
    Uuid::now_v7().to_string()
}

/// AAOP timestamps are UTC RFC 3339 with milliseconds (TDS §8.4), so they sort as text.
pub fn now_utc() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use task::TaskStatus;

    #[test]
    fn str_enum_round_trips_and_rejects_unknown() {
        for status in TaskStatus::ALL {
            assert_eq!(status.as_str().parse::<TaskStatus>(), Ok(*status));
            let json = serde_json::to_string(status).expect("serializes");
            assert_eq!(json, format!("\"{}\"", status.as_str()));
        }
        assert!("done".parse::<TaskStatus>().is_err());
    }

    #[test]
    fn timestamps_are_utc_millis() {
        let ts = now_utc();
        assert!(ts.ends_with('Z'), "{ts}");
        assert_eq!(ts.len(), "2026-12-21T10:00:00.000Z".len());
    }
}
