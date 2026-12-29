//! Shared integration-test binary. See docs/development/integration-tests.md.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

// Keep the helper at its original path so new top-level tests can still use
// `mod common;`. This binary compiles it once for all of its modules.
#[path = "../common/mod.rs"]
mod common;

mod agent_ergonomics;
mod agent_fit;
mod agent_guide;
mod artwork_fill;
mod audio_check;
mod backup;
mod cold_start_on_locked_stick;
mod cold_start_review;
mod date_added;
mod decisions;
mod dj_facts;
mod dj_facts_review;
mod fact_attachment;
mod fact_producers_hold;
mod facts;
mod fetch;
mod file_tags;
mod first_beat;
mod intake;
mod intake_tags;
mod intensity;
mod large_run_backup;
mod ledger;
mod ledger_failures;
mod library_copy;
mod library_protection;
mod library_reading;
mod lookups;
mod lyrics;
mod mutant_edits;
mod mutants;
mod mutants_follow;
mod mytag_edits;
mod mytag_projection;
mod names;
mod playlist_making;
mod playlist_names;
mod projection;
mod projection_barriers;
mod projection_failures;
mod projection_marks;
mod review;
mod review_label;
mod review_proposals;
mod review_races;
mod review_tags;
mod review_titles;
mod review_view_reads;
mod run_status;
mod service_exit;
mod set_plan_energy;
mod set_plan_guide;
mod set_plan_iterate;
mod set_plans;
mod sound;
mod sources;
mod sidecar_on_stick;
mod sidecar_read_only_on_stick;
mod standing_facts;
mod status;
mod stems_separate;
mod stems_show_read_only;
mod stems_write;
mod stick;
mod stick_library;
mod stick_load;
mod stick_load_kept;
mod stick_load_settings;
mod stick_preview_fingerprints;
mod stick_rebuild;
mod tag_schema;
mod track_filter;
mod tracks_analyze;
mod tracks_apply;
mod tracks_import;
mod tracks_import_review;
mod tracks_import_review_2;
mod tracks_list;
mod tracks_query;
mod tracks_rate;
mod tracks_show;
mod unsigned_mytag_ids;
mod unwind;
mod unwind_library_edits;

mod fault_boundary;
mod ledger_native;
