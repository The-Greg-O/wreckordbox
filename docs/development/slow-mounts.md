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
| Is a Library track's file there (rows, selection, load, reveal, preview, the launch scan) | `relocate.rs`: `missing_within`, `track_missing`, `tracks_missing`, `missing_for_load` (one look a mount, a budget) | the row is sent unchecked and its follow-up names it `unanswered`; a load is refused with "not answering"; tracks on every other mount are answered for |
| When was a track's file created (the File Created column and sort) | `rbl_index::file_time::created_within`, `Library::file_created_of` | unknown (a blank cell), for that mount's files only |
| Which disks are mounted, how big | `rbl_devices::disks::Disks` (and `list`, `list_with_silent`, `list_surveyed`, the Explorer's roots, which use it) | the mount is under `Disks::not_answering`, logged as "not answering"; a Stick among them is still listed, marked `not_answering`, by `list_with_silent` and `list_surveyed`; the others are listed |
| Has a Stick arrived or gone | `rbl_devices::MountWatcher`: reads the mount table only, asks no mount | (nothing to wait for) |
| What volume is a path on, is it a Stick, is it unlocked | `wreckordbox_stick_protection` (`classify`, `status`, `identity`, `authorize`) | **the safe answer**: a Stick, protected, no identity; a writer gets `Refused::NotAnswering`; `unlock`, `lock` and `root_of` are errors |
| Anything else that may never answer | a `wreckordbox_bounded::Lookout`, keyed by the path's mount (`Mounts::key`), or `wreckordbox_bounded::each` for many paths | `None`: decide the safe meaning yourself |

`wreckordbox_bounded::Lookout` puts a question on a thread of its own with a
deadline: one question a mount at a time, "not answering" at once while that
question is still out, a ceiling on threads. `wreckordbox_bounded::helper`
goes one step further for the questions asked in ordinary browsing (a file's
existence, its creation time, a mount's size): the window starts its own
program again as a helper process that asks them, so the window's thread
waits on a pipe. The window then exits completely when closed, and a silent
mount holds only the helper. A program that does not call `helper::enable`
asks in-process.

## The key is the mount the question really reaches

A dead mount must refuse its own paths and nothing else. That holds only if
every question is keyed by the mount it will actually reach:

- **Never one key, or one thread, for every mount.** A single probe shared by
  all mounts, once parked in a dead one, refused the tracks on the local
  disk and on Sticks for the rest of the session.
- **Never the path's spelling.** `~/Music/Drive/a.mp3` is on the cloud mount
  when `Drive` is a link into it. `wreckordbox_bounded::Mounts::key` walks
  the path from the root: a mount point is entered without being looked at,
  a name on one of the machine's own disks is asked whether it is a link (and
  the link followed), and once the walk is on any other mount nothing more is
  asked of any disk. The mount table is the kernel's (`/proc/self/mountinfo`;
  `getfsstat` without waiting on macOS). `Mounts::read()` once for a batch of
  paths, so each folder is walked once.
- **macOS's cloud folders are mounts of their own.** Google Drive, Dropbox
  and iCloud Drive on a Mac keep their files in a folder of the system disk
  (`~/Library/CloudStorage/<provider>`, `~/Library/Mobile Documents`) that the
  provider's program fills on demand: no mount at all, so by the mount table
  they would share the system disk's key, and the Library's. `Mounts::read()`
  on macOS keys each such folder by itself and asks nothing inside it.
- **A list that leaves a mount out for not answering must hear when it
  answers.** `Lookout::late_answers` counts every answer that came after an
  asker had been told "not answering", whatever used up the asker's time.

## A Stick that does not answer is still plugged in

Left out of a list, a slow Stick looks unplugged, and code that then falls
back to "the first other Stick" acts on the wrong one. So:

- The device list and the Stick list keep it, as itself, marked
  `not_answering` (`Device::not_answering`, `Stick::not_answering`). Nothing
  is read from it: no inspection, no status, no size.
- An eject finds it (`rbl_devices::eject`), and its file system for the
  export root is the mount table's.
- The window shows the Stick the DJ chose or none (`shownStick`), never
  another in its place.
- Its root, for the execution lock or the unlock record, is taken only from
  a volume that answered (`device_root_answered`, `root_of`). The mount point
  of a silent volume is not known to be the root every writer names (the
  path given may be a link or another spelling), so `lock` by it is an error
  (after ending the unlocks on record for that Stick, each under its own
  execution lock), and `authorize`, `unlock` and an eject refuse. A Stick
  that misses the disk list's 2 s but answers Stick Protection within its
  5 s is ejected as itself; one that answers in neither is not ejected, and
  the DJ is told it is not answering (an eject reads the Stick before it
  unmounts it, and would wait there).

## Rules for new code

- A path from a track row, or a mount point, is asked about through one of
  the above. Do not add a plain `Path::exists` on such a path to a command.
- "Not answering" is a third answer, not "no" and not "yes". For anything
  that decides whether a write may happen it must be the refusing one.
- A test for it injects a look that never returns (see
  `a_mount_that_never_answers_...` in `wreckordbox-bounded`, `rbl-devices`'
  `disks`, `wreckordbox-stick-protection`, `rbl-index`'s `file_time` and
  `relocate.rs`) and asserts the caller came back within its budget, that
  later callers come back at once, that only one look was begun, **and that
  a path on another mount is answered for all the while**.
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
