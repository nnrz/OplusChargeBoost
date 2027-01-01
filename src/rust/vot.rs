// SPDX-License-Identifier: GPL-2.0-only
// Runtime discovery of the Oplus user-vote interface. Older 5.15 vendor
// chargers expose `oplus-votable` through debugfs; newer ones use procfs.
// Discovery is strictly read-only (stat + mountinfo only). Every writer
// must validate the selected root through `ready_root` before touching it.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

pub const NODE_FILES: [&str; 3] = ["status", "force_val", "force_active"];
pub const PROC_VOTABLE: &str = "/proc/oplus-votable";
pub const MOUNTINFO: &str = "/proc/self/mountinfo";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoterBackend {
    Procfs,
    Debugfs,
    Explicit,
}

impl VoterBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Procfs => "procfs",
            Self::Debugfs => "debugfs",
            Self::Explicit => "explicit",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateState {
    Ready,
    Missing,
    NotDirectory,
    ReadOnly,
    UnknownMount,
    Uninspectable,
}

impl CandidateState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Missing => "missing",
            Self::NotDirectory => "not-a-directory",
            Self::ReadOnly => "read-only",
            Self::UnknownMount => "unknown-mount",
            Self::Uninspectable => "uninspectable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugfsMount {
    pub path: PathBuf,
    pub read_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoterCandidate {
    pub path: PathBuf,
    pub backend: VoterBackend,
    pub mount_read_only: bool,
    pub mount_known: bool,
    pub state: CandidateState,
    /// True for the A17 debugfs `battery_debug/votables` view. It is safe for
    /// Mode A1 shutdown-voltage control but must not satisfy the full voter
    /// capability gate (which keeps the 5.15 A17 direct-cap route intact).
    pub uv_only: bool,
}

