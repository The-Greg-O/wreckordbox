//! Where this server is working, said before anything else: in the
//! `initialize` instructions and by `read_status`, in the words
//! `wreckordbox status` uses (`wreckordbox_service::whereabouts`).
//!
//! `initialize` starts nothing: it names the Library this server's
//! environment points at and asks a service only when one is already
//! running. `read_status` starts one, as every tool does.

use serde_json::{json, Value};
use wreckordbox_service::whereabouts::{self, Build, Whereabouts};
use wreckordbox_service::{Client, Config, ServiceError};

const GUIDE_HINT: &str = "`read_guide {}`; pass `since` for what changed";

/// Said when the service is a build from before it could say where it is.
const OLD_SERVICE: &str = "Warning: the service that has the Library open is an older build than this \
     MCP server and cannot say which Library it is by name, whether a window hosts it, or its build. \
     Tell the DJ; the window may need restarting on the current build.";

fn ask(client: &mut Client) -> Result<Option<Whereabouts>, ServiceError> {
    match client.call(whereabouts::COMMAND, json!({})) {
        Ok(at) => Ok(Some(at)),
        Err(error) if error.code == wreckordbox_service::codes::UNKNOWN_COMMAND => Ok(None),
        Err(error) => Err(error),
    }
}

/// `read_status`: the service's status, with where it is. `summary` is the
/// text to read first.
pub fn read_status(client: &mut Client) -> Result<Value, ServiceError> {
    let status = client.status()?;
    let at = ask(client)?;
    let build = Build::of_this_program();
    let guide = wreckordbox_guide::version();
    let mut warnings = whereabouts::warnings(at.as_ref(), &build);
    let mut answer = json!({
        "summary": Value::Null,
        "library": status.library,
        "build": build,
        "guide_version": guide,
        "running": status.running,
        "pid": status.pid,
        "version": status.version,
        "protocol": status.protocol,
        "socket": status.socket,
    });
    if let Some(at) = &at {
        answer["summary"] = json!(whereabouts::text_with_guide_hint(at, &build, guide, GUIDE_HINT));
        answer["library"]["name"] = json!(at.library.name);
        answer["library"]["practice_copy"] = json!(at.library.practice_copy);
        answer["service_build"] = json!(at.service);
        answer["hosted_by_window"] = json!(at.hosted_by_window);
        answer["library_protection"] = json!(at.library_protection);
        answer["window_showing_welcome"] = json!(at.window_showing_welcome);
        answer["backup_found"] = json!(at.backup_found);
    } else {
        warnings.push(OLD_SERVICE.to_owned());
        answer["summary"] = json!(format!(
            "Library: {} ({} tracks)\nBuild: {}\nGuide: version {guide}\n{OLD_SERVICE}",
            status.library.path.display(),
            status.library.tracks,
            build.named(),
        ));
    }
    answer["warnings"] = json!(warnings);
    Ok(answer)
}

/// The first lines of the `initialize` instructions: which Library this
/// server's environment points at, and what a service already running for
/// it says. Nothing is started.
pub fn at_start() -> String {
    let build = Build::of_this_program();
    let guide = wreckordbox_guide::version();
    let running = Config::from_env().ok().and_then(|config| {
        let library = wreckordbox_service::locate_library().ok()?;
        let socket = config.socket_path(&library);
        let mut client = Client::connect(&socket).ok()?;
        ask(&mut client).ok().flatten()
    });
    let mut text = if let Some(at) = &running {
        whereabouts::text_with_guide_hint(at, &build, guide, GUIDE_HINT)
    } else {
        not_running(&build, guide)
    };
    text.push_str(
        "\nCall read_status first, and say in your first answer, in one line, which Library and build \
         you are working on.",
    );
    text
}

/// The lines when no service is running for the Library this server's
/// environment points at.
fn not_running(build: &Build, guide: u32) -> String {
    let mut welcome = false;
    let library = match wreckordbox_service::locate_library() {
        Ok(library) => {
            welcome = Config::from_env()
                .is_ok_and(|c| whereabouts::welcome_open(&c.socket_path(&library)));
            let (name, practice_copy) = whereabouts::library_name(&library.master_db);
            format!(
                "Library: {name} at {}{}",
                library.master_db.display(),
                if practice_copy {
                    " (a practice copy: nothing outside the copy is written)"
                } else {
                    ""
                }
            )
        }
        Err(error) => format!("Library: not found ({})", error.message),
    };
    let mut lines = vec![
        library,
        format!("Build: {}", build.named()),
        if welcome {
            format!("{} Library Protection: unknown.", whereabouts::WELCOME)
        } else {
            "Window: no service is running for this Library, so no window is open on it. If the DJ \
         has a window open, it is on another Library: stop and say so."
                .to_owned()
        },
        format!("Guide: version {guide} ({GUIDE_HINT})."),
    ];
    lines.extend(whereabouts::warnings(None, build));
    lines.join("\n")
}
