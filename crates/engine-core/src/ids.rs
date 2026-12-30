//! Typed string identifiers used across the FrameCore data model.
//!
//! Identifiers are intentionally human-readable (for example `frame.heroine_entrance`)
//! and are validated when they are constructed or deserialized.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The reason a string is not a valid FrameCore identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdError {
    /// The identifier was empty.
    Empty,
    /// The identifier contained whitespace or a control character.
    InvalidCharacter,
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("identifier must not be empty"),
            Self::InvalidCharacter => {
                f.write_str("identifier must not contain whitespace or control characters")
            }
        }
    }
}

impl std::error::Error for IdError {}

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// Creates an identifier after checking that it is non-empty and contains no
            /// whitespace or control characters.
            pub fn new(value: impl Into<String>) -> Result<Self, IdError> {
                let value = value.into();
                if value.is_empty() {
                    return Err(IdError::Empty);
                }
                if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    return Err(IdError::InvalidCharacter);
                }
                Ok(Self(value))
            }

            /// Returns the identifier as a string slice.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }

        impl TryFrom<&str> for $name {
            type Error = IdError;

            fn try_from(value: &str) -> Result<Self, Self::Error> {
                Self::new(value)
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

define_id! {
    /// Identifier for a project.
    ProjectId
}

define_id! {
    /// Identifier for an asset library entry.
    AssetId
}

define_id! {
    /// Identifier for a story node.
    StoryNodeId
}

define_id! {
    /// Identifier for a frame inside a frame sequence.
    FrameId
}

define_id! {
    /// Identifier for a track inside a frame.
    TrackId
}

define_id! {
    /// Identifier for a clip (resource binding or event-like presentation item).
    ClipId
}

define_id! {
    /// Identifier for a timeline marker.
    MarkerId
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_and_roundtrips_readable_ids() {
        let id = AssetId::new("asset.bg.classroom").unwrap();
        assert_eq!(id.as_str(), "asset.bg.classroom");

        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, "\"asset.bg.classroom\"");
        assert_eq!(serde_json::from_str::<AssetId>(&json).unwrap(), id);
    }

    #[test]
    fn rejects_empty_and_untidy_ids() {
        assert_eq!(AssetId::new(""), Err(IdError::Empty));
        assert_eq!(
            ClipId::new("clip with space"),
            Err(IdError::InvalidCharacter)
        );
        assert_eq!(FrameId::new("frame\n1"), Err(IdError::InvalidCharacter));
        assert!(serde_json::from_str::<FrameId>("\"frame 1\"").is_err());
    }
}
