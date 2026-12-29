//! The guide tools (`read_guide`, `read_set_planning_guide`): answered by
//! this server from the documents built into it (`wreckordbox_guide`), with
//! no service and no Library. The table of contents by default, one
//! section when asked, the paragraphs matching a search, or what changed
//! since a version; never more than one answer's worth unless `full`.

use serde_json::{Map, Value};
use wreckordbox_guide::{Ask, Document};
use wreckordbox_service::ServiceError;

pub fn read(guide: Document, arguments: &Map<String, Value>) -> Result<Value, ServiceError> {
    let text = |name: &str| {
        arguments
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let count = |name: &str| {
        arguments
            .get(name)
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
    };
    let ask = Ask {
        section: text("section"),
        search: text("search"),
        since: arguments
            .get("since")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok()),
        full: arguments
            .get("full")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        limit: count("limit"),
        offset: count("offset").unwrap_or(0),
    };
    guide
        .answer(&ask)
        .map_err(|why| ServiceError::new(wreckordbox_service::codes::BAD_REQUEST, why))
}
