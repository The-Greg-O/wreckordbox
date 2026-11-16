# Disks that answer late, or never

The DJ's audio may be on a cloud or network mount (an rclone mount of a
Drive, a share). Such a mount answers slowly when its listing has gone cold
and, with the machine offline, does not answer at all. Every file-system call
on a path under it then waits in the kernel: `stat`, `exists`, `is_file`,
`metadata`, `canonicalize`, `read_dir`, `File::open`, and `statvfs` on the
mount itself. The wait cannot be interrupted. Once the mount has taken the
request, the thread is not released by a kill or by the process exiting
either: a closed window stays behind as a zombie holding its memory.

So the rule: **nothing the app needs may ask such a disk directly.** Not an
async runtime worker, not the main thread (a `#[tauri::command]` that is not
`async` runs there), not a thread something waits for, and not a thread of
the shared blocking pool for a question asked again and again (each ask
would keep another thread).

## Where to ask instead

| Question | Ask through | When the disk does not answer |
| --- | --- | --- |
| Is a Library track's file there (rows, selection, load, the launch scan) | `relocate.rs`: `missing_within`, `track_missing`, `tracks_missing`, `missing_for_load` (one `missing-probe` thread, a budget) | the row is sent unchecked; a load is refused with "not answering" |
| Which disks are mounted, how big | `rbl_devices::disks::Disks` (and `list`, `list_surveyed`, the Explorer's roots, which use it) | the mount is under `Disks::not_answering`, logged as "not answering", never offered; the others are listed |
| Has a Stick arrived or gone | `rbl_devices::MountWatcher`: reads the mount table only, asks no mount | (nothing to wait for) |
| What volume is a path on, is it a Stick, is it unlocked | `wreckordbox_stick_protection` (`classify`, `status`, `identity`, `authorize`) | **the safe answer**: a Stick, protected, no identity; a writer gets `Refused::NotAnswering` |
| Anything else that may never answer | a `wreckordbox_bounded::Lookout`, keyed by `mount_of(path)` | `None`: decide the safe meaning yourself |

`wreckordbox_bounded::Lookout` puts a question on a thread of its own with a
deadline: one question a mount at a time, "not answering" at once while that
question is still out, a ceiling on threads. `wreckordbox_bounded::helper`
goes one step further for the two questions asked in ordinary browsing (a
file's existence, a mount's size): the window starts its own program again as
a helper process that asks them, so the window's thread waits on a pipe. The
window then exits completely when closed, and a silent mount holds only the
helper. A program that does not call `helper::enable` asks in-process.

## Rules for new code

- A path from a track row, or a mount point, is asked about through one of
  the above. Do not add a plain `Path::exists` on such a path to a command.
- "Not answering" is a third answer, not "no" and not "yes". For anything
  that decides whether a write may happen it must be the refusing one.
- A test for it injects a look that never returns (see
  `a_mount_that_never_answers_...` in `wreckordbox-bounded`, `rbl-devices`'
  `disks`, `wreckordbox-stick-protection` and `relocate.rs`) and asserts
  the caller came back within its budget, that later callers come back at
  once, and that only one look was begun.
- Reading or writing the file itself (decoding a track, a tag write, an
  import) still waits on the disk: do it on a thread of its own or the
  blocking pool, hold no lock another command needs while doing it, and
  check first with the probe so a dead disk is refused before the read.

## Known places that still wait on the disk

Listed in bead `wbx-u4v`'s report; the larger ones: opening a Set plan and
the stems status fingerprint read whole audio files under the window's
service lock; an import, a tag reload or an analysis holds the Library's
edit gate while it reads the file; a deck that is already playing a file
from a mount that then dies stays inside its read.
