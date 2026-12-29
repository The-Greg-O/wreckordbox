//! Which mount a path is on, found without asking any mount that may not
//! answer.
//!
//! The key a question is asked under decides which questions wait for each
//! other, so it has to be the mount the question will really reach. A
//! path's spelling alone does not say: `~/Music/Drive/a.mp3` is on the
//! cloud mount when `Drive` is a symbolic link into it, and keyed by its
//! spelling it shared the system disk's key, so one question hung in the
//! cloud mount made every question about the system disk "not answering".
//!
//! So a path is walked from the root, one name at a time:
//!
//! - A name that is a mount point in the mount table is entered without
//!   being looked at (looking at a mount point asks the mount).
//! - While the walk is on the machine's own disks (file systems kept by
//!   the kernel on a local disk, or in memory), each name is asked whether
//!   it is a symbolic link, and a link is followed. That is one `readlink`
//!   on a disk that answers from memory.
//! - Once the walk has entered any other mount (a cloud or network mount,
//!   a FUSE mount, a Stick), nothing more is asked of any disk: the rest
//!   of the path is taken by its spelling, entering the mount points it
//!   names.
//!
//! The key is the mount point the walk ends in. The mount table is the
//! kernel's (`/proc/self/mountinfo` on Linux, `getfsstat` without waiting
//! on macOS), which never asks a mount anything.
//!
//! **macOS's cloud folders.** A cloud drive on a Mac is often no mount at
//! all: Google Drive, Dropbox and iCloud Drive keep their files in
//! a folder of the system disk (`~/Library/CloudStorage/<provider>`,
//! `~/Library/Mobile Documents`) that a program of the provider fills on
//! demand, and a question about a file there waits on that program. Such a
//! folder is taken as a mount of its own: its own key, and nothing inside
//! it is asked whether it is a link. Otherwise a hung provider would share
//! the key of the system disk, which holds the Library.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// The most symbolic links followed for one path (the kernel's own limit).
const MOST_LINKS: usize = 40;

/// One line of the mount table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub point: PathBuf,
    /// The file system's name, as the table gives it.
    pub file_system: String,
    /// One of the machine's own disks: names on it may be asked whether
    /// they are symbolic links.
    pub local: bool,
}

/// Where a walk has got to.
#[derive(Clone)]
struct Place {
    at: PathBuf,
    /// Index into the table.
    mount: usize,
    /// Inside a cloud provider's folder (see the module): the key is that
    /// folder, not the mount it is on.
    provider: Option<PathBuf>,
    /// Still on the machine's own disks only.
    asking: bool,
}

/// Whether `folder` is a macOS cloud provider's folder: a folder of
/// `…/Library/CloudStorage`, or `…/Library/Mobile Documents` itself.
fn provider_folder(folder: &Path) -> bool {
    let name = |path: Option<&Path>| {
        path.and_then(Path::file_name)
            .map(std::ffi::OsStr::to_os_string)
    };
    let parent = folder.parent();
    let library = OsString::from("Library");
    (name(Some(folder)) == Some(OsString::from("Mobile Documents"))
        && name(parent) == Some(library.clone()))
        || (name(parent) == Some(OsString::from("CloudStorage"))
            && name(parent.and_then(Path::parent)) == Some(library))
}

enum Part {
    Root,
    Up,
    Name(OsString),
}

fn parts(path: &Path) -> impl DoubleEndedIterator<Item = Part> + '_ {
    path.components().filter_map(|part| match part {
        Component::RootDir => Some(Part::Root),
        Component::ParentDir => Some(Part::Up),
        Component::Normal(name) => Some(Part::Name(name.to_owned())),
        Component::CurDir | Component::Prefix(_) => None,
    })
}

type Link = Box<dyn Fn(&Path) -> Option<PathBuf> + Send>;

