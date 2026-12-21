//! Free space of the drive holding a folder: models are big, and a download that
//! fills the system drive makes the whole computer struggle.

use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskSpace {
    /// Where the drive is mounted: `C:\` on Windows, `/` or `/home` elsewhere.
    pub mount: PathBuf,
    pub total: u64,
    pub available: u64,
}

/// The drive holding `path` (which may not exist yet), or `None` when it can't be read:
/// a drive that isn't there, or a network folder.
pub fn disk_space(path: &Path) -> Option<DiskSpace> {
    let path = resolved(&std::path::absolute(path).ok()?);
    // Network folders are not in the list of drives: without this, one would be taken
    // for the drive it is mounted on.
    #[cfg(target_os = "linux")]
    if std::fs::read_to_string("/proc/self/mounts").is_ok_and(|mounts| on_network(&mounts, &path)) {
        return None;
    }
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let mounts = disks.list().iter().map(|d| DiskSpace {
        mount: d.mount_point().to_path_buf(),
        total: d.total_space(),
        available: d.available_space(),
    });
    deepest(&path, mounts)
}

/// `path` with its links and junctions followed: a folder of `C:` can really be on `D:`.
/// What doesn't exist yet is kept as written, after the deepest folder that does.
fn resolved(path: &Path) -> PathBuf {
    for folder in path.ancestors() {
        if let Ok(real) = folder.canonicalize() {
            return match path.strip_prefix(folder) {
                Ok(rest) if !rest.as_os_str().is_empty() => real.join(rest),
                _ => real,
            };
        }
    }
    path.to_path_buf()
}

/// Whether the deepest mount holding `path` is a network one, from the text of
/// `/proc/self/mounts` ("device mount-point type options…", spaces written `\\040`).
#[cfg(any(target_os = "linux", test))]
fn on_network(mounts: &str, path: &Path) -> bool {
    const NETWORK: [&str; 8] = ["nfs", "nfs4", "cifs", "smb3", "smbfs", "9p", "fuse.sshfs", "fuse.rclone"];
    mounts
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(' ');
            let mount = fields.nth(1)?.replace("\\040", " ");
            Some((mount, fields.next()?))
        })
        .filter(|(mount, _)| path.starts_with(mount))
        // The last mount on a folder hides the ones before it.
        .max_by_key(|(mount, _)| mount.len())
        .is_some_and(|(_, kind)| NETWORK.contains(&kind))
}

/// Every drive, for choosing where models go. Duplicates (the same drive seen twice)
/// are left out.
pub fn disks() -> Vec<DiskSpace> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let mut list: Vec<DiskSpace> = disks
        .list()
        .iter()
        .filter(|d| d.total_space() > 0)
        .map(|d| DiskSpace {
            mount: d.mount_point().to_path_buf(),
            total: d.total_space(),
            available: d.available_space(),
        })
        .collect();
    list.sort_by(|a, b| a.mount.cmp(&b.mount));
    list.dedup_by(|a, b| a.mount == b.mount);
    list
}

/// The mount point that holds `path` and is the deepest, e.g. `/home` over `/`.
fn deepest(path: &Path, mounts: impl Iterator<Item = DiskSpace>) -> Option<DiskSpace> {
    let path = comparable(path);
    mounts
        .filter(|d| {
            let mount = comparable(&d.mount);
            path == mount || path.starts_with(&format!("{}{}", mount.trim_end_matches(SEPARATORS), MAIN_SEPARATOR))
        })
        .max_by_key(|d| d.mount.as_os_str().len())
}

const SEPARATORS: &[char] = &['/', '\\'];
const MAIN_SEPARATOR: char = std::path::MAIN_SEPARATOR;

/// Paths compare case-insensitively on Windows (`c:\` is `C:\`), without the `\\?\` prefix.
fn comparable(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
        text.replace('/', "\\").to_lowercase()
    } else {
        text.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mount(path: &str, available: u64) -> DiskSpace {
        DiskSpace { mount: PathBuf::from(path), total: 100, available }
    }

    #[cfg(windows)]
    #[test]
    fn the_drive_letter_decides_on_windows() {
        let mounts = || vec![mount(r"C:\", 1), mount(r"D:\", 2)].into_iter();
        let found = deepest(Path::new(r"d:\LampixIA\models"), mounts()).unwrap();
        assert_eq!(found.available, 2);
        let found = deepest(Path::new(r"\\?\C:\Users\me\AppData"), mounts()).unwrap();
        assert_eq!(found.available, 1);
        assert!(deepest(Path::new(r"E:\models"), mounts()).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn the_deepest_mount_wins() {
        let mounts = || vec![mount("/", 1), mount("/home", 2), mount("/homes", 3)].into_iter();
        assert_eq!(deepest(Path::new("/home/me/models"), mounts()).unwrap().available, 2);
        assert_eq!(deepest(Path::new("/var/lib"), mounts()).unwrap().available, 1);
        assert_eq!(deepest(Path::new("/home"), mounts()).unwrap().available, 2);
    }

    #[test]
    fn a_network_folder_is_not_taken_for_the_drive_under_it() {
        let mounts = "/dev/sda2 / ext4 rw 0 0\n\
                      nas:/data /mnt/my\\040nas nfs4 rw 0 0\n\
                      /dev/sdb1 /mnt/usb ext4 rw 0 0\n";
        assert!(on_network(mounts, Path::new("/mnt/my nas/models")));
        assert!(!on_network(mounts, Path::new("/mnt/usb/models")));
        assert!(!on_network(mounts, Path::new("/home/me")));
        assert!(!on_network("", Path::new("/home/me")));
    }

    #[test]
    fn a_folder_that_does_not_exist_yet_keeps_its_name() {
        let here = std::env::current_dir().unwrap();
        let real = here.canonicalize().unwrap();
        assert_eq!(resolved(&here.join("not-there").join("yet")), real.join("not-there").join("yet"));
        assert_eq!(resolved(&here), real);
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn a_link_leads_to_the_drive_it_points_to() {
        let base = std::env::temp_dir().join(format!("lampix-disk-{}", std::process::id()));
        let (real, link) = (base.join("real"), base.join("link"));
        std::fs::create_dir_all(&real).unwrap();
        // A junction on Windows: unlike a symbolic link, it needs no special right.
        #[cfg(windows)]
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([&link, &real])
            .output()
            .is_ok_and(|output| output.status.success());
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&real, &link).is_ok();
        assert!(made, "the link is made");
        let found = resolved(&link.join("models"));
        let expected = real.canonicalize().unwrap().join("models");
        let _ = std::fs::remove_dir(&link).or_else(|_| std::fs::remove_file(&link));
        std::fs::remove_dir_all(&base).unwrap();
        assert_eq!(found, expected);
    }

    #[test]
    fn this_machine_has_a_drive_for_the_current_folder() {
        let here = std::env::current_dir().unwrap();
        let space = disk_space(&here).expect("the current folder is on a drive");
        assert!(space.total > 0);
        assert!(!disks().is_empty());
    }
}
