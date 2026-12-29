//! Environment-independent service integration tests in one binary.
//! Process-isolation exceptions are documented in docs/development/integration-tests.md.

mod decisions;
mod in_process;
mod intake;
mod ledger_entry_reorder;
mod lock_fails_closed;
mod lock_on_locked_stick;
mod one_edit_gate;
mod release_for_copy;
mod stop_closes_sidecar;
mod tag_panel;