/// The mount table at one look, and the folders already walked: make one
/// for a batch of paths, so each folder is walked once.
pub struct Mounts {
    table: Vec<Mount>,
    points: HashMap<PathBuf, usize>,
    root: usize,
    folders: HashMap<PathBuf, Place>,
    link: Link,
    /// Whether macOS's cloud provider folders are mounts of their own.
    providers: bool,
}

impl Mounts {
    /// This machine's mount table, read now. No mount is asked anything.
    #[must_use]
    pub fn read() -> Self {
        // perf-ok: asked only of names on the machine's own disks.
        Self::of(platform::table(), |path| std::fs::read_link(path).ok())
            .with_provider_folders(cfg!(target_os = "macos"))
    }

    /// Whether macOS's cloud provider folders are taken as mounts of their
    /// own (see the module): on for [`Self::read`] on macOS, off elsewhere
    /// and for [`Self::of`] unless a test turns it on.
    #[must_use]
    pub fn with_provider_folders(mut self, on: bool) -> Self {
        self.providers = on;
        self.folders.clear();
        self
    }

    /// A table of the caller's making, with `link` to say where a symbolic
    /// link leads (`None`: not a link). For tests.
    #[must_use]
    pub fn of(
        mut table: Vec<Mount>,
        link: impl Fn(&Path) -> Option<PathBuf> + Send + 'static,
    ) -> Self {
        let root = table
            .iter()
            .rposition(|mount| mount.point == Path::new("/"))
            .unwrap_or_else(|| {
                table.push(Mount {
                    point: PathBuf::from("/"),
                    file_system: String::new(),
                    local: true,
                });
                table.len() - 1
            });
        // Everything is reached through the root: it is asked whatever it is.
        if let Some(mount) = table.get_mut(root) {
            mount.local = true;
        }
        // A later line of the same mount point is mounted over the earlier.
        let points = table
            .iter()
            .enumerate()
            .map(|(index, mount)| (mount.point.clone(), index))
            .collect();
        Self {
            table,
            points,
            root,
            folders: HashMap::new(),
            link: Box::new(link),
            providers: false,
        }
    }

    /// The table read.
    #[must_use]
    pub fn table(&self) -> &[Mount] {
        &self.table
    }

    /// The mount point of the mount `path` is on, symbolic links followed
    /// as far as that can be done without asking a mount that may not
    /// answer (see the module): the key to ask a [`crate::Lookout`] under.
    /// A path that is not absolute is taken from the current folder.
    pub fn key(&mut self, path: &Path) -> String {
        let place = self.place(path);
        self.key_of(&place)
    }

    fn key_of(&self, place: &Place) -> String {
        if let Some(folder) = &place.provider {
            return folder.to_string_lossy().into_owned();
        }
        self.table.get(place.mount).map_or_else(
            || "/".to_owned(),
            |mount| mount.point.to_string_lossy().into_owned(),
        )
    }

    /// [`Self::key`], and whether the walk to it stayed on the machine's
    /// own disks, in which case `path` resolved is the first of the pair.
    pub fn resolved(&mut self, path: &Path) -> (PathBuf, String, bool) {
        let place = self.place(path);
        let key = self.key_of(&place);
        (place.at, key, place.asking)
    }

    /// Whether `path` is on a network or cloud mount (a FUSE mount such as
    /// rclone's, NFS, SMB, or a macOS cloud provider's folder): a file that
    /// is streamed when it is read, not one on a disk of this machine or a
    /// drive plugged into it. Found as [`Self::key`] finds the mount, so no
    /// mount is asked.
    pub fn remote(&mut self, path: &Path) -> bool {
        let place = self.place(path);
        place.provider.is_some()
            || self
                .table
                .get(place.mount)
                .is_some_and(|mount| remote_file_system(&mount.file_system))
    }