impl VoterCandidate {
    pub fn is_ready(&self) -> bool {
        self.state == CandidateState::Ready
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoterRoot {
    pub path: PathBuf,
    pub backend: VoterBackend,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoterSelection {
    pub explicit: bool,
    pub selected: Option<VoterRoot>,
    pub candidates: Vec<VoterCandidate>,
    pub debugfs_mounts: Vec<DebugfsMount>,
    pub mountinfo_error: Option<String>,
    /// Mount table observed by discovery. Re-read by `ready_root` so a mount
    /// changed to read-only or unmounted after selection cannot keep writes open.
    pub mountinfo_path: Option<PathBuf>,
}

impl VoterSelection {
    /// Returns the selected root only when it still matches the active path and
    /// its mount is known writable. Calling this before every voter write keeps
    /// a bad config override or a hot-unplugged debugfs mount fail-closed.
    pub fn ready_root<'a>(&'a self, current: &'a Path) -> Option<&'a Path> {
        let selected = self.selected.as_ref()?;
        if selected.path != current {
            return None;
        }
        let candidate = self.candidates.iter().find(|c| c.path == selected.path)?;
        if candidate.backend != selected.backend {
            return None;
        }
        if !candidate.is_ready() || candidate.mount_read_only || !selected.path.is_dir() {
            return None;
        }
        if let Some(mountinfo_path) = &self.mountinfo_path {
            let mounts = read_mountinfo(mountinfo_path).ok()?;
            let live = inspect_candidate(selected.path.clone(), selected.backend, &mounts);
            if live.state != CandidateState::Ready {
                return None;
            }
            if selected.backend == VoterBackend::Debugfs {
                // An unmounted debugfs root can leave its directory behind under
                // the parent filesystem. Require the live deepest covering mount
                // to still be a writable debugfs mount.
                let deepest = mounts
                    .iter()
                    .filter(|m| selected.path.starts_with(&m.target))
                    .map(|m| m.target.as_os_str().len())
                    .max()?;
                let debugfs_deepest = mounts.iter().any(|m| {
                    m.target.as_os_str().len() == deepest
                        && selected.path.starts_with(&m.target)
                        && m.fs_type == "debugfs"
                });
                let conflict = mounts.iter().any(|m| {
                    m.target.as_os_str().len() == deepest
                        && selected.path.starts_with(&m.target)
                        && (m.fs_type != "debugfs" || m.read_only)
                });
                if !debugfs_deepest || conflict {
                    return None;
                }
            }
        }
        Some(&selected.path)
    }

    pub fn mode_str(&self) -> &'static str {
        if self.explicit { "explicit" } else { "auto" }
    }

    pub fn selected_str(&self) -> String {
        self.selected.as_ref().map_or_else(
            || "none".to_string(),
            |root| format!("{} ({})", root.path.display(), root.backend.as_str()),
        )
    }

    #[cfg(test)]
    pub fn pinned(path: &Path) -> Self {
        Self {
            explicit: true,
            selected: Some(VoterRoot { path: path.to_path_buf(), backend: VoterBackend::Explicit }),
            candidates: vec![VoterCandidate {
                path: path.to_path_buf(),
                backend: VoterBackend::Explicit,
                mount_read_only: false,
                mount_known: true,
                state: CandidateState::Ready,
                uv_only: false,
            }],
            debugfs_mounts: Vec::new(),
            mountinfo_error: None,
            mountinfo_path: None,
        }
    }
}

struct MountEntry {
    target: PathBuf,
    fs_type: String,
    read_only: bool,
}

fn decode_mountinfo(raw: &str) -> PathBuf {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let digits = &bytes[i + 1..i + 4];
            if digits.iter().all(|b| (b'0'..=b'7').contains(b)) {
                let value = (digits[0] - b'0') * 64 + (digits[1] - b'0') * 8 + (digits[2] - b'0');
                out.push(value);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    PathBuf::from(OsString::from_vec(out))
}

fn parse_mountinfo_line(line: &str) -> Option<MountEntry> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 10 {
        return None;
    }
    let sep = fields.iter().enumerate().skip(6).find(|(_, field)| **field == "-")?.0;
    let fs_type = *fields.get(sep + 1)?;
    let read_only = fields[5].split(',').any(|opt| opt == "ro");
    Some(MountEntry { target: decode_mountinfo(fields[4]), fs_type: fs_type.to_string(), read_only })
}

fn read_mountinfo(path: &Path) -> Result<Vec<MountEntry>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    Ok(text.lines().filter_map(parse_mountinfo_line).collect())
}

fn covering_mount(path: &Path, mounts: &[MountEntry]) -> Option<(bool, bool)> {
    let mut best_len = 0usize;
    let mut found = false;
    let mut read_only = false;
    for mount in mounts {
        if path.starts_with(&mount.target) {
            let len = mount.target.as_os_str().len();
            if len > best_len {
                best_len = len;
                found = true;
                read_only = mount.read_only;
            } else if len == best_len {
                // Duplicate mountinfo entries at the same target: `ro` wins.
                read_only |= mount.read_only;
            }
        }
    }
    if !found { None } else { Some((true, read_only)) }
}

fn inspect_candidate(path: PathBuf, backend: VoterBackend, mounts: &[MountEntry]) -> VoterCandidate {
    let mount = covering_mount(&path, mounts);
    let mount_known = mount.is_some();
    let mount_read_only = mount.is_some_and(|(_, ro)| ro);
    let state = match fs::metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => CandidateState::Missing,
        Err(_) => CandidateState::Uninspectable,
        Ok(meta) if !meta.is_dir() => CandidateState::NotDirectory,
        Ok(_) if !mount_known => CandidateState::UnknownMount,
        Ok(_) if mount_read_only => CandidateState::ReadOnly,
        Ok(_) => CandidateState::Ready,
    };
    VoterCandidate { path, backend, mount_read_only, mount_known, state, uv_only: false }
}

fn debugfs_mounts(mounts: &[MountEntry]) -> Vec<DebugfsMount> {
    let mut order: Vec<DebugfsMount> = Vec::new();
    let mut index: HashMap<PathBuf, usize> = HashMap::new();
    for mount in mounts.iter().filter(|m| m.fs_type == "debugfs") {
        if let Some(&at) = index.get(&mount.target) {
            // Conflicting duplicate entries are conservatively read-only.
            order[at].read_only |= mount.read_only;
        } else {
            index.insert(mount.target.clone(), order.len());
            order.push(DebugfsMount { path: mount.target.clone(), read_only: mount.read_only });
        }
    }
    order
}

