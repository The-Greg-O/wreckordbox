# Getting started on a Mac

[Documentation](../README.md)

This takes about ten minutes. You need an Apple silicon Mac, your rekordbox
collection on it, and Claude if you want an assistant.

## 1. Install

1. Quit rekordbox.
2. Download the `.dmg` from
   [Releases](https://github.com/The-Greg-O/wreckordbox/releases). If there is
   none for the Mac yet, [build it from source](../development/start-here.md).
3. Open it, drag **wreckordbox** to **Applications**, and open it from there.
   Run from the disk image, the assistant would lose its way to your Library.

## 2. Work on a copy

The first time it opens, wreckordbox finds your rekordbox Library and offers to
copy it. Choose **Make a copy of my Library and start**.

- Your tracks, playlists, cues, grids and tags are all there.
- Your real Library is only read. Your audio files are not copied or changed.
- What you do in the copy does not appear in rekordbox. Try anything.

If it says there is no rekordbox Library, rekordbox has not been used on this
Mac, or it keeps its database on another drive: connect the drive and open
wreckordbox again.

## 3. Look around

| View | What it is for |
| --- | --- |
| **Library** | Your collection and playlists. |
| **Intake** | New tracks to prepare: tags, Energy, cues, grid. The tracks you already had are set aside, so it starts empty. |
| **Review** | Suggestions waiting for your yes or no. |
| **Stick** | Loading playlists onto a USB stick. |

Double-click a track to load it and press Space to play. **Commands** at the top right
finds everything else.

## 4. Ask Claude

Click **Ask Claude** at the top right and choose one:

- **Claude desktop app.** Claude asks whether to use the
  `wreckordbox-assistant` folder: say yes, then press Send on the message that
  is already written.
- **Claude Code.** A terminal opens. Say yes to trusting the folder and to
  using the wreckordbox server.

Allow the wreckordbox tools when Claude asks. Its first answer says what is in
your Library and suggests three jobs. Then use your own words:

- "Which of my tracks have no genre?"
- "Build a one-hour warm-up from my newest playlist, rising slowly in energy."
- "Find tracks I have twice, and tell me which file is better."
- "Suggest an Energy from 1 to 5 for these ten tracks. Don't save it yet."

Claude is told to propose first and wait for your yes. Changes show in the
window as they happen. To take one back, say "undo what you just did".

Your track names and tags go to Claude as part of the conversation. Your audio
files do not.

## 5. When you like it

- **Load a stick.** Use a spare one first. The Stick view shows what would be
  written before it writes. See [Stick load](stick-load.md).
- **Use your real Library.** Preferences › Advanced › Database switches to it, with
  Library Protection on: nothing changes until you turn that off. Make a
  [backup](backups.md) first. Use rekordbox and wreckordbox one at a time.

## If something is wrong

| You see | Do this |
| --- | --- |
| Editing is locked | Quit rekordbox and its menu bar helper, rekordboxAgent. |
| Claude cannot find the wreckordbox tools | Click **Ask Claude** again and say yes to the folder and the server. |
| Claude says the Library is protected | You are in your real Library with Protection on. That is the safe setting; switch to the copy to try things. |
| Tracks have a missing-file mark | The audio is on a drive that is not connected, or it moved. |

More answers are in the [FAQ](faq.md). To report a problem, open an
[issue](https://github.com/The-Greg-O/wreckordbox/issues) and leave out
anything private, such as playlist names.
