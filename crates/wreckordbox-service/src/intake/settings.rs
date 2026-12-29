//! The DJ's preparation intent, beside the Tag schema (ADR 0006).
use std::{io::Write, path::Path};

use serde::{Deserialize, Serialize};

use crate::protocol::{codes, ServiceError};

const FILE: &str = "intake.toml";

/// Stable colour IDs; zero restores discovery by the names Clean / Problem.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub done: u8,
    pub problem: u8,
}

impl Settings {
    pub fn validate(&self) -> Result<(), ServiceError> {
        if self.done > 8 || self.problem > 8 {
            return Err(ServiceError::new(
                codes::BAD_REQUEST,
                "Choose a colour from 1 to 8, or 0 to use the default label name.",
            ));
        }
        if self.done != 0 && self.done == self.problem {
            return Err(ServiceError::new(
                codes::BAD_REQUEST,
                "Done and Problem need different colour labels.",
            ));
        }
        Ok(())
    }

    pub fn read(dir: &Path) -> Result<Self, ServiceError> {
        let text = match std::fs::read_to_string(dir.join(FILE)) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(failed(e)),
        };
        let settings: Self = toml::from_str(&text).map_err(failed)?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn write(&self, dir: &Path) -> Result<(), ServiceError> {
        self.validate()?;
        std::fs::create_dir_all(dir).map_err(failed)?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(failed)?;
        file.write_all(toml::to_string_pretty(self).map_err(failed)?.as_bytes())
            .map_err(failed)?;
        file.as_file().sync_all().map_err(failed)?;
        file.persist(dir.join(FILE)).map_err(failed)?;
        Ok(())
    }
}

fn failed(error: impl std::fmt::Display) -> ServiceError {
    ServiceError::new(
        codes::SERVICE_FAILED,
        format!("Intake colour choices could not be read or saved in {FILE}: {error}"),
    )
}