pub fn discover(explicit: Option<&Path>, proc_candidate: &Path, mountinfo_path: &Path) -> VoterSelection {
    let (mounts, mountinfo_error) = match read_mountinfo(mountinfo_path) {
        Ok(mounts) => (mounts, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let mut candidates = Vec::new();
    let mut seen = Vec::new();
    let mut push = |path: PathBuf, backend: VoterBackend, uv_only: bool| {
        if !seen.contains(&path) {
            seen.push(path.clone());
            let mut candidate = inspect_candidate(path, backend, &mounts);
            candidate.uv_only = uv_only;
            candidates.push(candidate);
        }
    };
    if let Some(path) = explicit {
        push(path.to_path_buf(), VoterBackend::Explicit, false);
    } else {
        // procfs is the preferred backend; legacy debugfs mounts follow in
        // mountinfo order. The actual selection still requires capability checks.
        push(proc_candidate.to_path_buf(), VoterBackend::Procfs, false);
        for mount in &mounts {
            if mount.fs_type == "debugfs" {
                push(mount.target.join("oplus-votable"), VoterBackend::Debugfs, false);
                // Android 17 / 5.15 exposes the OPlus votable debug view under
                // battery_debug/votables instead of the legacy oplus-votable name.
                // Keep it UV-only so a partial debug view cannot flip the A17
                // direct-cap route into the full closed-loop voter route.
                push(mount.target.join("battery_debug/votables"), VoterBackend::Debugfs, true);
            }
        }
    }
    VoterSelection {
        explicit: explicit.is_some(),
        selected: None,
        candidates,
        debugfs_mounts: debugfs_mounts(&mounts),
        mountinfo_error,
        mountinfo_path: Some(mountinfo_path.to_path_buf()),
    }
}

pub fn missing_node_files(root: &Path, node: &str) -> Vec<&'static str> {
    let dir = root.join(node);
    NODE_FILES.iter().copied().filter(|file| !dir.join(file).is_file()).collect()
}

/// A control node is usable only with all three voter files. Never probe by
/// reading `status` or writing a test value: discovery stays read-only.
pub fn control_node_ready(root: &Path, node: &str) -> bool {
    root.join(node).is_dir() && missing_node_files(root, node).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SERIAL: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = SERIAL.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("opluschargeboost-vot-{}-{}-{}", tag, std::process::id(), n));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn mountinfo_parses_escape_ro_and_optional_fields() {
        let line = "42 1 0:20 / /mnt/my\\040debug\\134root rw,relatime shared:1 - debugfs debugfs ro,size=1M";
        let entry = parse_mountinfo_line(line).unwrap();
        assert_eq!(entry.target, PathBuf::from("/mnt/my debug\\root"));
        assert_eq!(entry.fs_type, "debugfs");
        assert!(!entry.read_only);
        let ro_line = "42 1 0:20 / /sys/kernel/debug ro,nosuid shared:1 - debugfs debugfs rw";
        assert!(parse_mountinfo_line(ro_line).unwrap().read_only);
        assert!(parse_mountinfo_line("not a valid mount line").is_none());
    }

    #[test]
    fn auto_discovery_prefers_proc_and_skips_ro_debugfs() {
        let root = temp_dir("discover");
        let proc_vot = root.join("proc-vot");
        let dbg = root.join("debug fs");
        fs::create_dir_all(&proc_vot).unwrap();
        fs::create_dir_all(dbg.join("oplus-votable")).unwrap();
        fs::create_dir_all(dbg.join("battery_debug/votables")).unwrap();
        let mountinfo = root.join("mountinfo");
        let text = format!(
            "1 0 1:1 / / rw - ext4 /dev/root rw\n1 0 1:1 / {} rw - debugfs debugfs rw\n1 0 1:1 / {} ro - debugfs debugfs ro\n1 0 1:1 / {} rw - debugfs debugfs rw\n",
            dbg.display().to_string().replace(' ', "\\040"),
            dbg.display().to_string().replace(' ', "\\040"),
            dbg.display().to_string().replace(' ', "\\040"),
        );
        fs::write(&mountinfo, text).unwrap();
        let sel = discover(None, &proc_vot, &mountinfo);
        assert!(!sel.explicit);
        assert!(sel.mountinfo_error.is_none());
        assert_eq!(sel.candidates.len(), 3);
        assert_eq!(sel.candidates[0].backend, VoterBackend::Procfs);
        assert!(sel.candidates[0].is_ready());
        assert_eq!(sel.candidates[1].path, dbg.join("oplus-votable"));
        assert_eq!(sel.candidates[1].state, CandidateState::ReadOnly);
        assert!(!sel.candidates[1].uv_only);
        assert_eq!(sel.candidates[2].path, dbg.join("battery_debug/votables"));
        assert_eq!(sel.candidates[2].state, CandidateState::ReadOnly);
        assert!(sel.candidates[2].uv_only);
        assert_eq!(sel.debugfs_mounts.len(), 1);
        assert!(sel.debugfs_mounts[0].read_only);
        let explicit = discover(Some(&dbg.join("oplus-votable")), &proc_vot, &mountinfo);
        assert_eq!(explicit.candidates.len(), 1);
        assert_eq!(explicit.candidates[0].state, CandidateState::ReadOnly);
    }

    #[test]
    fn node_requires_all_three_regular_files() {
        let root = temp_dir("nodes");
        let node = root.join("FV_MAX");
        fs::create_dir_all(&node).unwrap();
        fs::write(node.join("force_val"), "0").unwrap();
        fs::write(node.join("status"), "0").unwrap();
        assert!(!control_node_ready(&root, "FV_MAX"));
        assert_eq!(missing_node_files(&root, "FV_MAX"), vec!["force_active"]);
        fs::write(node.join("force_active"), "0").unwrap();
        assert!(control_node_ready(&root, "FV_MAX"));
        fs::remove_file(node.join("status")).unwrap();
        assert!(!control_node_ready(&root, "FV_MAX"));
        assert_eq!(missing_node_files(&root, "CHG_DISABLE"), NODE_FILES.to_vec());
    }

    #[test]
    fn ready_root_rejects_path_override_readonly_or_vanished_dir() {
        let root = temp_dir("gate");
        let vot = root.join("vot");
        fs::create_dir_all(&vot).unwrap();
        let sel = VoterSelection::pinned(&vot);
        assert_eq!(sel.ready_root(&vot), Some(vot.as_path()));
        assert_eq!(sel.ready_root(&root.join("other")), None);
        let mut readonly = sel.clone();
        readonly.candidates[0].mount_read_only = true;
        assert_eq!(readonly.ready_root(&vot), None);
        fs::remove_dir_all(&vot).unwrap();
        assert_eq!(sel.ready_root(&vot), None);
    }

    #[test]
    fn missing_or_unrelated_mountinfo_is_unknown_mount_not_ready() {
        let root = temp_dir("unknown-mount");
        let vot = root.join("proc-vot");
        fs::create_dir_all(&vot).unwrap();
        let mountinfo = root.join("mountinfo");

        // Missing/unreadable mountinfo records an error and cannot prove a
        // writable mount even though the directory exists.
        let missing = discover(None, &vot, &mountinfo);
        assert!(missing.mountinfo_error.is_some());
        assert_eq!(missing.candidates.len(), 1);
        assert_eq!(missing.candidates[0].state, CandidateState::UnknownMount);
        assert!(!missing.candidates[0].mount_known);
        let mut forced = missing.clone();
        forced.selected = Some(VoterRoot { path: vot.clone(), backend: VoterBackend::Procfs });
        assert_eq!(forced.ready_root(&vot), None);

        // A readable mountinfo with no covering mount is equally fail-closed.
        fs::write(&mountinfo, "1 0 1:1 / /unrelated rw shared:1 - ext4 /dev/root rw\n").unwrap();
        let unrelated = discover(None, &vot, &mountinfo);
        assert!(unrelated.mountinfo_error.is_none());
        assert_eq!(unrelated.candidates[0].state, CandidateState::UnknownMount);
        let mut forced = unrelated.clone();
        forced.selected = Some(VoterRoot { path: vot.clone(), backend: VoterBackend::Procfs });
        assert_eq!(forced.ready_root(&vot), None);
        let explicit = discover(Some(&vot), &vot, &mountinfo);
        assert_eq!(explicit.candidates.len(), 1);
        assert_eq!(explicit.candidates[0].state, CandidateState::UnknownMount);
        assert!(explicit.selected.is_none());

        // Only a known covering read-write mount makes the root ready.
        fs::write(&mountinfo, "1 0 1:1 / / rw shared:1 - ext4 /dev/root rw\n").unwrap();
        let ready = discover(None, &vot, &mountinfo);
        assert_eq!(ready.candidates[0].state, CandidateState::Ready);
        let mut ready = ready;
        ready.selected = Some(VoterRoot { path: vot.clone(), backend: VoterBackend::Procfs });
        assert_eq!(ready.ready_root(&vot), Some(vot.as_path()));
        fs::write(&mountinfo, "1 0 1:1 / / ro shared:1 - ext4 /dev/root ro\n").unwrap();
        let ro = discover(None, &vot, &mountinfo);
        assert_eq!(ro.candidates[0].state, CandidateState::ReadOnly);
        let _ = fs::remove_dir_all(&root);
    }
}
