# wreckordbox-service

[Crate index](../README.md) · [ADR 0002](../../docs/adr/0002-library-service-owns-the-library.md)

The Library service: one process owns the Library, and the window and the `wreckordbox` command are its clients. This crate holds both ends, the service and the client, and the protocol between them. It does not depend on the desktop framework and needs no display.

## Start here

Read the crate docs in [`src/lib.rs`](src/lib.rs), then [`src/protocol.rs`](src/protocol.rs) for what goes over the socket. [`tests/it/in_process.rs`](tests/it/in_process.rs) hosts a service in the test's own process; [`../wreckordbox/tests/it/status.rs`](../wreckordbox/tests/it/status.rs) drives the real command against one.

## Code map

| File in `src/` | Responsibility |
| --- | --- |
| [`lib.rs`](src/lib.rs) | `Config`: where the socket goes and how long an idle service lives. Finding the Library. |
| [`protocol.rs`](src/protocol.rs) | Requests, responses, events, error codes, command names. |
| [`library.rs`](src/library.rs) | What the service owns of the Library: an `rbl_library::LibraryCore` (index, generation, the single edit path). Queries and edits. |
| [`server.rs`](src/server.rs) | `Service`: the Library's lock, the open Library, the socket, command dispatch, events. |
| [`client.rs`](src/client.rs) | `Client`: connect, call, subscribe; starting a service on demand. |
| [`stems.rs`](src/stems.rs) | The `stems.*` commands: the service's Sidecar, and the one separation that may be running. |
| [`native_stems.rs`](src/native_stems.rs) | `stems.write`: a track's current Stems written to a Spare stick as Native stems. |
| [`facts.rs`](src/facts.rs) | The `facts.*` and `runs.*` commands: recording Facts in a Run, reading a track's Facts, the declared kinds. |
| [`separation.rs`](src/separation.rs) | The separation engine as a child process, spoken to over its JSON-lines protocol. |

## Contracts and safety

