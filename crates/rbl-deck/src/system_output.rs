//! The desktop's own outputs on Linux, and sending this app's sound to one
//! of them (DJ, hands-on 2026-11-28).
//!
//! cpal's ALSA host lists ALSA's devices, which on a PipeWire desktop are
//! not what a person chooses between: the choice there is among the sound
//! server's sinks ("MacBook Speakers", "Headphones", an AirPlay speaker),
//! and every ALSA name leads to whichever of them is the desktop's default.
//! So the app could not play anywhere but where the rest of the desktop
//! plays, and checking a track meant interrupting the music.
//!
//! Here the sinks are read from the sound server through its own tool
//! (`pactl`, which PipeWire's and PulseAudio's servers both answer), and
//! the app's streams, opened on the default ALSA device as before, are
//! moved to the chosen sink once they exist. The server remembers a moved
//! stream's sink for as long as the stream lives. Nothing here is asked on
//! the audio callback: the moves run on a thread of their own.
//!
//! A machine without `pactl`, or whose server does not answer, has no
//! sinks here, and the caller falls back to cpal's list.
#![allow(
    clippy::doc_markdown,
    reason = "PipeWire, PulseAudio, AirPlay and MacBook are names, written as words, not code"
)]

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::sink::AudioDevice;

/// Marks an id from this module among the ids cpal gives.
pub(crate) const SINK_PREFIX: &str = "sink:";

/// The sink's server name from an id of ours.
pub(crate) fn sink_of(id: &str) -> Option<&str> {
    id.strip_prefix(SINK_PREFIX).filter(|name| !name.is_empty())
}

fn pactl(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl")
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The sound server's sinks, in its order: empty when it cannot be asked.
pub(crate) fn sinks() -> Vec<AudioDevice> {
    pactl(&["list", "sinks"])
        .map(|text| parse_sinks(&text))
        .unwrap_or_default()
}

/// `pactl list sinks`: a block a sink, with `Name:` and `Description:` lines.
pub(crate) fn parse_sinks(text: &str) -> Vec<AudioDevice> {
    let mut found = Vec::new();
    let mut name: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("Sink #") {
            name = None;
        } else if let Some(value) = line.strip_prefix("Name: ") {
            name = Some(value.trim().to_owned());
        } else if let Some(value) = line.strip_prefix("Description: ") {
            if let Some(name) = name.take() {
                found.push(AudioDevice {
                    id: format!("{SINK_PREFIX}{name}"),
                    name: value.trim().to_owned(),
                });
            }
        }
    }
    found
}

/// The sink this app plays on when the DJ has chosen none: the machine's own
/// speakers, so that checking a track does not land on whatever the desktop
/// is playing music through. `None` where there is no such sink; the
/// desktop's default is used then.
pub(crate) fn own_speakers(sinks: &[AudioDevice]) -> Option<&AudioDevice> {
    sinks.iter().find(|sink| {
        let name = sink.name.to_lowercase();
        name.contains("speaker") && !name.contains("airplay") && !name.contains("bluetooth")
    })
}

/// The indexes of this process's playback streams, from `pactl list sink-inputs`.
pub(crate) fn parse_own_inputs(text: &str, pid: u32) -> Vec<String> {
    let wanted = format!("application.process.id = \"{pid}\"");
    let mut found = Vec::new();
    let mut index: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("Sink Input #") {
            index = Some(rest.trim().to_owned());
        } else if line == wanted {
            if let Some(index) = index.take() {
                found.push(index);
            }
        }
    }
    found
}

/// Moves this process's streams to `sink`, waiting a little for a stream
/// that is only now being made. Off the caller's thread; a failure is
/// logged and the sound stays where the desktop put it.
pub(crate) fn send_to(sink: &str) {
    let sink = sink.to_owned();
    let spawned = std::thread::Builder::new()
        .name("rbl-deck-output-route".to_owned())
        .spawn(move || {
            let pid = std::process::id();
            let until = Instant::now() + Duration::from_secs(3);
            loop {
                let inputs = pactl(&["list", "sink-inputs"])
                    .map(|text| parse_own_inputs(&text, pid))
                    .unwrap_or_default();
                if !inputs.is_empty() {
                    for input in inputs {
                        if pactl(&["move-sink-input", &input, &sink]).is_none() {
                            tracing::warn!(
                                sink,
                                input,
                                "the sound could not be sent to that output"
                            );
                        }
                    }
                    return;
                }
                if Instant::now() >= until {
                    tracing::debug!(sink, "no stream of ours appeared to send to that output");
                    return;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "the output could not be chosen");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SINKS: &str = "Sink #63\n\tState: SUSPENDED\n\tName: alsa_output.platform-sound.HiFi__Headphones__sink\n\tDescription: Headphones\n\tDriver: PipeWire\n\nSink #82\n\tState: SUSPENDED\n\tName: audio_effect.j413-convolver\n\tDescription: MacBook Speakers\n\nSink #14279\n\tName: tuxplay\n\tDescription: AirPlay\n";

    #[test]
    fn reads_each_sink_by_its_server_name_and_shows_its_description() {
        let sinks = parse_sinks(SINKS);
        assert_eq!(sinks.len(), 3);
        assert_eq!(
            sinks[1],
            AudioDevice {
                id: "sink:audio_effect.j413-convolver".to_owned(),
                name: "MacBook Speakers".to_owned()
            }
        );
        assert_eq!(sink_of(&sinks[2].id), Some("tuxplay"));
        assert_eq!(sink_of("alsa:default"), None);
    }

    #[test]
    fn the_app_s_own_default_is_the_machine_s_speakers() {
        let sinks = parse_sinks(SINKS);
        assert_eq!(
            own_speakers(&sinks).map(|sink| sink.name.as_str()),
            Some("MacBook Speakers")
        );
        assert!(own_speakers(&sinks[..1]).is_none());
        let airplay = [AudioDevice {
            id: "sink:x".to_owned(),
            name: "AirPlay Speaker".to_owned(),
        }];
        assert!(own_speakers(&airplay).is_none());
    }

    #[test]
    fn finds_only_this_process_s_streams() {
        let text = "Sink Input #83\n\tSink: 4294967295\n\tProperties:\n\t\tnode.name = \"effect_output\"\n\nSink Input #14428\n\tSink: 14279\n\tProperties:\n\t\tapplication.name = \"Chromium\"\n\t\tapplication.process.id = \"8352\"\n\nSink Input #20\n\tProperties:\n\t\tapplication.process.id = \"77\"\n";
        assert_eq!(parse_own_inputs(text, 77), vec!["20".to_owned()]);
        assert_eq!(parse_own_inputs(text, 8352), vec!["14428".to_owned()]);
        assert_eq!(parse_own_inputs(text, 1), Vec::<String>::new());
    }
}
