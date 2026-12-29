//! A paused deck has no ticker: every relative move must wake it, just as seek does.
#![allow(clippy::expect_used, reason = "test assertions on the command source")]
#[test]
fn relative_moves_restart_the_paused_decks_ui_ticker() {
    let source = include_str!("../../src/commands.rs");
    for name in ["deck_move", "deck_move_grid"] {
        let start = source
            .find(&format!("pub async fn {name}"))
            .expect("relative move command");
        let body = source[start..].split("\n///").next().expect("command body");
        assert!(
            body.contains("crate::player::start_ticker(&app)"),
            "{name} leaves the paused UI behind the engine"
        );
    }
}