- Transport is a Unix domain socket, one JSON object per line. A request is `{"id", "command", "args"}`; a response is `{"id", "result"}` or `{"id", "error": {"code", "message"}}`; an event, sent only to connections that sent `subscribe`, is `{"event", "data"}`. Error codes are stable; messages are not.
- One service per Library. A service holds a lock on the folder holding `master.db` (the folder opened for reading, `flock`) for its whole life, so a second service for the same Library refuses to start whatever runtime directory or state folder it was given. Taking it writes nothing, so it is the same lock for a Library on a locked Stick, and stays the lock when the Stick is unlocked or locked while a service runs. The kernel releases it when the process ends. Wherever writing is allowed (anywhere but a Stick that is not unlocked) the service also makes and locks `.wreckordbox-service.lock` beside `master.db`, which was the whole lock in earlier builds, and writes its process id and socket in it: an earlier build and this one keep each other out, and a person looking finds who has the Library. For a Library on a Stick that is not unlocked nothing is made on the Stick; the same note is kept in `service-holders/` in the state folder (`library_lock.rs`). A lock file an earlier build left on such a Stick is locked too, through a handle that cannot write; when the state folder is itself on that Stick no note is kept at all. A start waits for a Stick that is busy (a Stick load) no longer than it waits for a stopping service, then answers `service_busy`.
- Reading a Library on a locked Stick writes nothing. SQLite itself would: a `-wal` and a `-shm` file for a database in write-ahead mode, a rollback of a journal left by an unfinished write. So there the database is opened read-only and immutable, for each read anew and never kept (once the DJ unlocks the Stick the next read opens it as ever), and a Library with a journal or a write-ahead log beside it is not opened at all: `stick_protected`, saying that unlocking the Stick lets it recover (`rbl-library`'s `locked_stick_read.rs`).
- The socket is `<runtime dir>/<hash of the master.db path>.sock`. The runtime directory is `$XDG_RUNTIME_DIR/wreckordbox` unless `WRECKORDBOX_RUNTIME_DIR` names another; it is made with mode `0700` and the socket with `0600`.
- A client that finds no service starts one (`Client::connect_or_start`) and waits for it. A service started that way stops after five minutes with no client connected; `WRECKORDBOX_IDLE_EXIT_SECS` changes that.
- The Library is found with `rbl_db::detect`, exactly as the window finds it, so `rbl-db`'s write guards and its `RBXPORT_OPTIONS` test hook apply unchanged.
- Every edit goes through `rbl_library::LibraryCore::edit`, the path the window's edits take, so `rbl-db`'s write guards apply to it and nothing here opens the Library for writing itself. A guard's refusal is the `write_refused` error carrying the guard's own message.
- After every change to the Library, every subscribed connection is sent `{"event": "library_changed", "data": {"kind": "library" | "tag_list", "generation": N}}`: what the window's own change events carry. The service hears of changes from the Library core (`LibraryCore::watch`), so this covers a change the hosting window made itself, and events go out in the order the changes happened. A client that leaves an event unread for two seconds is disconnected.
- The window hosts the service while it is open (`Service::host`): the service runs on the window's own `LibraryCore`, so there is one in-memory Library and one generation, and a client's edit borrows the window's `rbl_library::Host`. Until the window has read the Library, commands answer `library_loading`.
- A window that starts while a service is running by itself asks it to stop (the `stop` command) and takes its place, so the window is the one writer while it is open; its other commands still write in its own process. A service the window hosts answers `stop` with `stop_refused`, and so a second window on the same Library cannot become a writer.
- Before the window makes a copy of the Library (wbx-689) it asks a service running by itself to stop only if idle (`stop` with `{"if_idle": true}`): while a Run is active (or the Runs cannot be read), a separation or a Stick load is under way, or another client is connected, the service answers `service_busy` and nothing stops.
- The process hosting a service calls it with `Service::call`, through the same dispatch as a socket client's command. `Service::events` gives it the changes clients made, which it has not seen; its own changes are not repeated to it. `Service::stopped` is how it learns the service has gone.
- The service owns the Sidecar (`wreckordbox-sidecar`) as it owns the Library, by itself or hosted: `wreckordbox-sidecar/` beside `master.db` unless `WRECKORDBOX_SIDECAR_DIR` names another folder. It is opened by the first `stems.*`, `facts.*` or `runs.*` command. Recording Stems or any other Fact never writes to the Library and sends no `library_changed`; it sends `sidecar_changed`.
- `facts.record` takes one Fact or many and records all of them or none, in a Run it is given or one it makes. A Fact's kind must be declared (built in, or in `kinds.toml` in the Sidecar's folder, read on every command) and its value must be of the kind's type; otherwise `kind_not_declared` or `wrong_value_type`. Facts from different sources about one track and kind stand side by side; `facts.standing` chooses between them without changing their stored history (see [standing Facts](../../docs/reference/standing-facts.md)).
- `stems.separate` runs the separation engine (`WRECKORDBOX_SEPARATION_COMMAND`, else the checkout's `separation-engine/.venv`) on a thread of its own, holding no lock on the Library. The command answers when the separation is done, `stems_progress` events go to subscribed clients meanwhile, a client that leaves stops nothing, a second request for the same track joins the wait, and one for another track answers `separation_busy`. Nothing reaches the Sidecar until the finished Stems are checked and recorded in one step; a service that stops kills the engine and keeps nothing.
- `stems.write` writes a track's Stems to a Stick as Native stems through `wreckordbox-native-stems`. In order, and before anything is written: the track must be in the Library (`track_not_found`), the Stick must be there (`stick_not_found`) and carry the Spare stick marker `.rbxport-disposable` (`not_a_spare_stick`), the track must have Stems made from the audio it has now (`no_current_stems`), and the Stick's exported library must hold an export of it (`track_not_on_stick`). A file name the layout cannot represent is answered with outcome `skipped`, not an error. It is not a Library edit: no edit path, no Library Protection, no `library_changed`. Encoding runs with the Library free, one write at a time.
- Add a command in one place: a name in `protocol::commands` and an arm in `Shared::dispatch`.

## Run focused checks

From the repository root:

```sh
RBXPORT_TEST=1 cargo test -p wreckordbox-service -p wreckordbox
cargo clippy -p wreckordbox-service -p wreckordbox --all-targets -- -D warnings
```
