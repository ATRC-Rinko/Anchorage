//! Versioned project migrations.
//!
//! Migration reads a persisted project document, upgrades it to
//! [`CURRENT_SCHEMA_VERSION`](crate::CURRENT_SCHEMA_VERSION) and validates the
//! result. Documents from a newer schema are rejected instead of guessed at.
//! The original text is never modified; callers decide where to write output.

use std::fmt;

use serde_json::{Value, json};

use crate::project::{CURRENT_SCHEMA_VERSION, Project, ValidationIssue};

/// Error returned while migrating or validating a persisted project.
#[derive(Debug)]
pub enum MigrationError {
    /// The document was not valid JSON or did not match the project schema.
    Parse(serde_json::Error),
    /// The document had no `schema_version` member.
    MissingSchemaVersion,
    /// `schema_version` was present but not an unsigned integer.
    InvalidSchemaVersion,
    /// The document was written by a schema this build does not understand.
    UnsupportedSchemaVersion {
        /// Version found in the document.
        found: u64,
        /// Version supported by this build.
        supported: u32,
    },
    /// The migrated project failed semantic validation.
    Validation(Vec<ValidationIssue>),
}

impl fmt::Display for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(error) => write!(f, "failed to parse project: {error}"),
            Self::MissingSchemaVersion => f.write_str("project is missing `schema_version`"),
            Self::InvalidSchemaVersion => {
                f.write_str("project `schema_version` must be an unsigned integer")
            }
            Self::UnsupportedSchemaVersion { found, supported } => write!(
                f,
                "unsupported schema version {found} (this build supports v{supported})"
            ),
            Self::Validation(issues) => {
                write!(f, "project has {} validation issue(s):", issues.len())?;
                for issue in issues {
                    write!(f, "\n  - {issue}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for MigrationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Parse(error) => Some(error),
            _ => None,
        }
    }
}

/// Parses, migrates and validates a project JSON document.
///
/// A document already at [`CURRENT_SCHEMA_VERSION`] is accepted unchanged
/// (the operation is idempotent). Schema v0 is upgraded to v1 by bumping
/// `schema_version`; v1 only adds fields that have explicit defaults, so no
/// existing value is rewritten or discarded.
///
/// # Errors
///
/// Returns [`MigrationError`] for malformed JSON, missing/invalid/unsupported
/// schema versions, unknown fields and semantic validation failures.
pub fn migrate_project_str(text: &str) -> Result<Project, MigrationError> {
    let mut value: Value = serde_json::from_str(text).map_err(MigrationError::Parse)?;
    migrate_value(&mut value)?;
    let project: Project = serde_json::from_value(value).map_err(MigrationError::Parse)?;
    project.validate().map_err(MigrationError::Validation)?;
    Ok(project)
}

fn migrate_value(value: &mut Value) -> Result<(), MigrationError> {
    let object = value
        .as_object_mut()
        .ok_or(MigrationError::MissingSchemaVersion)?;
    let version = match object.get("schema_version") {
        None => return Err(MigrationError::MissingSchemaVersion),
        Some(version) => version
            .as_u64()
            .ok_or(MigrationError::InvalidSchemaVersion)?,
    };

    match version {
        0 => {
            object.insert("schema_version".to_string(), json!(1));
            Ok(())
        }
        1 => Ok(()),
        found => Err(MigrationError::UnsupportedSchemaVersion {
            found,
            supported: CURRENT_SCHEMA_VERSION,
        }),
    }
}
