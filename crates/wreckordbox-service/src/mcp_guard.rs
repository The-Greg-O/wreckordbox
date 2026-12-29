//! Bind MCP bulk preflights to the Library generation checked under the edit gate.
use std::cell::RefCell;

use serde::Deserialize;

use crate::{protocol::Request, ServiceError};

pub const SNAPSHOT: &str = "mcp.snapshot";

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Guard {
    generation: u32,
    max: Option<usize>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Guard>> = const { RefCell::new(None) };
}

pub(crate) struct Scope(Option<Guard>);

impl Drop for Scope {
    fn drop(&mut self) {
        ACTIVE.with(|active| *active.borrow_mut() = self.0.take());
    }
}

pub(crate) fn enter(request: &mut Request) -> Result<Scope, ServiceError> {
    let guard = request
        .args
        .as_object_mut()
        .and_then(|args| args.remove("_mcp_guard"))
        .map(serde_json::from_value::<Guard>)
        .transpose()
        .map_err(|e| ServiceError::new("bad_request", format!("MCP guard: {e}")))?;
    Ok(Scope(ACTIVE.with(|active| active.replace(guard))))
}

pub(crate) fn check(generation: u32) -> Result<(), ServiceError> {
    ACTIVE.with(|active| {
        if active
            .borrow()
            .as_ref()
            .is_some_and(|guard| guard.generation != generation)
        {
            Err(ServiceError::new(
                "selection_changed",
                "The Library changed after the bulk count; nothing was written. Preview and retry.",
            ))
        } else {
            Ok(())
        }
    })
}

pub(crate) fn ceiling(count: usize) -> Result<(), ServiceError> {
    ACTIVE.with(|active| {
        if active
            .borrow()
            .as_ref()
            .and_then(|guard| guard.max)
            .is_some_and(|max| count > max)
        {
            Err(ServiceError::new(
                "max_exceeded",
                format!("affected_count upper bound={count} exceeds max; nothing was written"),
            ))
        } else {
            Ok(())
        }
    })
}

pub(crate) fn advance(generation: u32) {
    ACTIVE.with(|active| {
        if let Some(guard) = active.borrow_mut().as_mut() {
            guard.generation = generation;
        }
    });
}
