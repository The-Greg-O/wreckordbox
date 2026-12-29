//! What `wreckordbox status` says first: which Library this command works
//! on and what the window calls it, the build, whether a window hosts the
//! service, Library Protection and the guide's version
//! (`wreckordbox_service::whereabouts`), in the words the MCP server's
//! `read_status` uses.

use serde_json::json;
use wreckordbox_service::whereabouts::{self, Build, Whereabouts};
use wreckordbox_service::{Client, ServiceError, Status};

/// Said when the service is a build from before it could say where it is.
const OLD_SERVICE: &str =
    "Warning: the service that has the Library open is an older build than this \
     command and cannot say which Library it is by name, whether a window hosts it, or its build. \
     Tell the DJ; the window may need restarting on the current build.";

/// Where the service is, `None` when it is a build that cannot say.
fn ask(client: &mut Client) -> Result<Option<Whereabouts>, ServiceError> {
    match client.call(whereabouts::COMMAND, json!({})) {
        Ok(at) => Ok(Some(at)),
        Err(error) if error.code == wreckordbox_service::codes::UNKNOWN_COMMAND => Ok(None),
        Err(error) => Err(error),
    }
}

/// `wreckordbox status`, as text or as JSON: the service's own status with
/// where it is.
pub fn status(client: &mut Client, as_json: bool) -> Result<String, ServiceError> {
    let status = client.status()?;
    let at = ask(client)?;
    let build = Build::of_this_program();
    let guide = wreckordbox_guide::version();
    if as_json {
        let mut answer = json!(status);
        answer["build"] = json!(build);
        answer["guide_version"] = json!(guide);
        let mut warnings = whereabouts::warnings(at.as_ref(), &build);
        match &at {
            Some(at) => {
                answer["library"]["name"] = json!(at.library.name);
                answer["library"]["practice_copy"] = json!(at.library.practice_copy);
                answer["service_build"] = json!(at.service);
                answer["hosted_by_window"] = json!(at.hosted_by_window);
                answer["library_protection"] = json!(at.library_protection);
                answer["window_showing_welcome"] = json!(at.window_showing_welcome);
                answer["backup_found"] = json!(at.backup_found);
            }
            None => warnings.push(OLD_SERVICE.to_owned()),
        }
        answer["warnings"] = json!(warnings);
        return Ok(answer.to_string());
    }
    let first = match &at {
        Some(at) => whereabouts::text(at, &build, guide),
        None => format!(
            "Library: {} ({} tracks)\nBuild: {}\nGuide: version {guide}\n{OLD_SERVICE}",
            status.library.path.display(),
            status.library.tracks,
            build.named(),
        ),
    };
    Ok(format!("{first}\n{}", service_text(&status)))
}

fn service_text(status: &Status) -> String {
    format!(
        "Library service is running (pid {})\nSocket:  {}",
        status.pid,
        status.socket.display(),
    )
}