    fn place(&mut self, path: &Path) -> Place {
        let absolute;
        let path = if path.is_absolute() {
            path
        } else {
            absolute = std::env::current_dir()
                .map_or_else(|_| Path::new("/").join(path), |dir| dir.join(path));
            &absolute
        };
        let start = Place {
            at: PathBuf::from("/"),
            mount: self.root,
            provider: None,
            asking: true,
        };
        match (path.parent(), path.file_name()) {
            (Some(folder), Some(name)) => {
                let within = if let Some(place) = self.folders.get(folder) {
                    place.clone()
                } else {
                    let place = self.walk(start, parts(folder).collect());
                    self.folders.insert(folder.to_owned(), place.clone());
                    place
                };
                self.walk(within, VecDeque::from([Part::Name(name.to_owned())]))
            }
            _ => self.walk(start, parts(path).collect()),
        }
    }

    fn walk(&self, mut place: Place, mut pending: VecDeque<Part>) -> Place {
        let mut links = 0;
        while let Some(part) = pending.pop_front() {
            match part {
                Part::Root => {
                    place.at = PathBuf::from("/");
                    place.mount = self.root;
                    place.provider = None;
                }
                Part::Up => {
                    place.at.pop();
                    place.mount = self.holding(&place.at);
                    if place
                        .provider
                        .as_ref()
                        .is_some_and(|folder| !place.at.starts_with(folder))
                    {
                        place.provider = None;
                    }
                }
                Part::Name(name) => {
                    let next = place.at.join(&name);
                    if let Some(&mount) = self.points.get(&next) {
                        place.asking &= self.table.get(mount).is_some_and(|mount| mount.local);
                        place.mount = mount;
                        place.provider = None;
                        place.at = next;
                        continue;
                    }
                    if self.providers && place.provider.is_none() && provider_folder(&next) {
                        // Its provider answers for it: nothing in it is asked.
                        place.provider = Some(next.clone());
                        place.asking = false;
                        place.at = next;
                        continue;
                    }
                    if place.asking {
                        if let Some(target) = (self.link)(&next) {
                            links += 1;
                            if links > MOST_LINKS {
                                // A loop: nothing more is asked.
                                place.asking = false;
                                place.at = next;
                                continue;
                            }
                            for part in parts(&target).rev() {
                                pending.push_front(part);
                            }
                            continue;
                        }
                    }
                    place.at = next;
                }
            }
        }
        place
    }

    /// The mount whose mount point is the longest one `path` is under.
    fn holding(&self, path: &Path) -> usize {
        path.ancestors()
            .find_map(|folder| self.points.get(folder).copied())
            .unwrap_or(self.root)
    }
}

/// Whether a Linux file system of this name is kept by the kernel on a
/// local disk or in memory, so that a `readlink` on it cannot wait on a
/// network or on a program. Anything not named here (FUSE, network file
/// systems, autofs, the file systems Sticks carry) is not asked.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn local_on_linux(file_system: &str, point: &Path) -> bool {
    // A Stick may carry one of these too; it is still not asked.
    let media = ["/run/media", "/media"]
        .iter()
        .any(|dir| point.starts_with(dir));
    !media
        && matches!(
            file_system,
            "ext2"
                | "ext3"
                | "ext4"
                | "btrfs"
                | "xfs"
                | "f2fs"
                | "zfs"
                | "bcachefs"
                | "jfs"
                | "nilfs2"
                | "reiserfs"
                | "overlay"
                | "tmpfs"
                | "ramfs"
                | "squashfs"
                | "erofs"
        )
}

/// Whether a file system of this name (Linux's or macOS's) reaches its
/// files over a network or through a program: what [`Mounts::remote`]
/// calls remote. `fuseblk` is FUSE over a local block device (NTFS, exFAT
/// drives) and is not.
fn remote_file_system(file_system: &str) -> bool {
    (file_system.starts_with("fuse") && file_system != "fuseblk")
        || matches!(
            file_system,
            "nfs"
                | "nfs4"
                | "cifs"
                | "smb3"
                | "smbfs"
                | "9p"
                | "afs"
                | "ceph"
                | "glusterfs"
                | "davfs"
                | "sshfs"
                | "afpfs"
                | "webdav"
                | "macfuse"
                | "osxfuse"
        )
}

