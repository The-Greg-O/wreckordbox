# The CLI fetches the sound model and runs it; the Library service does neither

*Amends [ADR 0005](0005-the-library-service-stays-offline.md), beside [ADR 0009](0009-cli-fetches-from-named-sources.md).*

A Sound profile is made by an audio model (the audio encoder of LAION-CLAP's music-and-speech checkpoint, exported to ONNX) whose file is about 280 MB. It is not shipped: not in the repository, not in the app, not in a package. The process that measures (the `wreckordbox` CLI, and `wreckordbox-mcp`, which wraps the same measuring) fetches the file on first use from **one address the DJ configures**, into `models/` of wreckordbox's data folder, checks its SHA-256 against the one this build names (or the one configured), and says plainly what it is fetching, how big it is and where from. That same process decodes the audio and runs the model, through ONNX Runtime on the CPU. The Library service only says which tracks need measuring, records the profile it is handed (after checking it and that the file still holds the audio that was fingerprinted), and reads and compares stored profiles. It never loads a model and never uses the network.

There is no default address: where the file is hosted is the DJ's decision. `WRECKORDBOX_SOUND_MODEL_URL` (or `"url"` in `sound-model.json` in the configuration folder) names it, as an `https://` address or a file on this machine; `WRECKORDBOX_SOUND_MODEL` (or `"path"`) names a copy to use as it is, with no fetch. Without either, measuring is refused with a message that says so.

## Considered Options

- **Measure inside the Library service, as Intensity is.** Rejected: the service would either fetch the model (against ADR 0005) or fail until some other process had; and the model runtime, tens of megabytes of native code, would be loaded into the process that owns the Library and the Sidecar.
- **Ship the model with the app.** Rejected: 280 MB in every package and release for a feature not every DJ uses, and nothing private or large belongs in the repository.
- **A Python helper beside the app.** Rejected: an interpreter, PyTorch and a virtual environment to install and keep working on every machine. The exported graph run from Rust gives the same vectors as the PyTorch model (cosine 1.0000 on lossless files in the trial the model was chosen on).
- **Fetch from the model's publisher by default.** Rejected: the publisher hosts PyTorch weights, not this export, and an address built into the app is a decision about hosting made for the DJ.

## Consequences

- `wreckordbox-service` is never built from `wreckordbox-sound-model`, `ort` or any network crate; tests enforce this. It uses `wreckordbox-sound`, which has neither.
- This is the one fetch besides ADR 0009's four sources, it happens only when a measuring is asked for and the model is not on the machine, and only from the configured address.
- A fetched file that does not have the expected SHA-256 is not kept.
- The window cannot measure a Sound profile by itself asking the service; a later ticket that wants a button starts the CLI's measuring, as Stems are separated by a tool outside the service.
- The CLI and `wreckordbox-mcp` link ONNX Runtime. Its prebuilt library is downloaded by the `ort` crate's build script at build time, which a packaging build without network access has to provide for (the crate can instead load a system library).
- A profile records which model made it; profiles by different models or method versions are never compared.
