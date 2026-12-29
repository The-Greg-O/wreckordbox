//! The catalogue of outside lookup sources wreckordbox knows how to store
//! credentials for. Adding another source is one entry in [`SOURCES`], not
//! new storage, UI or CLI code.

use serde::Serialize;

/// A link shown beside a source in Preferences › Sources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceLink {
    pub label: &'static str,
    pub url: &'static str,
}

/// One credential or configuration field belonging to a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldSpec {
    /// Stable identifier in `sources.json`.
    pub id: &'static str,
    /// Label shown in Preferences › Sources.
    pub label: &'static str,
    /// Short placeholder shown when empty.
    pub hint: &'static str,
    /// Environment variable name passed to the assistant and printed by
    /// `wreckordbox sources env`.
    pub env_var: &'static str,
    /// Whether this field is optional today.
    pub optional: bool,
}

/// One outside metadata lookup service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSpec {
    /// Stable identifier in `sources.json`.
    pub id: &'static str,
    /// Name shown in Preferences › Sources and the CLI.
    pub name: &'static str,
    /// One plain line explaining what this source is for.
    pub summary: &'static str,
    /// Official pages where the DJ gets a key or reads the requirements.
    pub links: &'static [SourceLink],
    /// Fields stored for this source.
    pub fields: &'static [FieldSpec],
}

/// The lookup sources for a first version, from the metadata-sources research
/// report (sections 3 and 4).
pub const SOURCES: &[SourceSpec] = &[
    SourceSpec {
        id: "musicbrainz",
        name: "MusicBrainz",
        summary: "Title, artists, remixers, label, catalogue number, release date, ISRC and cover art. No key is needed; your contact string goes in the User-Agent header.",
        links: &[SourceLink {
            label: "User-Agent and rate-limiting guide",
            url: "https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting",
        }],
        fields: &[FieldSpec {
            id: "contact",
            label: "Contact string (User-Agent)",
            hint: "email address or project URL",
            env_var: "WRECKORDBOX_MUSICBRAINZ_CONTACT",
            optional: false,
        }],
    },
    SourceSpec {
        id: "acoustid",
        name: "AcoustID",
        summary: "Audio fingerprint lookup (with Chromaprint fpcalc) to match recordings to MusicBrainz when a file has no ISRC.",
        links: &[
            SourceLink {
                label: "Register an application",
                url: "https://acoustid.org/new-application",
            },
            SourceLink {
                label: "Web service and user key",
                url: "https://acoustid.org/webservice",
            },
        ],
        fields: &[
            FieldSpec {
                id: "application_key",
                label: "Application key",
                hint: "application key from acoustid.org",
                env_var: "WRECKORDBOX_ACOUSTID_KEY",
                optional: false,
            },
            FieldSpec {
                id: "user_key",
                label: "User key (required from 1 January 2027)",
                hint: "user key from acoustid.org",
                env_var: "WRECKORDBOX_ACOUSTID_USER_KEY",
                optional: true,
            },
        ],
    },
    SourceSpec {
        id: "discogs",
        name: "Discogs",
        summary: "Label, catalogue number, earliest release year and dance sub-genre styles.",
        links: &[SourceLink {
            label: "Developer settings (personal access token)",
            url: "https://www.discogs.com/settings/developers",
        }],
        fields: &[FieldSpec {
            id: "token",
            label: "Personal access token",
            hint: "personal access token from discogs.com",
            env_var: "WRECKORDBOX_DISCOGS_TOKEN",
            optional: false,
        }],
    },
];

/// Looks up a source by its stable id.
#[must_use]
pub fn find_source(id: &str) -> Option<&'static SourceSpec> {
    SOURCES.iter().find(|s| s.id == id)
}

/// Looks up a field within a source by both stable ids.
#[must_use]
pub fn find_field(source_id: &str, field_id: &str) -> Option<&'static FieldSpec> {
    find_source(source_id)?
        .fields
        .iter()
        .find(|f| f.id == field_id)
}

/// Every documented environment variable name across all sources.
pub fn all_env_vars() -> impl Iterator<Item = &'static str> {
    SOURCES
        .iter()
        .flat_map(|source| source.fields.iter().map(|field| field.env_var))
}