/// A mount table of `/proc/self/mountinfo`'s shape.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn from_mountinfo(table: &str) -> Vec<Mount> {
    table
        .lines()
        .filter_map(|line| {
            let point = PathBuf::from(unescape(line.split(' ').nth(4)?));
            // The file system's name is the first field after the lone dash.
            let file_system = line.split(" - ").nth(1)?.split(' ').next()?.to_owned();
            Some(Mount {
                local: local_on_linux(&file_system, &point),
                point,
                file_system,
            })
        })
        .collect()
}

/// The mount table's octal escapes (`\040` for a space).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'\\' && at + 3 < bytes.len() {
            if let Some(code) = std::str::from_utf8(&bytes[at + 1..at + 4])
                .ok()
                .and_then(|digits| u8::from_str_radix(digits, 8).ok())
            {
                out.push(code);
                at += 4;
                continue;
            }
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(target_os = "linux")]
mod platform {
    pub(super) fn table() -> Vec<super::Mount> {
        std::fs::read_to_string("/proc/self/mountinfo")
            .map(|table| super::from_mountinfo(&table))
            .unwrap_or_default()
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;
    use std::path::PathBuf;

    const MNT_REMOVABLE: u32 = 0x0000_0200;
    const MNT_LOCAL: u32 = 0x0000_1000;

    fn text(field: &[std::ffi::c_char]) -> Vec<u8> {
        field
            .iter()
            .map(|c| c.to_ne_bytes()[0])
            .take_while(|&byte| byte != 0)
            .collect()
    }

    /// The kernel's list of mounts, as it has it in memory
    /// (`MNT_NOWAIT`): no mount is asked to refresh its numbers.
    #[allow(
        unsafe_code,
        reason = "getfsstat is the only way to read the mount table on macOS without asking each mount"
    )]
    fn mounted() -> Vec<libc::statfs> {
        // SAFETY: a null buffer of size zero asks only for the count.
        let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
        let Ok(count) = usize::try_from(count) else {
            return Vec::new();
        };
        // Room for mounts that arrive between the two calls.
        let room = count + 8;
        let mut list: Vec<libc::statfs> = Vec::with_capacity(room);
        let Ok(bytes) = libc::c_int::try_from(room * std::mem::size_of::<libc::statfs>()) else {
            return Vec::new();
        };
        // SAFETY: the buffer holds `room` entries, `bytes` is its size, and
        // the kernel writes at most that many whole entries.
        let filled = unsafe { libc::getfsstat(list.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
        let Ok(filled) = usize::try_from(filled) else {
            return Vec::new();
        };
        // SAFETY: the kernel initialised the first `filled` entries, and
        // `filled` is no more than the capacity asked for.
        unsafe { list.set_len(filled.min(room)) };
        list
    }

    pub(super) fn table() -> Vec<super::Mount> {
        mounted()
            .iter()
            .map(|mount| {
                let file_system = String::from_utf8_lossy(&text(&mount.f_fstypename)).into_owned();
                // The machine's own disks: local, not an external drive, and
                // a file system Apple keeps in the kernel. A FUSE or network
                // mount (which may also call itself local) is not asked.
                let local = mount.f_flags & MNT_LOCAL != 0
                    && mount.f_flags & MNT_REMOVABLE == 0
                    && matches!(file_system.as_str(), "apfs" | "hfs" | "devfs");
                super::Mount {
                    point: PathBuf::from(OsString::from_vec(text(&mount.f_mntonname))),
                    file_system,
                    local,
                }
            })
            .collect()
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod platform {
    /// No table: everything is on the one root.
    pub(super) fn table() -> Vec<super::Mount> {
        Vec::new()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const TABLE: &str = "\
22 1 0:21 / / rw - ext4 /dev/root rw\n\
25 22 0:30 / /home rw,relatime shared:5 - btrfs /dev/nvme0n1p3 rw\n\
30 25 0:40 / /home/dj/GoogleDrive rw - fuse.rclone gdrive: rw\n\
31 22 8:17 / /run/media/dj/GIG\\040STICK rw - exfat /dev/sdb1 rw\n\
32 22 8:33 / /run/media/dj/EXT rw - ext4 /dev/sdc1 rw\n\
33 22 0:50 / /net rw - nfs4 server:/export rw\n\
34 33 0:51 / /net/cloud rw - fuse.rclone other: rw\n\
35 22 0:52 / /mnt/auto rw - autofs systemd-1 rw\n";

    /// A machine with the table above and these symbolic links; every
    /// name asked about is written down.
    fn machine(links: &[(&str, &str)]) -> (Mounts, Arc<Mutex<Vec<PathBuf>>>) {
        let links: HashMap<PathBuf, PathBuf> = links
            .iter()
            .map(|(from, to)| (PathBuf::from(from), PathBuf::from(to)))
            .collect();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let written = Arc::clone(&asked);
        let mounts = Mounts::of(from_mountinfo(TABLE), move |path| {
            written.lock().unwrap().push(path.to_owned());
            links.get(path).cloned()
        });
        (mounts, asked)
    }

    fn never_asked_under(asked: &Arc<Mutex<Vec<PathBuf>>>, mounts: &[&str]) {
        for path in asked.lock().unwrap().iter() {
            for mount in mounts {
                assert!(
                    !path.starts_with(mount),
                    "{} was asked of {mount}",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn the_table_is_read_with_its_file_systems() {
        let table = from_mountinfo(TABLE);
        let of = |point: &str| {
            table
                .iter()
                .find(|mount| mount.point == Path::new(point))
                .unwrap()
        };
        assert!(of("/").local && of("/home").local);
        assert_eq!(of("/home").file_system, "btrfs");
        assert!(!of("/home/dj/GoogleDrive").local);
        assert!(!of("/run/media/dj/GIG STICK").local);
        assert!(
            !of("/run/media/dj/EXT").local,
            "a Stick is not asked, whatever it carries"
        );
        assert!(!of("/net").local && !of("/mnt/auto").local);
    }

    #[test]
    fn the_key_is_the_longest_mount_point_the_path_is_under() {
        let (mut mounts, asked) = machine(&[]);
        assert_eq!(
            mounts.key(Path::new("/home/dj/GoogleDrive/DJ/a.mp3")),
            "/home/dj/GoogleDrive"
        );
        assert_eq!(
            mounts.key(Path::new("/home/dj/GoogleDriveX/a.mp3")),
            "/home"
        );
        assert_eq!(
            mounts.key(Path::new("/run/media/dj/GIG STICK/PIONEER")),
            "/run/media/dj/GIG STICK"
        );
        assert_eq!(mounts.key(Path::new("/home/dj/Music/a.mp3")), "/home");
        assert_eq!(mounts.key(Path::new("/usr/share")), "/");
        assert_eq!(mounts.key(Path::new("/")), "/");
        assert_eq!(
            mounts.key(Path::new("/home/dj/GoogleDrive")),
            "/home/dj/GoogleDrive"
        );
        assert_eq!(
            mounts.key(Path::new("/home/dj/GoogleDrive/../Music/a.mp3")),
            "/home"
        );
        never_asked_under(&asked, &["/home/dj/GoogleDrive", "/run/media/dj/GIG STICK"]);
    }

    /// The review's case: a link on the system disk into the cloud mount.
    /// Its key is the cloud mount's, and no name on the cloud mount, nor
    /// the mount point itself, is asked anything to find that out.
    #[test]
    fn a_link_into_a_mount_has_that_mounts_key_and_the_mount_is_not_asked() {
        let (mut mounts, asked) = machine(&[
            ("/home/dj/Music/Drive", "/home/dj/GoogleDrive"),
            ("/home/dj/Music/Sets", "../GoogleDrive/Sets"),
            ("/home/dj/stick", "/run/media/dj/GIG STICK"),
            ("/home/dj/Music/one.mp3", "/home/dj/GoogleDrive/DJ/one.mp3"),
            ("/home/dj/GoogleDrive/inner", "/home/dj/Music"),
        ]);
        assert_eq!(
            mounts.key(Path::new("/home/dj/Music/Drive/DJ/a.mp3")),
            "/home/dj/GoogleDrive"
        );
        assert_eq!(
            mounts.key(Path::new("/home/dj/Music/Sets/a.mp3")),
            "/home/dj/GoogleDrive"
        );
        assert_eq!(
            mounts.key(Path::new("/home/dj/stick/PIONEER/rekordbox")),
            "/run/media/dj/GIG STICK"
        );
        assert_eq!(
            mounts.key(Path::new("/home/dj/stick")),
            "/run/media/dj/GIG STICK"
        );
        // A file that is itself a link.
        assert_eq!(
            mounts.key(Path::new("/home/dj/Music/one.mp3")),
            "/home/dj/GoogleDrive"
        );
        // A link inside the mount is not read: the mount would have to say.
        assert_eq!(
            mounts.key(Path::new("/home/dj/GoogleDrive/inner/a.mp3")),
            "/home/dj/GoogleDrive"
        );
        // And the local disk keeps its own key.
        assert_eq!(mounts.key(Path::new("/home/dj/Music/local.mp3")), "/home");
        never_asked_under(&asked, &["/home/dj/GoogleDrive", "/run/media/dj/GIG STICK"]);
        assert!(!asked
            .lock()
            .unwrap()
            .contains(&PathBuf::from("/home/dj/GoogleDrive")));
    }

    /// macOS (wbx-u4v, safety 2): a cloud drive kept by its provider in a
    /// folder of the system disk, and a link to it from the home folder.
    /// The folder is its own key, so a hung provider refuses nothing on the
    /// system disk, and nothing inside it is asked.
    #[test]
    fn a_macos_cloud_folder_is_a_mount_of_its_own_and_is_not_asked() {
        let table = vec![Mount {
            point: PathBuf::from("/"),
            file_system: "apfs".into(),
            local: true,
        }];
        let cloud = "/Users/dj/Library/CloudStorage/GoogleDrive-dj";
        let links: HashMap<PathBuf, PathBuf> = [
            ("/Users/dj/GoogleDrive", cloud),
            (
                "/Users/dj/Music/Drive",
                "../Library/CloudStorage/GoogleDrive-dj/DJ",
            ),
        ]
        .iter()
        .map(|(from, to)| (PathBuf::from(from), PathBuf::from(to)))
        .collect();
        let asked = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let written = Arc::clone(&asked);
        let mut mounts = Mounts::of(table, move |path| {
            written.lock().unwrap().push(path.to_owned());
            links.get(path).cloned()
        })
        .with_provider_folders(true);

        assert_eq!(
            mounts.key(Path::new(&format!("{cloud}/My Drive/a.mp3"))),
            cloud
        );
        assert_eq!(
            mounts.key(Path::new("/Users/dj/GoogleDrive/My Drive/a.mp3")),
            cloud
        );
        assert_eq!(mounts.key(Path::new("/Users/dj/Music/Drive/b.mp3")), cloud);
        assert_eq!(
            mounts.key(Path::new(
                "/Users/dj/Library/Mobile Documents/com~apple~CloudDocs/c.mp3"
            )),
            "/Users/dj/Library/Mobile Documents"
        );
        // The Library and the rest of the home folder keep the system disk's key.
        assert_eq!(mounts.key(Path::new("/Users/dj/Music/local.mp3")), "/");
        assert_eq!(
            mounts.key(Path::new("/Users/dj/Library/Pioneer/rekordbox/master.db")),
            "/"
        );
        assert_eq!(
            mounts.key(Path::new(&format!("{cloud}/../../other.mp3"))),
            "/"
        );
        never_asked_under(&asked, &[cloud, "/Users/dj/Library/Mobile Documents"]);

        // Off (Linux), the folder is an ordinary folder of its disk.
        let mut plain = Mounts::of(
            vec![Mount {
                point: PathBuf::from("/"),
                file_system: "ext4".into(),
                local: true,
            }],
            |_| None,
        );
        assert_eq!(plain.key(Path::new(&format!("{cloud}/a.mp3"))), "/");
    }

    /// Offline copies: a cloud or network mount is remote, and so is a path
    /// that reaches one through a link; the machine's own disks and a Stick
    /// are not, whatever it carries. Nothing on the remote mounts is asked.
    #[test]
    fn a_cloud_or_network_mount_is_remote_and_a_local_disk_or_stick_is_not() {
        let (mut mounts, asked) = machine(&[("/home/dj/Music/Drive", "/home/dj/GoogleDrive")]);
        assert!(mounts.remote(Path::new("/home/dj/GoogleDrive/DJ/a.mp3")));
        assert!(mounts.remote(Path::new("/home/dj/Music/Drive/DJ/a.mp3")));
        assert!(mounts.remote(Path::new("/net/home/a.mp3")));
        assert!(mounts.remote(Path::new("/net/cloud/a.mp3")));
        assert!(!mounts.remote(Path::new("/home/dj/Music/a.mp3")));
        assert!(!mounts.remote(Path::new("/run/media/dj/GIG STICK/Contents/a.mp3")));
        assert!(!mounts.remote(Path::new("/run/media/dj/EXT/a.mp3")));
        assert!(!mounts.remote(Path::new("/mnt/auto/a.mp3")));
        never_asked_under(&asked, &["/home/dj/GoogleDrive", "/net"]);
        assert!(!remote_file_system("fuseblk"));
        assert!(remote_file_system("fuse.sshfs") && remote_file_system("smbfs"));
    }

    #[test]
    fn a_mount_inside_a_mount_that_is_not_asked_is_still_its_own_key() {
        let (mut mounts, asked) = machine(&[]);
        assert_eq!(mounts.key(Path::new("/net/home/a.mp3")), "/net");
        assert_eq!(mounts.key(Path::new("/net/cloud/a.mp3")), "/net/cloud");
        assert_eq!(mounts.key(Path::new("/mnt/auto/share/a.mp3")), "/mnt/auto");
        never_asked_under(&asked, &["/net", "/mnt/auto"]);
    }

    #[test]
    fn a_loop_of_links_ends() {
        let (mut mounts, _) =
            machine(&[("/home/dj/a", "/home/dj/b"), ("/home/dj/b", "/home/dj/a")]);
        assert_eq!(mounts.key(Path::new("/home/dj/a/x.mp3")), "/home");
    }

    #[test]
    fn a_folder_is_walked_once_for_all_its_files() {
        let (mut mounts, asked) = machine(&[("/home/dj/Music/Drive", "/home/dj/GoogleDrive")]);
        for n in 0..100 {
            let key = mounts.key(Path::new(&format!("/home/dj/Music/House/{n}.mp3")));
            assert_eq!(key, "/home");
        }
        // The folder's own names once, then one question a file.
        let asked = asked.lock().unwrap();
        assert_eq!(
            asked
                .iter()
                .filter(|path| path.as_path() == Path::new("/home/dj/Music"))
                .count(),
            1
        );
        assert_eq!(asked.len(), 3 + 100, "{asked:?}");
    }

    /// The real table and real links, on whatever this machine is.
    #[test]
    fn this_machines_table_is_read_and_a_real_link_followed() {
        let mut mounts = Mounts::read();
        assert!(mounts
            .table()
            .iter()
            .any(|mount| mount.point == Path::new("/") && mount.local));
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real, dir.path().join("link")).unwrap();
            let (at, key, asking) = mounts.resolved(&dir.path().join("link/a.mp3"));
            let (there, direct, _) = mounts.resolved(&real.join("a.mp3"));
            assert_eq!(key, direct);
            if asking {
                assert_eq!(at, there, "the link was followed");
                assert_eq!(at, real.canonicalize().unwrap().join("a.mp3"));
            }
        }
        assert_eq!(crate::mount_of(&real), mounts.key(&real));
    }
}
