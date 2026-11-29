# The CLI fetches from named sources; the Library service stays offline

*Amends [ADR 0005](0005-the-library-service-stays-offline.md).*

ADR 0005 kept all of wreckordbox off the network so agents would do every lookup with their own tools. In practice agents could not call APIs that need the DJ's stored keys without reading those keys into their own context, and agents refused to copy song lyrics from web pages into the DJ's Sidecar. The Library service still never uses the network: only the `wreckordbox` CLI process (and `wreckordbox-mcp`, which wraps the same commands) may reach the network, only for four named sources — LRCLIB, MusicBrainz, Discogs and AcoustID — and only when an agent or the DJ explicitly runs a fetch command (`lookup fetch` or `lyrics fetch`). Metadata fetches return candidates in the shape `lookup check` takes and record nothing; matching the right recording stays with `lookup check`. Lyrics fetches verify artist, title and duration before recording through `lyrics set` in a Run, and never print the lyric text.

## Considered Options

- **Keep every binary offline (ADR 0005 unchanged).** Rejected: agents still cannot reach keyed APIs cleanly and refuse to transcribe lyrics from web pages.
- **Let the Library service make the HTTP calls.** Rejected: the process that owns the Library and Sidecar is safer with zero network dependencies or sockets, and keeping the DJ's API keys out of the service avoids exposing them across the IPC boundary.

## Consequences

- `wreckordbox-service` never depends on `wreckordbox-lookup` or any HTTP/network crate; a test enforces this.
- Supporting a source outside the four named ones (such as Beatport) remains an agent's own web search, handed to `lookup check`.
- Agents fetch lyrics through `lyrics fetch` and work from the stored Sidecar record instead of pasting lyric text into chat, Facts or Run descriptions.
