//! The disks the OS lists, each asked for its size with a deadline (wbx-u4v).
//!
//! Listing disks means asking every mount how big it is (`statvfs`), and a
//! mount that has stopped answering (a cloud or network mount with the
//! machine offline) never returns from that. Asked the plain way, one such
//! mount held whichever thread asked for good: the mount watcher every two
//! seconds, the device list, the Explorer's roots.
//!
//! [`Disks`] has the shape of `sysinfo`'s list, which the crate used
//! directly before. On Linux it reads the mount table itself and asks each
//! mount through a [`Lookout`]: one thread a mount, a deadline, and a mount
//! that did not answer is reported under [`Disks::not_answering`] while the
//! others are listed as usual. Nothing is ever asked of a mount whose last
//! question is still out. On other systems it is `sysinfo`'s list.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// One disk as the OS lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    mount_point: PathBuf,
    name: OsString,
    file_system: OsString,
    total_space: u64,
    available_space: u64,
    removable: bool,
    /// [`crate::volume_id`], when it was read with the size.
    volume_id: Option<String>,
}

impl Disk {
    #[must_use]
    pub fn mount_point(&self) -> &Path {
        &self.mount_point
    }

    /// The device's name, as `sysinfo` gives it.
    #[must_use]
    pub fn name(&self) -> &OsStr {
        &self.name
    }

    #[must_use]
    pub fn file_system(&self) -> &OsStr {
        &self.file_system
    }

    #[must_use]
    pub fn total_space(&self) -> u64 {
        self.total_space
    }

    #[must_use]
    pub fn available_space(&self) -> u64 {
        self.available_space
    }

    #[must_use]
    pub fn is_removable(&self) -> bool {
        self.removable
    }

    /// What names the medium across a rename ([`crate::volume_id`]).
    #[must_use]
    pub fn volume_id(&self) -> String {
        self.volume_id
            .clone()
            .unwrap_or_else(|| crate::volume_id(&self.mount_point))
    }
}

/// The disks at one look.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Disks {
    list: Vec<Disk>,
    not_answering: Vec<Disk>,
}

impl Disks {
    /// Looks now. A mount that does not answer costs its budget once; while
    /// it stays silent, later looks do not wait for it at all.
    #[must_use]
    pub fn new_with_refreshed_list() -> Self {
        platform::refreshed()
    }

    /// The disks that answered.
    #[must_use]
    pub fn list(&self) -> &[Disk] {
        &self.list
    }

    /// The mounts that did not say how big they are in time. Their sizes
    /// are zero; nothing more is known of them than the mount table says.
    #[must_use]
    pub fn not_answering(&self) -> &[Disk] {
        &self.not_answering
    }
}

/// How many times a mount that had been reported as not answering has
/// answered after all. The mount watcher reports a change when this moves,
/// so a list that left a slow Stick out is asked for again.
#[must_use]
pub fn late_answers() -> u64 {
    LATE_ANSWERS.load(std::sync::atomic::Ordering::SeqCst)
}

static LATE_ANSWERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(not(target_os = "linux"))]
mod platform {
    use super::{Disk, Disks};

    pub(super) fn refreshed() -> Disks {
        let disks = sysinfo::Disks::new_with_refreshed_list();
        Disks {
            list: disks
                .list()
                .iter()
                .map(|disk| Disk {
                    mount_point: disk.mount_point().to_owned(),
                    name: disk.name().to_owned(),
                    file_system: disk.file_system().to_owned(),
                    total_space: disk.total_space(),
                    available_space: disk.available_space(),
                    removable: disk.is_removable(),
                    volume_id: None,
                })
                .collect(),
            not_answering: Vec::new(),
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) use platform::offerable_mounts;

#[cfg(target_os = "linux")]
mod platform {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, LazyLock};
    use std::time::{Duration, Instant};

    use wreckordbox_bounded::Lookout;

    use super::{Disk, Disks, LATE_ANSWERS};

    /// How long a mount that could be a Stick (removable, or under the
    /// desktop's mount folders) may take to say how big it is: a card reader
    /// that was asleep takes a second or two to wake [OBS].
    const STICK_BUDGET: Duration = Duration::from_secs(2);
    /// How long any other mount may take. The machine's own disks answer
    /// from memory in microseconds; a mount that needs longer is a network
    /// or cloud mount, which is never offered as a Stick and is listed only
    /// for the log.
    const OTHER_BUDGET: Duration = Duration::from_millis(250);
    /// The most mounts with a question out at once.
    const MOST_OUT: usize = 8;

    static LOOKOUT: LazyLock<Lookout> = LazyLock::new(|| Lookout::new("disk-lookout", MOST_OUT));

    /// How a mount is asked what it holds.
    type Look = Arc<dyn Fn(&Path) -> Option<Space> + Send + Sync>;

    /// What a mount says of itself.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct Space {
        pub total: u64,
        pub available: u64,
        pub volume_id: String,
    }

    /// One line of the mount table worth asking about.
    struct Mounted {
        device: String,
        point: PathBuf,
        file_system: String,
    }

