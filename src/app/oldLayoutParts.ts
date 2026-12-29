/**
 * The parts only the old layout draws (its deck faces among them, which
 * `Player` takes from here), as one chunk: see `oldLayout.ts`.
 * Nothing imports this module statically.
 */
export { TrackFilter } from "@/views/browser/TrackFilter";
export { MyTagPanel } from "@/views/browser/MyTagPanel";
export { RightRail } from "@/views/browser/RightRail";
export { DualControls, DualHead, DualZoom } from "@/views/player/DualDeck";
export { MixerStrip } from "@/views/player/MixerStrip";
export { SimplePlayer } from "@/views/player/SimplePlayer";
export { StatusBar } from "@/views/statusbar/StatusBar";
export { SubBrowser } from "@/views/subbrowser/SubBrowser";
export { ConnectedTopBar } from "@/views/topbar/TopBar";
export { TreeView } from "@/views/tree/TreeView";
