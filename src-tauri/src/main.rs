// Prevents an extra console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Started as the window's mount helper (wbx-u4v): answer its questions
    // and nothing else. Before anything is printed, opened or re-executed.
    wreckordbox_bounded::helper::serve_if_asked();
    rbxport_lib::appimage_wayland::reexec_with_host_wayland_if_needed();
    rbxport_lib::run();
}