    pub(super) fn refreshed() -> Disks {
        let table = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
        listed(
            &LOOKOUT,
            &table,
            &removable_devices(),
            &(Arc::new(space) as Look),
        )
    }

    /// The mount points an export could go to, from the mount table alone:
    /// no mount is asked anything. For the mount watcher, which looks every
    /// two seconds and must neither wake a sleeping disk nor wait on a
    /// silent one.
    pub(crate) fn offerable_mounts() -> Vec<PathBuf> {
        let table = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
        let removable = removable_devices();
        let mut points: Vec<PathBuf> = mounted(&table)
            .into_iter()
            .filter(|mount| {
                crate::is_offerable(
                    &mount.point,
                    removable
                        .iter()
                        .any(|d| d.as_os_str() == mount.device.as_str()),
                )
            })
            .map(|mount| mount.point)
            .collect();
        points.sort();
        points.dedup();
        points
    }

    /// The disks of the mount table `table`, each asked through `lookout`
    /// with `look`.
    pub(super) fn listed(
        lookout: &Lookout,
        table: &str,
        removable: &[PathBuf],
        look: &Look,
    ) -> Disks {
        let mut disks = Disks::default();
        for mount in mounted(table) {
            let is_removable = removable
                .iter()
                .any(|d| d.as_os_str() == mount.device.as_str());
            let budget = if crate::is_offerable(&mount.point, is_removable) {
                STICK_BUDGET
            } else {
                OTHER_BUDGET
            };
            let key = mount.point.to_string_lossy().into_owned();
            let answer = {
                let look = Arc::clone(look);
                let point = mount.point.clone();
                lookout.ask(&key, budget, move || {
                    let began = Instant::now();
                    let found = look(&point);
                    if began.elapsed() > budget {
                        // It was reported as not answering: say it has.
                        LATE_ANSWERS.fetch_add(1, Ordering::SeqCst);
                    }
                    found
                })
            };
            let mut disk = Disk {
                mount_point: mount.point,
                name: mount.device.into(),
                file_system: mount.file_system.into(),
                total_space: 0,
                available_space: 0,
                removable: is_removable,
                volume_id: None,
            };
            match answer {
                None => disks.not_answering.push(disk),
                // A mount with no size (or none it will give) is not a disk
                // worth listing, as before.
                Some(None) => {}
                Some(Some(space)) if space.total == 0 => {}
                Some(Some(space)) => {
                    disk.total_space = space.total;
                    disk.available_space = space.available;
                    disk.volume_id = Some(space.volume_id);
                    disks.list.push(disk);
                }
            }
        }
        disks
    }

    /// The size of the mount at `point`, and its device number. The one
    /// place a mount is asked anything for a list; asked by the mount
    /// helper where the program runs with one, so that not even this
    /// lookout's thread is inside a mount that never answers.
    fn space(point: &Path) -> Option<Space> {
        let found = wreckordbox_bounded::helper::space(point)?;
        Some(Space {
            total: found.total,
            available: found.available,
            // As `crate::volume_id` names it.
            volume_id: found.dev.map_or_else(
                || format!("path:{}", point.to_string_lossy()),
                |dev| format!("dev:{dev}"),
            ),
        })
    }

    /// The device nodes of USB storage, as `/dev/disk/by-id` names them.
    /// Local to the machine: no mount is touched.
    fn removable_devices() -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir("/dev/disk/by-id/") else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("usb-"))
            .filter_map(|entry| entry.path().canonicalize().ok())
            .collect()
    }

    /// The mounts of the table that hold files: not the kernel's own
    /// filesystems, not optical media, not a network share mounted hard
    /// (the set `sysinfo` lists, which this replaces on Linux).
    fn mounted(table: &str) -> Vec<Mounted> {
        table
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let device = fields.next()?;
                let point = unescape(fields.next()?);
                let file_system = fields.next()?;
                let skipped = matches!(
                    file_system,
                    "rootfs"
                        | "sysfs"
                        | "proc"
                        | "devtmpfs"
                        | "cgroup"
                        | "cgroup2"
                        | "pstore"
                        | "squashfs"
                        | "rpc_pipefs"
                        | "iso9660"
                        | "tmpfs"
                        | "cifs"
                        | "nfs"
                        | "nfs4"
                ) || point.starts_with("/sys")
                    || point.starts_with("/proc")
                    || (point.starts_with("/run") && !point.starts_with("/run/media"))
                    || device.starts_with("sunrpc");
                (!skipped).then(|| Mounted {
                    device: device.to_owned(),
                    point: PathBuf::from(point),
                    file_system: file_system.to_owned(),
                })
            })
            .collect()
    }

    /// `/proc/mounts` writes a space, a tab, a newline and a backslash in a
    /// mount point as octal escapes.
    fn unescape(text: &str) -> String {
        text.replace("\\040", " ")
            .replace("\\011", "\t")
            .replace("\\012", "\n")
            .replace("\\134", "\\")
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    mod tests {
        use super::*;
        use std::sync::atomic::AtomicUsize;
        use std::sync::{Condvar, Mutex};

        const TABLE: &str = "\
/dev/nvme0n1p2 / ext4 rw,relatime 0 0
proc /proc proc rw 0 0
tmpfs /tmp tmpfs rw 0 0
gdrive: /home/dj/GoogleDrive fuse.rclone rw,nosuid,nodev,relatime,user_id=1000,group_id=1000 0 0
/dev/sda1 /run/media/dj/GIG\\040STICK exfat rw,nosuid,nodev,relatime 0 0
";

        /// A machine whose cloud mount answers only when the test lets it.
        struct Machine {
            asked_of_the_drive: Arc<AtomicUsize>,
            gate: Arc<(Mutex<bool>, Condvar)>,
        }

        impl Machine {
            fn new() -> Self {
                Self {
                    asked_of_the_drive: Arc::default(),
                    gate: Arc::default(),
                }
            }

            fn look(&self) -> Look {
                let asked = Arc::clone(&self.asked_of_the_drive);
                let gate = Arc::clone(&self.gate);
                Arc::new(move |point: &Path| {
                    if point == Path::new("/home/dj/GoogleDrive") {
                        asked.fetch_add(1, Ordering::SeqCst);
                        let mut open = gate.0.lock().unwrap();
                        while !*open {
                            open = gate.1.wait(open).unwrap();
                        }
                    }
                    Some(Space {
                        total: 64_000_000_000,
                        available: 1_000_000,
                        volume_id: "dev:1".into(),
                    })
                })
            }

            fn the_drive_answers(&self) {
                *self.gate.0.lock().unwrap() = true;
                self.gate.1.notify_all();
            }
        }

        fn points(disks: &[Disk]) -> Vec<&str> {
            disks
                .iter()
                .map(|disk| disk.mount_point().to_str().unwrap())
                .collect()
        }

        #[test]
        fn a_mount_that_never_answers_is_reported_and_hides_no_other_disk() {
            let lookout = Lookout::new("test-disks", MOST_OUT);
            let machine = Machine::new();
            let removable = [PathBuf::from("/dev/sda1")];

            let asked = Instant::now();
            let disks = listed(&lookout, TABLE, &removable, &machine.look());
            assert!(
                asked.elapsed() < OTHER_BUDGET * 8,
                "the list took {:?}",
                asked.elapsed()
            );
            assert_eq!(points(disks.list()), ["/", "/run/media/dj/GIG STICK"]);
            assert_eq!(points(disks.not_answering()), ["/home/dj/GoogleDrive"]);
            let stick = &disks.list()[1];
            assert!(stick.is_removable());
            assert_eq!(
                (stick.total_space(), stick.file_system().to_str()),
                (64_000_000_000, Some("exfat"))
            );
            assert_eq!(
                disks.not_answering()[0].file_system().to_str(),
                Some("fuse.rclone")
            );

            // Every later look says the same at once, and asks the silent
            // mount nothing more: one thread is all it ever holds.
            let asked = Instant::now();
            for _ in 0..50 {
                let again = listed(&lookout, TABLE, &removable, &machine.look());
                assert_eq!(points(again.list()), ["/", "/run/media/dj/GIG STICK"]);
                assert_eq!(points(again.not_answering()), ["/home/dj/GoogleDrive"]);
            }
            assert!(
                asked.elapsed() < OTHER_BUDGET,
                "50 looks took {:?}",
                asked.elapsed()
            );
            assert_eq!(machine.asked_of_the_drive.load(Ordering::SeqCst), 1);
            assert_eq!(lookout.out().len(), 1);

            // When it answers after all, that is counted (the watcher then
            // reports a change) and the next look lists it.
            let late = LATE_ANSWERS.load(Ordering::SeqCst);
            machine.the_drive_answers();
            let until = Instant::now() + Duration::from_secs(10);
            while !lookout.out().is_empty() {
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(LATE_ANSWERS.load(Ordering::SeqCst) > late);
            let disks = listed(&lookout, TABLE, &removable, &machine.look());
            assert_eq!(
                points(disks.list()),
                ["/", "/home/dj/GoogleDrive", "/run/media/dj/GIG STICK"]
            );
            assert_eq!(points(disks.not_answering()), [] as [&str; 0]);
        }

        #[test]
        fn the_table_is_read_as_sysinfo_read_it() {
            let found = mounted(TABLE);
            let points: Vec<_> = found.iter().map(|m| m.point.to_str().unwrap()).collect();
            assert_eq!(
                points,
                ["/", "/home/dj/GoogleDrive", "/run/media/dj/GIG STICK"]
            );
            assert_eq!(found[1].device, "gdrive:");
            assert_eq!(found[2].file_system, "exfat");
        }

        #[test]
        fn this_machines_own_disks_are_listed() {
            let disks = Disks::new_with_refreshed_list();
            assert!(disks.list().iter().all(|disk| disk.total_space() > 0));
        }
    }
}
