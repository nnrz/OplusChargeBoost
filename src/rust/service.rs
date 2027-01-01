// SPDX-License-Identifier: GPL-2.0-only
// Boot-time daemon service, post-fs-data cleanup, insmod crash-loop guard & uninstall lifecycle.
// Architecture inspired by mingzun09/op13-cvchg (GPL-2.0-only).

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use crate::config::{conf_write_default_for_policy, load_config_and_policy, Config};
use crate::control::read_effective_temp_bounds;
use crate::device::{
    a17_direct_hook_ready, a17_direct_stat, a17_full_guard_requested, a17_full_stat,
    platform_preflight, select_ko_for_kernel, DevicePolicy, KoSelection, PlatformCaps, PlatformRoute,
};
use crate::generic::{
    apply_generic_cap_step, discover_generic, read_generic_telemetry, restore_generic_cap,
    GenericGateInput,
};
use crate::netlink::wait_for_charger;
use crate::session_log::{SessionCsvLogger, SessionSample};
use crate::sys::{
    chmod_mode, classify_module_argv, clear_all_forces, clear_control_forces, clear_kernel_hooks,
    opluschargeboost_loaded, find_cmd, find_module_pids, format_ymd_hms, ht_hold_clear, ht_hold_exists,
    ht_hold_is_active, ht_hold_set, kill_module_procs, loaded_ko_abi, other_service_running,
    pid_alive, read_battery_log, read_proc_argv, read_trimmed, refresh_local_tz_offset,
    shell_temp_inject_clear, sync_plc_force_buck, sync_protocol_disables,
    write_atomic, SysEnv, EXPECTED_KO_ABI,
};

const KEEP_LOG: usize = 2;
const LOG_MAX_BYTES: u64 = 524_288;
#[cfg(target_os = "linux")]
use crate::sys::send_signal;

static SVC_STOP: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
const SIG_IGN: usize = 1;
#[cfg(target_os = "linux")]
const SIGHUP: i32 = 1;
#[cfg(target_os = "linux")]
const SIGINT: i32 = 2;
#[cfg(target_os = "linux")]
const SIGPIPE: i32 = 13;
#[cfg(target_os = "linux")]
const SIGTERM: i32 = 15;

#[cfg(target_os = "linux")]
extern "C" {
    fn signal(sig: i32, handler: usize) -> usize;
    fn setsid() -> i32;
}

#[cfg(target_os = "linux")]
extern "C" fn handle_svc_signal(_sig: i32) {
    SVC_STOP.store(true, Ordering::SeqCst);
}

#[cfg(target_os = "linux")]
fn init_service_process(create_new_session: bool) {
    SVC_STOP.store(false, Ordering::SeqCst);
    unsafe {
        if create_new_session {
            let _ = setsid();
        }
        signal(SIGHUP, SIG_IGN);
        signal(SIGPIPE, SIG_IGN);
        signal(SIGINT, handle_svc_signal as *const () as usize);
        signal(SIGTERM, handle_svc_signal as *const () as usize);
    }
}

#[cfg(not(target_os = "linux"))]
fn init_service_process(_create_new_session: bool) {
    SVC_STOP.store(false, Ordering::SeqCst);
}

fn sleep_stop_aware(ms: u64) {
    let mut rem = ms;
    while rem > 0 && !SVC_STOP.load(Ordering::Relaxed) {
        let step = rem.min(200);
        thread::sleep(Duration::from_millis(step));
        rem -= step;
    }
}

/// Wait for a spawned child process (such as `opluschargeboost wait`) while polling `stop_flag` every 200ms.
/// When `stop_flag` trips (e.g. `SIGTERM` to service), immediately forwards `SIGTERM` to the child
/// and reaps it cleanly (with `SIGKILL` fallback after 2s) so daemon shutdown never hangs.
pub fn wait_child_interruptible(child: &mut std::process::Child, stop_flag: &AtomicBool) -> i32 {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code().unwrap_or(-1),
            Ok(None) => {}
            Err(_) => return -1,
        }
        if stop_flag.load(Ordering::Relaxed) {
            let pid = child.id();
            #[cfg(target_os = "linux")]
            let _ = send_signal(pid, SIGTERM);
            #[cfg(not(target_os = "linux"))]
            {
                let _ = pid;
                let _ = child.kill();
            }

            for _ in 0..20 {
                match child.try_wait() {
                    Ok(Some(status)) => return status.code().unwrap_or(-1),
                    Ok(None) => thread::sleep(Duration::from_millis(100)),
                    Err(_) => return -1,
                }
            }
            let _ = child.kill();
            return child.wait().map(|s| s.code().unwrap_or(-1)).unwrap_or(-1);
        }
        thread::sleep(Duration::from_millis(200));
    }
}

fn append_log(log_path: &Path, msg: &str) {
    if let Some(p) = log_path.parent() {
        let _ = fs::create_dir_all(p);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(f, "[{}] {}", format_ymd_hms(), msg);
    }
}

fn rotate_log(log_path: &Path) {
    let prev_legacy = PathBuf::from(format!("{}.prev", log_path.display()));
    let _ = fs::remove_file(prev_legacy);
    if log_path.is_file() {
        for idx in (2..=KEEP_LOG).rev() {
            let src = PathBuf::from(format!("{}.{}", log_path.display(), idx - 1));
            let dst = PathBuf::from(format!("{}.{}", log_path.display(), idx));
            if src.is_file() {
                let _ = fs::rename(&src, &dst);
            }
        }
        let dst1 = PathBuf::from(format!("{}.1", log_path.display()));
        let _ = fs::rename(log_path, dst1);
    }
}

fn rotate_log_if_large(log_path: &Path) {
    if let Ok(meta) = fs::metadata(log_path) {
        if meta.len() >= LOG_MAX_BYTES {
            let sz = meta.len();
            rotate_log(log_path);
            append_log(
                log_path,
                &format!(
                    "log rotated (size={}B >= {}B, keep 3 copies)",
                    sz, LOG_MAX_BYTES
                ),
            );
        }
    }
}

/// Build an insmod crash-guard signature from (ko_size, ko_mtime, kernel_osrelease).
pub fn ko_guard_signature(ko_path: &Path, osrel: &str) -> String {
    let ko_meta = fs::metadata(ko_path).ok();
    let ko_len = ko_meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let ko_mtime = ko_meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}:{}:{}", ko_len, ko_mtime, osrel.trim())
}

/// Returns true if a previous boot panicked inside insmod for this exact (ko + kernel) signature.
pub fn should_skip_insmod(guard_file: &Path, sig: &str) -> bool {
    if sig.is_empty() {
        return false;
    }
    read_trimmed(guard_file)
        .map(|prev| !prev.is_empty() && prev == sig)
        .unwrap_or(false)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum KoLoadPlan {
    AlreadyCurrent(i64),
    HotReplace {
        loaded_abi: Option<i64>,
        selection: KoSelection,
    },
    FreshLoad(KoSelection),
    KeepStale {
        loaded_abi: Option<i64>,
        reason: &'static str,
    },
}

/// Decide whether to keep, hot-replace (`rmmod` + `insmod`), or fresh-load `opluschargeboost.ko`.
/// Hot-replace only runs when an older/ABI-mismatched `.ko` is resident (e.g. after soft reboot),
/// no controller is actively running, a matching `.ko` exists on disk, and the crash-loop guard
/// has not blocked that candidate.
pub(crate) fn plan_ko_load(env: &SysEnv, osrel: &str, ctl_running: bool) -> KoLoadPlan {
    let sel = select_ko_for_kernel(&env.mod_dir, osrel);
    if !opluschargeboost_loaded(env) {
        return KoLoadPlan::FreshLoad(sel);
    }
    let loaded = loaded_ko_abi(env);
    if loaded == Some(EXPECTED_KO_ABI) {
        return KoLoadPlan::AlreadyCurrent(EXPECTED_KO_ABI);
    }
    if ctl_running {
        return KoLoadPlan::KeepStale {
            loaded_abi: loaded,
            reason: "controller_running",
        };
    }
    let ko_path = match &sel {
        KoSelection::MatchedKmi { path, .. } | KoSelection::LegacyFallback { path } => path,
        KoSelection::MajorMismatch { .. } | KoSelection::NoneAvailable { .. } => {
            return KoLoadPlan::KeepStale {
                loaded_abi: loaded,
                reason: "no_replacement_ko",
            };
        }
    };
    let ko_sig = ko_guard_signature(ko_path, osrel);
    if should_skip_insmod(&env.ko_guard_file(), &ko_sig) {
        return KoLoadPlan::KeepStale {
            loaded_abi: loaded,
            reason: "insmod_guard",
        };
    }
    KoLoadPlan::HotReplace {
        loaded_abi: loaded,
        selection: sel,
    }
}

fn try_rmmod_opluschargeboost(env: &SysEnv, log_path: &Path) -> bool {
    let rmmod_cmd = find_cmd("rmmod");
    for attempt in 0..2 {
        let out = Command::new(&rmmod_cmd).arg("opluschargeboost").output();
        match out {
            Ok(o) => {
                let err = String::from_utf8_lossy(&o.stderr);
                if !err.trim().is_empty() {
                    append_log(log_path, &format!("rmmod stderr: {}", err.trim()));
                }
            }
            Err(e) => {
                append_log(log_path, &format!("rmmod exec error: {}", e));
            }
        }
        if !opluschargeboost_loaded(env) {
            return true;
        }
        if attempt == 0 {
            thread::sleep(Duration::from_millis(500));
        }
    }
    !opluschargeboost_loaded(env)
}

fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = true;
    for ch in raw.chars() {
        let c = if ch == '\r' || ch == '\n' || ch == '\t' || ch.is_control() {
            ' '
        } else {
            ch
        };
        if c == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(c);
            prev_space = false;
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    out.trim().to_string()
}

fn is_sensitive_dmesg_line(line: &str) -> bool {
    let low = line.to_ascii_lowercase();
    low.contains("command line:") || low.contains("serialno=") || low.contains("androidboot.")
}

fn extract_after_token<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    let idx = line.find(marker)?;
    let rest = line[idx + marker.len()..].trim_start();
    let tok = rest.split_whitespace().next()?;
    let cleaned = tok.trim_matches(|c: char| matches!(c, ':' | ',' | ';' | '(' | ')' | '\'' | '"'));
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Pure classifier mapping `insmod` stderr + kernel `dmesg` tail into `(code, human_reason)`.
/// Inspects sanitized `opluschargeboost`-related `dmesg` tail lines first, then falls back to `stderr`.
pub(crate) fn classify_insmod_error(
    stderr: &str,
    dmesg_tail: &str,
    osrel: &str,
) -> (&'static str, String) {
    let all_clean: Vec<&str> = dmesg_tail
        .lines()
        .filter(|l| !is_sensitive_dmesg_line(l))
        .collect();
    let has_opluschargeboost = all_clean
        .iter()
        .any(|l| l.to_ascii_lowercase().contains("opluschargeboost"));
    let mut dm_lines: Vec<&str> = Vec::new();
    if has_opluschargeboost {
        for (idx, line) in all_clean.iter().enumerate() {
            let is_opluschargeboost = line.to_ascii_lowercase().contains("opluschargeboost");
            let is_adj_prot = line.contains("Protected symbol:")
                && ((idx > 0 && all_clean[idx - 1].to_ascii_lowercase().contains("opluschargeboost"))
                    || (idx + 1 < all_clean.len()
                        && all_clean[idx + 1].to_ascii_lowercase().contains("opluschargeboost")));
            if is_opluschargeboost || is_adj_prot {
                dm_lines.push(line);
            }
        }
        if dm_lines.len() > 16 {
            dm_lines.drain(0..dm_lines.len() - 16);
        }
    }

    let osrel_clean = sanitize_single_line(osrel, 64);
    let kern_tag = if osrel_clean.is_empty() {
        "unknown"
    } else {
        osrel_clean.as_str()
    };

    if dm_lines
        .iter()
        .any(|l| l.contains("disagrees about version of symbol module_layout"))
    {
        return (
            "kmi_layout_mismatch",
            format!(
                "module_layout CRC mismatch (KMI/kernel tree mismatch, kernel={})",
                kern_tag
            ),
        );
    }

    if dm_lines
        .iter()
        .any(|l| l.contains("Protected symbol:") || l.contains("Unknown symbol"))
    {
        let mut unknown_syms: BTreeSet<&str> = BTreeSet::new();
        let mut protected_syms: BTreeSet<&str> = BTreeSet::new();
        for line in &dm_lines {
            if let Some(sym) = extract_after_token(line, "Unknown symbol ") {
                if unknown_syms.len() < 8 {
                    unknown_syms.insert(sym);
                }
            }
            if let Some(sym) = extract_after_token(line, "Protected symbol:") {
                if protected_syms.len() < 8 {
                    protected_syms.insert(sym);
                }
            }
        }
        let mut parts = Vec::new();
        if !protected_syms.is_empty() {
            let joined: Vec<&str> = protected_syms.into_iter().collect();
            parts.push(format!("protected=[{}]", joined.join(",")));
        }
        if !unknown_syms.is_empty() {
            let joined: Vec<&str> = unknown_syms.into_iter().collect();
            parts.push(format!("unknown=[{}]", joined.join(",")));
        }
        let detail = if parts.is_empty() {
            "missing or protected kernel symbol (see dmesg)".to_string()
        } else {
            format!("non-KMI symbol unavailable ({})", parts.join(" "))
        };
        return (
            "missing_or_protected_symbol",
            sanitize_single_line(&detail, 200),
        );
    }

    if let Some(vm_line) = dm_lines.iter().rev().find(|l| l.contains("version magic")) {
        let snippet = sanitize_single_line(vm_line, 120);
        return (
            "vermagic_mismatch",
            sanitize_single_line(
                &format!("vermagic mismatch (kernel={}; {})", kern_tag, snippet),
                200,
            ),
        );
    }

    if dm_lines
        .iter()
        .any(|l| l.contains("disagrees about version of symbol"))
    {
        let mut syms: BTreeSet<&str> = BTreeSet::new();
        for line in &dm_lines {
            if let Some(sym) = extract_after_token(line, "disagrees about version of symbol ") {
                if syms.len() < 6 {
                    syms.insert(sym);
                }
            }
        }
        let detail = if syms.is_empty() {
            format!(
                "symbol CRC mismatch (page size or kernel tree mismatch, kernel={})",
                kern_tag
            )
        } else {
            let joined: Vec<&str> = syms.into_iter().collect();
            format!(
                "symbol CRC mismatch ([{}], page size or kernel tree mismatch, kernel={})",
                joined.join(","),
                kern_tag
            )
        };
        return ("symbol_crc_mismatch", sanitize_single_line(&detail, 200));
    }

    let stderr_low = stderr.to_ascii_lowercase();
    if stderr_low.contains("exec format error") || stderr_low.contains("invalid module format") {
        return (
            "invalid_format",
            format!(
                "invalid module format / Exec format error (likely 4K/16K page size mismatch, kernel={})",
                kern_tag
            ),
        );
    }
    if stderr_low.contains("permission denied") || stderr_low.contains("required key not available")
    {
        return (
            "permission_or_sig",
            "kernel rejected module load (permission, signature, or protected symbol)".to_string(),
        );
    }
    if stderr_low.contains("file exists") {
        return (
            "already_loaded",
            "opluschargeboost kernel module is already loaded".to_string(),
        );
    }

    let clean_err = sanitize_single_line(stderr, 160);
    if clean_err.is_empty() {
        (
            "unknown",
            "insmod failed with no stderr output (check dmesg)".to_string(),
        )
    } else {
        ("unknown", clean_err)
    }
}

fn read_dmesg_opluschargeboost_tail() -> String {
    let dmesg_cmd = find_cmd("dmesg");
    let Ok(out) = Command::new(&dmesg_cmd).output() else {
        return String::new();
    };
    if !out.status.success() {
        return String::new();
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = raw.lines().collect();
    let mut matched: Vec<&str> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        if is_sensitive_dmesg_line(line) {
            continue;
        }
        let is_opluschargeboost = line.to_ascii_lowercase().contains("opluschargeboost");
        let is_adj_prot = line.contains("Protected symbol:")
            && ((idx > 0 && lines[idx - 1].to_ascii_lowercase().contains("opluschargeboost"))
                || (idx + 1 < lines.len()
                    && lines[idx + 1].to_ascii_lowercase().contains("opluschargeboost")));
        if is_opluschargeboost || is_adj_prot {
            matched.push(line);
        }
    }
    let start = matched.len().saturating_sub(16);
    let mut buf = String::new();
    for l in &matched[start..] {
        if buf.len() + l.len() + 1 > 4096 {
            break;
        }
        buf.push_str(l);
        buf.push('\n');
    }
    buf
}

pub(crate) fn record_ko_last_err(env: &SysEnv, code: &str, reason: &str) {
    let line = sanitize_single_line(&format!("{}: {}", code, reason), 240);
    let _ = write_atomic(
        &env.ko_last_err_file(),
        &format!("{}\n", line),
        0o644,
        false,
    );
}

pub(crate) fn clear_ko_last_err(env: &SysEnv) {
    let _ = fs::remove_file(env.ko_last_err_file());
}

/// Tighten `/sys/module/opluschargeboost` and `/sys/module/opluschargeboost/parameters` permissions to `0700`
/// so non-root apps cannot enumerate or stat kernel hook parameters (root daemon & WebUI ksu.exec unaffected).
pub(crate) fn harden_ko_sysfs_dir(env: &SysEnv) {
    if env.dry_run {
        return;
    }
    if env.opluschargeboost_param_dir.is_dir() {
        chmod_mode(&env.opluschargeboost_param_dir, 0o700);
        if env.opluschargeboost_param_dir.file_name().and_then(|n| n.to_str()) == Some("parameters") {
            if let Some(mod_dir) = env.opluschargeboost_param_dir.parent() {
                if mod_dir.is_dir() {
                    chmod_mode(mod_dir, 0o700);
                }
            }
        }
    }
}

fn run_insmod_with_guard(
    env: &SysEnv,
    log_path: &Path,
    osrel: &str,
    path: &Path,
    kmi: Option<&str>,
) {
    let ko_guard = env.ko_guard_file();
    let ko_sig = ko_guard_signature(path, osrel);
    if should_skip_insmod(&ko_guard, &ko_sig) {
        if let Some(k) = kmi {
            append_log(
                log_path,
                &format!(
                    "skipping insmod {} (kmi={}): previous boot did not return from insmod ({}); running in userspace-only mode",
                    path.display(),
                    k,
                    ko_sig
                ),
            );
        } else {
            append_log(
                log_path,
                &format!(
                    "skipping insmod opluschargeboost.ko: previous boot did not return from insmod ({}); running in userspace-only mode (delete {} or update module/kernel to retry)",
                    ko_sig,
                    ko_guard.display()
                ),
            );
        }
        return;
    }

    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&ko_guard)
    {
        let _ = writeln!(f, "{}", ko_sig);
        let _ = f.sync_all();
    }

    let (rc, stderr_str) = match Command::new(find_cmd("insmod")).arg(path).output() {
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).into_owned();
            if !err.trim().is_empty() {
                append_log(log_path, &format!("insmod stderr: {}", err.trim()));
            }
            (o.status.code().unwrap_or(-1), err)
        }
        Err(e) => {
            let err = format!("insmod exec error: {}", e);
            append_log(log_path, &err);
            (-1, err)
        }
    };
    let _ = fs::remove_file(&ko_guard);
    if let Some(k) = kmi {
        append_log(
            log_path,
            &format!("insmod {} (kmi={}) rc={}", path.display(), k, rc),
        );
    } else {
        append_log(log_path, &format!("insmod opluschargeboost.ko rc={}", rc));
    }

    if rc == 0 {
        clear_ko_last_err(env);
        harden_ko_sysfs_dir(env);
    } else {
        let dmesg_tail = read_dmesg_opluschargeboost_tail();
        let (code, reason) = classify_insmod_error(&stderr_str, &dmesg_tail, osrel);
        append_log(
            log_path,
            &format!("insmod failed code={} reason={}", code, reason),
        );
        record_ko_last_err(env, code, &reason);
    }
}

fn insmod_selected_ko(env: &SysEnv, log_path: &Path, osrel: &str, sel: KoSelection) {
    let ko_guard = env.ko_guard_file();
    match sel {
        KoSelection::MatchedKmi { path, kmi } => {
            run_insmod_with_guard(env, log_path, osrel, &path, Some(&kmi));
        }
        KoSelection::LegacyFallback { path } => {
            run_insmod_with_guard(env, log_path, osrel, &path, None);
        }
        KoSelection::MajorMismatch {
            path,
            ko_ver,
            kernel_ver,
        } => {
            let _ = fs::remove_file(&ko_guard);
            append_log(
                log_path,
                &format!(
                    "skipping {} due to kernel major.minor mismatch (ko={} vs kernel={}); running in userspace-only mode",
                    path.display(),
                    ko_ver,
                    kernel_ver
                ),
            );
        }
        KoSelection::NoneAvailable { kmi } => {
            let _ = fs::remove_file(&ko_guard);
            append_log(
                log_path,
                &format!(
                    "no matching opluschargeboost ko for kmi={} (osrel={}); userspace-only mode active",
                    kmi.as_deref().unwrap_or("unknown"),
                    osrel
                ),
            );
        }
    }
}

fn service_clear_hooks(env: &SysEnv) {
    clear_kernel_hooks(env);
    shell_temp_inject_clear(env);
}

fn controller_running(env: &SysEnv) -> bool {
    let pids = find_module_pids(env);
    if pids.ctl_pid != 0 && pid_alive(pids.ctl_pid) {
        return true;
    }
    let md = env.mod_dir.to_string_lossy();
    let pid_file = env.opluschargeboost_lock_dir().join("pid");
    if let Some(s) = read_trimmed(&pid_file) {
        if let Ok(p) = s.parse::<u32>() {
            if pid_alive(p) {
                match read_proc_argv(p) {
                    Some(argv) => {
                        if classify_module_argv(&md, &argv) == Some("run") {
                            return true;
                        }
                    }
                    None => return true,
                }
            }
        }
    }
    false
}

fn clean_stale_opluschargeboost_lock(env: &SysEnv) {
    if !controller_running(env) {
        let _ = fs::remove_dir_all(env.opluschargeboost_lock_dir());
    }
}

fn is_failsafe_latched(env: &SysEnv) -> bool {
    read_trimmed(&env.vot_dir.join("CHG_DISABLE/force_active")).as_deref() == Some("1")
        && read_trimmed(&env.vot_dir.join("CHG_DISABLE/force_val")).as_deref() == Some("1")
}

struct ServiceLock {
    dir: PathBuf,
    pid: u32,
}

impl ServiceLock {
    fn acquire(env: &SysEnv) -> Option<Self> {
        let dir = env.service_lock_dir();
        let my_pid = std::process::id();
        if other_service_running(env) {
            return None;
        }
        if let Some(p) = dir.parent() {
            let _ = fs::create_dir_all(p);
        }
        let pid_file = dir.join("pid");
        for _ in 0..3 {
            if fs::create_dir(&dir).is_ok() {
                let _ = fs::write(&pid_file, format!("{}\n", my_pid));
                thread::sleep(Duration::from_millis(200));
                if read_trimmed(&pid_file).as_deref() == Some(&my_pid.to_string())
                    && !other_service_running(env)
                {
                    return Some(Self { dir, pid: my_pid });
                }
                if read_trimmed(&pid_file).as_deref() == Some(&my_pid.to_string()) {
                    let _ = fs::remove_dir_all(&dir);
                }
                return None;
            }
            let mut opid = String::new();
            for _ in 0..4 {
                if let Some(v) = read_trimmed(&pid_file) {
                    if !v.is_empty() {
                        opid = v;
                        break;
                    }
                }
                thread::sleep(Duration::from_millis(200));
            }
            if let Ok(p) = opid.parse::<u32>() {
                if pid_alive(p) {
                    let md = env.mod_dir.to_string_lossy();
                    let argv = read_proc_argv(p)?;
                    if classify_module_argv(&md, &argv) == Some("service") {
                        return None;
                    }
                }
            }
            let stale = PathBuf::from(format!("{}.stale.{}", dir.display(), my_pid));
            if fs::rename(&dir, &stale).is_ok() {
                let _ = fs::remove_dir_all(&stale);
            }
        }
        None
    }
}

impl Drop for ServiceLock {
    fn drop(&mut self) {
        let pid_file = self.dir.join("pid");
        if read_trimmed(&pid_file).as_deref() == Some(&self.pid.to_string()) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

/// Pre-arm kernel `svooc_init_cap_ma` before USB plug-in so AP VOOCPHY unlocks the
/// first `ASK_CURRENT_LEVEL` handshake ceiling (auto-cleared to 0 on ADSP or when SVOOC/VOOC
/// is disabled; callers such as `service_sync_lifecycle`/`run_service`/`webui` guard `!ht_hold`).
pub(crate) fn sync_svooc_init_cap_for(env: &SysEnv, cfg: &Config, policy: &DevicePolicy) -> bool {
    if env.dry_run {
        return true;
    }
    let p = env.opluschargeboost_param_dir.join("svooc_init_cap_ma");
    if !p.exists() {
        return true;
    }
    if crate::sys::read_num_val(&env.opluschargeboost_param_dir.join("svooc_canary")) != 0 {
        return true;
    }
    let caps = PlatformCaps::probe(env);
    let target_ma = crate::power::desired_svooc_init_cap_ma(
        cfg.svooc_cv_enable,
        cfg.vooc_enable,
        caps.has_ap_voocphy,
        cfg.svooc_cap_max,
        policy.svooc_cap_max().0,
    );
    crate::sys::cv_set(env, "svooc_init_cap_ma", &target_ma.to_string())
}

fn apply_protocol_modes(env: &SysEnv, log_path: &Path) -> Config {
    let (mut cfg, policy) = load_config_and_policy(env);
    if !cfg.enforce_protocol_safety() {
        append_log(log_path, "ALL_PROTOCOLS_DISABLED fail-closed -> PPS_ENABLE=1");
    }
    let _ = sync_protocol_disables(env, cfg.ufcs_enable, cfg.vooc_enable, cfg.pps_enable);
    let _ = sync_plc_force_buck(env, cfg.bypass_force_buck == 1);
    let _ = sync_svooc_init_cap_for(env, &cfg, &policy);
    cfg
}

fn service_sync_lifecycle(env: &SysEnv, log_path: &Path, force_clear: bool) -> (bool, Config) {
    let (cfg, policy) = load_config_and_policy(env);
    let batt = read_battery_log(env);
    let bt = batt.as_ref().map(|b| b.batt_temp);
    let active_ct = batt.as_ref().map(|b| b.charge_type).filter(|&ct| ct > 0);
    let tb = read_effective_temp_bounds(env, &cfg, &policy, active_ct);
    if latch_high_temp_hold(
        env,
        bt,
        tb.engage_max.0,
        tb.engage_resume.0,
        log_path,
    ) {
        service_clear_hooks(env);
        let _ = sync_plc_force_buck(env, false);
        clear_all_forces(env, false);
        return (false, cfg);
    }
    if force_clear {
        clear_control_forces(env, false);
    }
    let cfg = apply_protocol_modes(env, log_path);
    (true, cfg)
}

pub fn run_service_daemon(env: SysEnv) -> i32 {
    #[cfg(target_os = "linux")]
    unsafe {
        let _ = setsid();
        signal(SIGHUP, SIG_IGN);
        signal(SIGPIPE, SIG_IGN);
    }
    let self_exe = std::env::current_exe().unwrap_or_else(|_| env.mod_dir.join("bin/opluschargeboost"));
    match Command::new(&self_exe)
        .arg("service")
        .env("MODDIR", &env.mod_dir)
        .env("LOG_DIR", &env.log_dir)
        .env("CONF", &env.conf_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("service-daemon spawn failed: {}", e);
            1
        }
    }
}

/// Returns true if `/proc/self/cgroup` shows the process is trapped inside an Android app
/// or non-root cgroup (e.g. `0::/uid_10321/pid_18900`), where closing the Manager/WebUI app
/// triggers `Process.killProcessGroup()` (SIGKILL) or cgroup freezer.
pub fn cgroup_needs_detach(proc_cgroup: &str) -> bool {
    for line in proc_cgroup.lines() {
        let mut parts = line.splitn(3, ':');
        let _id = parts.next();
        let _subsys = parts.next();
        if let Some(path) = parts.next() {
            let p = path.trim();
            if !p.is_empty() && p != "/" {
                return true;
            }
        }
    }
    false
}

/// Escape Android app cgroups (cgroup v2 + v1 freezer/cpu/cpuset/blkio) and reset oom_score_adj
/// so a daemon restarted from WebUI (`ksu.spawn`) survives when the Manager app is swiped away.
fn detach_android_cgroups() -> Option<String> {
    let before = fs::read_to_string("/proc/self/cgroup").ok()?;
    if !cgroup_needs_detach(&before) {
        return None;
    }
    let pid_line = format!("{}\n", std::process::id());
    let mut moved = Vec::new();
    for path in &[
        "/sys/fs/cgroup/cgroup.procs",
        "/dev/freezer/cgroup.procs",
        "/dev/cpuctl/cgroup.procs",
        "/dev/cpuset/cgroup.procs",
        "/dev/blkio/cgroup.procs",
        "/acct/cgroup.procs",
    ] {
        if Path::new(path).exists() && fs::write(path, &pid_line).is_ok() {
            moved.push(*path);
        }
    }
    let _ = fs::write("/proc/self/oom_score_adj", "0\n");
    if moved.is_empty() {
        None
    } else {
        Some(moved.join(","))
    }
}

fn apply_ko_load_plan(env: &SysEnv, log_path: &Path, osrel: &str) {
    let ko_guard = env.ko_guard_file();
    match plan_ko_load(env, osrel, controller_running(env)) {
        KoLoadPlan::AlreadyCurrent(abi) => {
            let _ = fs::remove_file(&ko_guard);
            clear_ko_last_err(env);
            harden_ko_sysfs_dir(env);
            append_log(log_path, &format!("opluschargeboost.ko already loaded (abi={})", abi));
        }
        KoLoadPlan::KeepStale { loaded_abi, reason } => {
            harden_ko_sysfs_dir(env);
            append_log(
                log_path,
                &format!(
                    "stale opluschargeboost.ko kept (loaded_abi={:?} want={} reason={})",
                    loaded_abi, EXPECTED_KO_ABI, reason
                ),
            );
        }
        KoLoadPlan::HotReplace {
            loaded_abi,
            selection,
        } => {
            service_clear_hooks(env);
            if try_rmmod_opluschargeboost(env, log_path) {
                append_log(
                    log_path,
                    &format!(
                        "stale opluschargeboost.ko unloaded (loaded_abi={:?} -> want={}); hot-loading replacement",
                        loaded_abi, EXPECTED_KO_ABI
                    ),
                );
                insmod_selected_ko(env, log_path, osrel, selection);
            } else {
                harden_ko_sysfs_dir(env);
                append_log(
                    log_path,
                    &format!(
                        "stale opluschargeboost.ko rmmod failed (loaded_abi={:?} want={}); keeping existing ko (full reboot recommended)",
                        loaded_abi, EXPECTED_KO_ABI
                    ),
                );
            }
        }
        KoLoadPlan::FreshLoad(selection) => {
            insmod_selected_ko(env, log_path, osrel, selection);
        }
    }
}

/// Latch the high-temperature stock handover with hysteresis before a service
/// loop decides whether to hold. Keeps the direct route consistent with the
/// full feedback controller's lifecycle without changing control-engine rules.
pub(crate) fn latch_high_temp_hold(
    env: &SysEnv,
    bt: Option<i64>,
    engage_max: i64,
    engage_resume: i64,
    log_path: &Path,
) -> bool {
    let active = ht_hold_is_active(env, bt, engage_max, engage_resume);
    if active {
        if let Some(t) = bt {
            if t >= engage_max {
                if !ht_hold_exists(env) {
                    append_log(
                        log_path,
                        &format!("HIGH_TEMP_HOLD_SERVICE temp={} >= {} -> stock", t, engage_max),
                    );
                }
                ht_hold_set(env);
            }
        }
    } else if ht_hold_exists(env) {
        ht_hold_clear(env);
        append_log(
            log_path,
            &format!(
                "HIGH_TEMP_RESUME_SERVICE temp={} <= {}",
                bt.map(|v| v.to_string()).unwrap_or_else(|| "NA".into()),
                engage_resume
            ),
        );
    }
    active
}

pub(crate) const A17_FULL_RENEW_MS: u64 = 2000;
pub(crate) const A17_FULL_LEASE_MS: u64 = 6000;
pub(crate) const A17_FULL_TEMP_MIN_01C: i64 = 150;
pub(crate) const A17_FULL_TEMP_MAX_01C: i64 = 430;
pub(crate) const A17_FULL_VBAT_MAX_MV: i64 = 4350;
pub(crate) const A17_FULL_SOC_MAX: i64 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct A17FullGuardObs {
    pub guard_ready: bool,
    pub vooc_enabled: bool,
    pub cap_valid: bool,
    pub wired_online: bool,
    pub high_temp_hold: bool,
    pub batt_temp_01c: Option<i64>,
    pub vbat_mv: Option<i64>,
    pub ui_soc: Option<i64>,
    pub batt_soc: Option<i64>,
}

/// Fail-closed safety gate for the A17 low-current FULL notification guard.
/// The guard is only armed below 43.0C, at <=4350mV and <=90% SOC while
/// charging with a valid VOOC/SVOOC cap and without a high-temperature hold.
pub(crate) fn a17_full_guard_safe(obs: &A17FullGuardObs) -> bool {
    if !obs.guard_ready
        || !obs.vooc_enabled
        || !obs.cap_valid
        || !obs.wired_online
        || obs.high_temp_hold
    {
        return false;
    }
    let Some(temp) = obs.batt_temp_01c else {
        return false;
    };
    if !(A17_FULL_TEMP_MIN_01C..A17_FULL_TEMP_MAX_01C).contains(&temp) {
        return false;
    }
    let Some(vbat) = obs.vbat_mv else {
        return false;
    };
    if vbat <= 0 || vbat > A17_FULL_VBAT_MAX_MV {
        return false;
    }
    let (Some(ui_soc), Some(batt_soc)) = (obs.ui_soc, obs.batt_soc) else {
        return false;
    };
    !(ui_soc < 0 || batt_soc < 0 || ui_soc > A17_FULL_SOC_MAX || batt_soc > A17_FULL_SOC_MAX)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum A17FullGuardAction {
    None,
    Renew,
}

/// Pure renewal cadence/lease helper; tests drive it with a virtual clock.
#[derive(Clone, Debug, Default)]
pub(crate) struct A17FullGuardLease {
    last_renew_ms: Option<u64>,
}

impl A17FullGuardLease {
    pub(crate) fn observe(&mut self, now_ms: u64, opt_in: bool, safe: bool) -> A17FullGuardAction {
        if !opt_in {
            self.last_renew_ms = None;
            return A17FullGuardAction::None;
        }
        if !safe {
            return A17FullGuardAction::None;
        }
        if self
            .last_renew_ms
            .map_or(true, |last| now_ms.saturating_sub(last) >= A17_FULL_RENEW_MS)
        {
            self.last_renew_ms = Some(now_ms);
            return A17FullGuardAction::Renew;
        }
        A17FullGuardAction::None
    }

    pub(crate) fn active(&self, now_ms: u64) -> bool {
        self.last_renew_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < A17_FULL_LEASE_MS)
    }

    pub(crate) fn clear(&mut self) {
        self.last_renew_ms = None;
    }
}

/// Android17 direct route: cap-only SVOOC control, never the full voter feedback loop.
fn run_a17_direct_svooc_cap(env: &SysEnv, log_path: &Path, dev: &DevicePolicy) -> i32 {
    let mut thermal_rt = crate::thermal_guard::ThermalGuardRt::default();
    let mut accel_rt = crate::charge_assist::ChargeAssistRt::default();
    let _ = crate::sys::cv_set(env, "a17_screen_boost", "0");
    if !env.conf_path.is_file() {
        let ok = conf_write_default_for_policy(env, dev, false);
        append_log(
            log_path,
            &format!(
                "generated initial opluschargeboost.conf for direct route (model={} fv={:?} ok={})",
                dev.model,
                dev.factory_fv.map(|v| v.0),
                ok
            ),
        );
    }
    let osrel = read_trimmed(&env.osrelease_file).unwrap_or_default();
    apply_ko_load_plan(env, log_path, &osrel);
    if !a17_direct_hook_ready(env) {
        let _ = crate::sys::cv_set(env, "svooc_ibus_ma", "0");
        let _ = crate::sys::cv_set(env, "a17_full_guard", "0");
        append_log(
            log_path,
            "A17_DIRECT_HOOK_UNAVAILABLE; exiting without control (a17_stat missing/ok=0 or exact-KMI module missing)",
        );
        let _ = crate::sys::cv_set(env, "a17_screen_boost", "0");
        crate::thermal_guard::cleanup(env);
        crate::charge_assist::cleanup(env, &mut accel_rt);
        return 0;
    }
    append_log(
        log_path,
        "platform gate ok: route=a17-svooc-cap-only (direct SVOOC upper current cap, no full feedback controller); a17_stat ok=1",
    );

    let mut session_log = SessionCsvLogger::new(env, dev.cell_series);
    append_log(
        log_path,
        &format!("a17 session csv recording: one file per charging session (retention={})", session_log.retention_count()),
    );
    let mut last_a17_sample: Option<SessionSample> = None;
    let mut applied: Option<i64> = None;
    let mut last_failed: Option<i64> = None;
    let loop_start = Instant::now();
    let mut full_lease = A17FullGuardLease::default();
    let mut full_active_last = false;
    let mut full_blocked_logged = false;
    let mut full_error_logged = false;
    loop {
        if SVC_STOP.load(Ordering::Relaxed) {
            break;
        }
        if !a17_direct_stat(env).is_some_and(|(ok, _, _)| ok) {
            let _ = crate::sys::cv_set(env, "svooc_ibus_ma", "0");
            let _ = crate::sys::cv_set(env, "a17_full_guard", "0");
            append_log(
                log_path,
                "A17_DIRECT_HOOK_LOST (a17_stat missing/ok=0); clearing cap and exiting",
            );
            let _ = crate::sys::cv_set(env, "a17_screen_boost", "0");
            crate::thermal_guard::cleanup(env);
            crate::charge_assist::cleanup(env, &mut accel_rt);
            session_log.finish(None);
            return 0;
        }
        let (cfg, policy) = load_config_and_policy(env);
        let boost = cfg.charge_accel_enable == 1 && cfg.a17_screen_boost == 1;
        let _ = crate::sys::cv_set(env, "a17_screen_boost", if boost { "1" } else { "0" });
        let batt = read_battery_log(env);
        let charging = batt
            .as_ref()
            .is_some_and(|b| b.wired_online == 1 || b.ibat_raw < -50);
        let thermal_cfg = crate::thermal_guard::ThermalGuardCfg::from_config(&cfg);
        crate::thermal_guard::tick(env, &thermal_cfg, &mut thermal_rt, charging);
        crate::charge_assist::tick(env, &cfg, &mut accel_rt, charging);
        let bt = batt.as_ref().map(|b| b.batt_temp);
        let active_ct = batt.as_ref().map(|b| b.charge_type).filter(|&ct| ct > 0);
        let tb = read_effective_temp_bounds(env, &cfg, &policy, active_ct);
        let hold = latch_high_temp_hold(
            env,
            bt,
            tb.engage_max.0,
            tb.engage_resume.0,
            log_path,
        );
        let desired = if hold {
            0
        } else {
            crate::power::desired_svooc_init_cap_ma(
                cfg.svooc_cv_enable,
                cfg.vooc_enable,
                true,
                cfg.svooc_cap_max,
                policy.svooc_cap_max().0,
            )
        };
        if applied != Some(desired) {
            if crate::sys::cv_set(env, "svooc_ibus_ma", &desired.to_string()) {
                applied = Some(desired);
                last_failed = None;
                append_log(
                    log_path,
                    &format!(
                        "a17 direct SVOOC cap: svooc_ibus_ma={} high_temp_hold={} temp={:?} threshold={} resume={}",
                        desired, u8::from(hold), bt, tb.engage_max.0, tb.engage_resume.0
                    ),
                );
            } else if last_failed != Some(desired) {
                last_failed = Some(desired);
                append_log(
                    log_path,
                    &format!("a17 direct SVOOC cap write failed: want={}", desired),
                );
            }
        }
        let now_ms = loop_start.elapsed().as_millis() as u64;
        let full_stat = a17_full_stat(env);
        let full_ready = full_stat.as_ref().is_some_and(|(ok, _, _, _, _)| *ok);
        let full_opt_in = a17_full_guard_requested(env) == 1;
        let full_obs = A17FullGuardObs {
            guard_ready: full_ready,
            vooc_enabled: cfg.vooc_enable == 1 && cfg.svooc_cv_enable == 1,
            cap_valid: (300..=12700).contains(&desired),
            wired_online: batt.as_ref().is_some_and(|b| b.wired_online == 1),
            high_temp_hold: hold,
            batt_temp_01c: bt,
            vbat_mv: batt.as_ref().map(|b| b.vbat_mv),
            ui_soc: batt.as_ref().map(|b| b.ui_soc),
            batt_soc: batt.as_ref().map(|b| b.batt_soc),
        };
        let full_safe = a17_full_guard_safe(&full_obs);
        let was_active = full_active_last;
        let full_action = full_lease.observe(now_ms, full_opt_in, full_safe);
        let full_active = full_lease.active(now_ms);
        if was_active && !full_active {
            append_log(
                log_path,
                "a17 full guard released (lease expired or disabled); original FULL notify path restored",
            );
        }
        full_active_last = full_active;
        if full_opt_in && !full_safe && !full_blocked_logged {
            append_log(
                log_path,
                &format!(
                    "a17 full guard not renewed (safe=false): guard_ready={} vooc={} cap_valid={} online={} hold={} temp={:?} vbat={:?} ui_soc={:?} batt_soc={:?}",
                    u8::from(full_obs.guard_ready),
                    u8::from(full_obs.vooc_enabled),
                    u8::from(full_obs.cap_valid),
                    u8::from(full_obs.wired_online),
                    u8::from(full_obs.high_temp_hold),
                    full_obs.batt_temp_01c,
                    full_obs.vbat_mv,
                    full_obs.ui_soc,
                    full_obs.batt_soc
                ),
            );
            full_blocked_logged = true;
        } else if full_safe {
            full_blocked_logged = false;
        }
        if full_action == A17FullGuardAction::Renew {
            if crate::sys::cv_set(env, "a17_full_guard", "1") {
                if !was_active {
                    append_log(
                        log_path,
                        &format!(
                            "a17 full guard armed: lease={}ms renew={}ms temp={:?} vbat={:?} soc={:?}",
                            A17_FULL_LEASE_MS,
                            A17_FULL_RENEW_MS,
                            full_obs.batt_temp_01c,
                            full_obs.vbat_mv,
                            full_obs.ui_soc.zip(full_obs.batt_soc)
                        ),
                    );
                }
                full_error_logged = false;
            } else if !full_error_logged {
                append_log(
                    log_path,
                    "a17 full guard renew failed: a17_full_guard=1 write rejected (guard hook not ready or module mismatch)",
                );
                full_error_logged = true;
            }
        }
        if let Some(b) = batt.as_ref() {
            // Only label as an active SVOOC direct-cap session when the charger is
            // genuinely in SVOOC/VOOC fast charge (charge_type == 14) and delivering
            // current into the battery. Plain USB / PD charging or unplugged idle
            // states record a17_wait with target_ma=0 so curves never fake 6000 mA.
            let is_fast_charge = b.charge_type == 14 && (b.wired_online == 1 || b.ibat_raw < -50);
            let (note, sample_target, engaged, phase): (&'static str, i64, bool, &'static str) =
                if hold {
                    ("a17_hold", 0, false, "high_temp")
                } else if is_fast_charge && desired > 0 {
                    ("a17_direct", desired, true, "engaged")
                } else {
                    ("a17_wait", 0, false, "idle")
                };
            let sample = SessionSample {
                soc: b.ui_soc,
                vbat_mv: b.vbat_mv,
                ibat_ma: b.ibat_raw,
                temp01: b.batt_temp,
                vbus_mv: b.wired_vbus_mv,
                chgtype: b.charge_type,
                target_ma: sample_target,
                note,
                phase,
                engaged,
                cv_only: false,
                ceiling_ma: desired,
                thermal_pred: 0,
                timer_count: 0,
                drop_count: 0,
                proto_replug_mask: 0,
            };
            session_log.record_for(&sample, charging);
            last_a17_sample = Some(sample);
        }
        sleep_stop_aware(2000);
    }
    let _ = crate::sys::cv_set(env, "svooc_ibus_ma", "0");
    let _ = crate::sys::cv_set(env, "a17_full_guard", "0");
    let _ = crate::sys::cv_set(env, "a17_screen_boost", "0");
    let final_sample = last_a17_sample.map(|mut s| {
        s.target_ma = 0;
        s.engaged = false;
        s
    });
    session_log.finish(final_sample.as_ref());
    full_lease.clear();
    crate::thermal_guard::cleanup(env);
    crate::charge_assist::cleanup(env, &mut accel_rt);
    append_log(
        log_path,
        "a17 direct service stopping; svooc_ibus_ma and a17_full_guard restored to 0",
    );
    0
}

/// Generic power_supply route: pure sysfs telemetry + optional lower-only current cap.
/// Never loads opluschargeboost.ko and never writes Oplus votables or kernel hooks.
fn run_generic_sysfs(env: &SysEnv, log_path: &Path, dev: &DevicePolicy) -> i32 {
    if !env.conf_path.is_file() {
        let ok = conf_write_default_for_policy(env, dev, false);
        append_log(
            log_path,
            &format!("generated initial opluschargeboost.conf for generic route (ok={})", ok),
        );
    }
    let initial_caps = discover_generic(env);
    let node_desc = initial_caps
        .as_ref()
        .and_then(|c| c.cap_node.as_ref())
        .map_or_else(|| "none (read-only)".to_string(), |n| n.path.display().to_string());
    let batt_dir_desc = initial_caps
        .as_ref()
        .map_or_else(|| env.ps_batt_dir.display().to_string(), |c| c.batt_dir.display().to_string());
    append_log(
        log_path,
        &format!(
            "platform gate ok: route=generic-sysfs batt_dir={} node={} (no opluschargeboost.ko, no oplus voter/hook writes)",
            batt_dir_desc, node_desc
        ),
    );

    let mut session_log = SessionCsvLogger::new(env, dev.cell_series);
    append_log(
        log_path,
        &format!("generic session csv recording: one file per charging session (retention={})", session_log.retention_count()),
    );
    let mut last_online = 0i64;
    let mut last_sample: Option<SessionSample> = None;
    let mut thermal_rt = crate::thermal_guard::ThermalGuardRt::default();

    loop {
        if SVC_STOP.load(Ordering::Relaxed) {
            break;
        }
        let (cfg, policy) = load_config_and_policy(env);
        let charging = crate::sys::read_battery_log(env)
            .is_some_and(|b| b.wired_online == 1 || b.ibat_raw < -50);
        let thermal_cfg = crate::thermal_guard::ThermalGuardCfg::from_config(&cfg);
        crate::thermal_guard::tick(env, &thermal_cfg, &mut thermal_rt, charging);
        let caps_opt = discover_generic(env);
        let t = read_generic_telemetry(env);
        let active_ct = (t.charge_type > 0).then_some(t.charge_type);
        let tb = read_effective_temp_bounds(env, &cfg, &policy, active_ct);
        let hold = latch_high_temp_hold(
            env,
            if t.valid { Some(t.batt_temp01) } else { None },
            tb.engage_max.0,
            tb.engage_resume.0,
            log_path,
        );

        let applied_ma = match caps_opt.as_ref() {
            Some(c) if t.valid => {
                let target_raw = c
                    .cap_node
                    .as_ref()
                    .map_or(0, |n| n.ma_to_raw(cfg.generic_cap_ma));
                let stock_raw = c
                    .cap_node
                    .as_ref()
                    .map_or(0, |n| crate::generic::effective_stock_raw(env, &n.path).unwrap_or(n.stock_raw));
                let series = if policy.cell_series.as_u8() != 0 {
                    policy.cell_series.as_u8()
                } else {
                    c.cell_series
                };
                let input = GenericGateInput {
                    cap_ma: cfg.generic_cap_ma,
                    wired_online: t.wired_online == 1,
                    high_temp_hold: hold,
                    batt_temp01: t.batt_temp01,
                    vbat_mv: t.vbat_mv,
                    cell_series: series,
                    soc: t.ui_soc,
                    target_raw,
                    stock_raw,
                };
                apply_generic_cap_step(env, c, &input)
            }
            _ => {
                if !env.dry_run {
                    let _ = restore_generic_cap(env);
                }
                0
            }
        };

        let note: &'static str = if hold {
            "generic_hold"
        } else if applied_ma > 0 {
            "generic_cap"
        } else if cfg.generic_cap_ma > 0 {
            "generic"
        } else {
            "generic_readonly"
        };
        if t.wired_online == 1 || last_online == 1 {
            let sample = SessionSample {
                soc: t.ui_soc,
                vbat_mv: t.vbat_mv,
                ibat_ma: t.ibat_ma_raw,
                temp01: t.batt_temp01,
                vbus_mv: t.vbus_mv,
                chgtype: t.charge_type,
                target_ma: applied_ma,
                note,
                phase: if hold {
                    "high_temp"
                } else if applied_ma > 0 {
                    "engaged"
                } else {
                    "idle"
                },
                engaged: applied_ma > 0 && !hold,
                cv_only: false,
                ceiling_ma: applied_ma,
                thermal_pred: 0,
                timer_count: 0,
                drop_count: 0,
                proto_replug_mask: 0,
            };
            session_log.record_for(&sample, t.wired_online == 1);
            last_sample = Some(sample);
        }
        last_online = t.wired_online;
        sleep_stop_aware(2000);
    }

    if !env.dry_run {
        let _ = restore_generic_cap(env);
    }
    let final_sample = last_sample.map(|mut s| {
        s.target_ma = 0;
        s.engaged = false;
        s
    });
    session_log.finish(final_sample.as_ref());
    let _ = fs::remove_file(env.thermal_file());
    crate::thermal_guard::cleanup(env);
    append_log(
        log_path,
        "generic sysfs service stopping; stock current restored and state cleaned",
    );
    0
}

pub fn run_service(mut env: SysEnv) -> i32 {
    init_service_process(true);
    let detached_cgroups = detach_android_cgroups();
    let _ = fs::create_dir_all(&env.log_dir);
    let log_path = env.log_file();
    let panic_log = log_path.clone();
    std::panic::set_hook(Box::new(move |info| {
        append_log(&panic_log, &format!("PANIC in service: {}", info));
    }));

    let _lock = match ServiceLock::acquire(&env) {
        Some(l) => l,
        None => {
            append_log(&log_path, "service already running (lock held), exit");
            return 0;
        }
    };

    rotate_log(&log_path);
    append_log(
        &log_path,
        &format!(
            "service boot pid={} MODDIR={}",
            std::process::id(),
            env.mod_dir.display()
        ),
    );
    if let Some(cg) = detached_cgroups {
        append_log(
            &log_path,
            &format!("detached from app cgroup -> root ({})", cg),
        );
    }

    migrate_legacy_module(&env, &log_path);

    // Clear any leftover thermal-rewrite mounts/lists from a previous run before re-applying.
    crate::thermal_guard::cleanup(&env);

    // Wait for Android boot completion
    let getprop_cmd = find_cmd("getprop");
    for _ in 0..120 {
        if SVC_STOP.load(Ordering::Relaxed) {
            return 0;
        }
        match Command::new(&getprop_cmd).arg("sys.boot_completed").output() {
            Ok(o) => {
                if String::from_utf8_lossy(&o.stdout).trim() == "1" {
                    break;
                }
                sleep_stop_aware(2000);
            }
            Err(e) => {
                append_log(
                    &log_path,
                    &format!("getprop unavailable ({}), waiting up to 15s for nodes", e),
                );
                for _ in 0..15 {
                    env.reprobe_candidates();
                    if SVC_STOP.load(Ordering::Relaxed)
                        || (PlatformCaps::probe(&env).is_supported()
                            && env.usb_online_file.is_file())
                    {
                        break;
                    }
                    sleep_stop_aware(1000);
                }
                break;
            }
        }
    }

    // Early boot driver stabilization wait (re-probing candidate sysfs paths each round)
    let uptime_s = read_trimmed(Path::new("/proc/uptime"))
        .and_then(|s| s.split('.').next()?.parse::<u64>().ok())
        .unwrap_or(100);
    if uptime_s < 60 {
        for _ in 0..25 {
            env.reprobe_candidates();
            if SVC_STOP.load(Ordering::Relaxed)
                || (PlatformCaps::probe(&env).is_supported() && env.usb_online_file.is_file())
            {
                break;
            }
            sleep_stop_aware(1000);
        }
        sleep_stop_aware(5000);
    } else {
        for _ in 0..10 {
            env.reprobe_candidates();
            if SVC_STOP.load(Ordering::Relaxed)
                || (PlatformCaps::probe(&env).is_supported() && env.usb_online_file.is_file())
            {
                break;
            }
            sleep_stop_aware(1000);
        }
    }
    if SVC_STOP.load(Ordering::Relaxed) {
        return 0;
    }

    // Final candidate re-probe & post-boot timezone refresh before device resolution and platform gate.
    env.reprobe_candidates();
    refresh_local_tz_offset();
    let caps = PlatformCaps::probe(&env);
    let dev = DevicePolicy::resolve(&env, 0);
    append_log(
        &log_path,
        &format!(
            "service start (Rust / {} {} soc={} kmi={} profile={}) pid={} MODDIR={} voter_mode={} voter_selected={}",
            dev.model,
            dev.cell_series.as_str(),
            dev.soc_vendor.as_str(),
            dev.kmi_key,
            dev.profile_label,
            std::process::id(),
            env.mod_dir.display(),
            env.voter.mode_str(),
            env.voter.selected_str()
        ),
    );

    // Android 17 5.15 direct route is deliberately cap-only: it never impersonates
    // voter capabilities and never starts the full feedback controller.
    match platform_preflight(&env) {
        Ok(PlatformRoute::A17DirectSvoocCap { module }) => {
            append_log(
                &log_path,
                &format!(
                    "platform route: a17-svooc-cap-only module={} voter_mode={} voter_selected={}",
                    module.display(),
                    env.voter.mode_str(),
                    env.voter.selected_str()
                ),
            );
            return run_a17_direct_svooc_cap(&env, &log_path, &dev);
        }
        Ok(PlatformRoute::GenericSysfs) => {
            append_log(
                &log_path,
                &format!(
                    "platform route: generic-sysfs voter_mode={} voter_selected={}",
                    env.voter.mode_str(),
                    env.voter.selected_str()
                ),
            );
            return run_generic_sysfs(&env, &log_path, &dev);
        }
        Ok(PlatformRoute::Voter) => {}
        Err(reason) => {
            append_log(
                &log_path,
                &format!(
                    "UNSUPPORTED_PLATFORM ({}); exiting cleanly without modifying charging nodes",
                    reason
                ),
            );
            return 0;
        }
    }

    // Fail-closed platform support gate: never take over non-Oplus charging stacks.
    if let Err(reason) = caps.check_support(&env) {
        append_log(
            &log_path,
            &format!(
                "UNSUPPORTED_PLATFORM ({}); exiting cleanly without modifying charging nodes",
                reason
            ),
        );
        return 0;
    }
    let voter_backend = env.voter.selected.as_ref().map_or("unknown", |root| root.backend.as_str());
    append_log(
        &log_path,
        &format!(
            "platform gate ok: voter backend={} path={} mode={} read-only=false",
            voter_backend,
            env.vot_dir.display(),
            env.voter.mode_str(),
        ),
    );

    // Auto-generate device-calibrated opluschargeboost.conf on first boot if missing.
    if !env.conf_path.is_file() {
        let ok = conf_write_default_for_policy(&env, &dev, false);
        append_log(
            &log_path,
            &format!(
                "generated initial opluschargeboost.conf (model={} series={} fv={:?} ok={})",
                dev.model,
                dev.cell_series.as_str(),
                dev.factory_fv.map(|v| v.0),
                ok
            ),
        );
    }

    // Load kernel helper module with multi-KMI routing, stale-ABI hot-replace & crash-loop guard:
    // 1. Prefer `bin/ko/<kmi>.ko` matching running kernel's GKI KMI;
    // 2. Fallback to legacy `bin/opluschargeboost.ko` only if major.minor matches;
    // 3. If an older `opluschargeboost.ko` (missing `ko_abi` or mismatched ABI) survived soft-reboot,
    //    safely clear hooks, `rmmod opluschargeboost`, and `insmod` the new `.ko`;
    // 4. If a previous boot panicked inside insmod for this exact (size:mtime:osrelease),
    //    skip insmod and degrade safely to userspace-only mode.
    let osrel = read_trimmed(&env.osrelease_file).unwrap_or_default();
    apply_ko_load_plan(&env, &log_path, &osrel);

    service_clear_hooks(&env);

    let (cfg0, policy0) = load_config_and_policy(&env);
    if let Some(warn) = cfg0.above_device_fv_warning(&policy0) {
        append_log(&log_path, &warn);
    }
    let uv_boot_msg =
        crate::uv_unlock::sync_on_boot(&env, cfg0.uv_config(), policy0.cell_series, &SVC_STOP);
    if uv_boot_msg != "disabled" {
        append_log(&log_path, &format!("uv_unlock boot sync: {}", uv_boot_msg));
    }
    let boot_batt = read_battery_log(&env);
    let boot_bt = boot_batt.as_ref().map(|b| b.batt_temp);
    let boot_ct = boot_batt.as_ref().map(|b| b.charge_type).filter(|&ct| ct > 0);
    let tb0 = read_effective_temp_bounds(&env, &cfg0, &policy0, boot_ct);
    if ht_hold_is_active(&env, boot_bt, tb0.engage_max.0, tb0.engage_resume.0) {
        ht_hold_set(&env);
        let _ = sync_plc_force_buck(&env, false);
        clear_all_forces(&env, false);
        append_log(
            &log_path,
            &format!(
                "HIGH_TEMP_BOOT_HOLD temp={} max={} resume={}",
                boot_bt.map(|v| v.to_string()).unwrap_or_else(|| "NA".into()),
                tb0.engage_max.0,
                tb0.engage_resume.0
            ),
        );
    } else {
        ht_hold_clear(&env);
        if env.opluschargeboost_param_dir.join("puc_stat").is_file()
            && env.opluschargeboost_param_dir.join("full_hook").exists()
        {
            let ps = read_trimmed(&env.opluschargeboost_param_dir.join("puc_stat")).unwrap_or_default();
            let ws =
                read_trimmed(&env.opluschargeboost_param_dir.join("warm_stat")).unwrap_or_else(|| "NA".into());
            let pds =
                read_trimmed(&env.opluschargeboost_param_dir.join("pdo_stat")).unwrap_or_else(|| "NA".into());
            let svs = read_trimmed(&env.opluschargeboost_param_dir.join("svooc_stat"))
                .unwrap_or_else(|| "NA".into());
            let pus = read_trimmed(&env.opluschargeboost_param_dir.join("pps_unlock_stat"))
                .unwrap_or_else(|| "NA".into());
            append_log(
                &log_path,
                &format!(
                    "hooks ready: puc_stat={} warm_stat={} pdo_stat={} svooc_stat={} pps_unlock_stat={}",
                    ps, ws, pds, svs, pus
                ),
            );
        }
        if !controller_running(&env) {
            clear_control_forces(&env, false);
            let cfg = apply_protocol_modes(&env, &log_path);
            append_log(
                &log_path,
                &format!(
                    "pre-wait protocol mode applied (UFCS_ENABLE={} VOOC_ENABLE={} PPS_ENABLE={} BYPASS_FORCE_BUCK={})",
                    cfg.ufcs_enable, cfg.vooc_enable, cfg.pps_enable, cfg.bypass_force_buck
                ),
            );
        }
    }

    let self_exe = std::env::current_exe().unwrap_or_else(|_| env.mod_dir.join("bin/opluschargeboost"));

    loop {
        if SVC_STOP.load(Ordering::Relaxed) {
            break;
        }
        if controller_running(&env) {
            append_log(
                &log_path,
                "opluschargeboost already running -> skip wait & pre-start clear",
            );
            sleep_stop_aware(60_000);
            continue;
        }
        let _ = service_sync_lifecycle(&env, &log_path, false);

        let plug_ktime_s = if read_trimmed(&env.usb_online_file).as_deref() == Some("1") {
            append_log(&log_path, "usb online, skip netlink wait");
            None
        } else {
            // Run `opluschargeboost wait` as a child process and record .wait.pid so WebUI can observe CW_PID in O(1).
            let wait_err = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
                .map(Stdio::from)
                .unwrap_or_else(|_| Stdio::null());
            let wait_pid_file = env.wait_pid_file();
            let wait_rc = match Command::new(&self_exe)
                .arg("wait")
                .env("MODDIR", &env.mod_dir)
                .env("USB_ONLINE_FILE", &env.usb_online_file)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(wait_err)
                .spawn()
            {
                Ok(mut child) => {
                    let _ = write_atomic(
                        &wait_pid_file,
                        &format!("{}\n", child.id()),
                        0o644,
                        false,
                    );
                    let rc = wait_child_interruptible(&mut child, &SVC_STOP);
                    let _ = fs::remove_file(&wait_pid_file);
                    rc
                }
                Err(_) => {
                    let _ = fs::remove_file(&wait_pid_file);
                    wait_for_charger(&env.usb_online_file, true)
                }
            };
            if SVC_STOP.load(Ordering::Relaxed) {
                break;
            }
            if wait_rc != 0 {
                append_log(
                    &log_path,
                    &format!("charger wait rc={}, fallback 30s", wait_rc),
                );
                sleep_stop_aware(30_000);
                continue;
            }
            crate::sys::uptime_secs()
        };

        sleep_stop_aware(3000);
        if SVC_STOP.load(Ordering::Relaxed) {
            break;
        }
        if controller_running(&env) {
            append_log(
                &log_path,
                "opluschargeboost already running -> skip pre-start clear & launch",
            );
            sleep_stop_aware(60_000);
            continue;
        }

        let (ok_sync, cfg) = service_sync_lifecycle(&env, &log_path, true);
        if ok_sync {
            append_log(
                &log_path,
                &format!(
                    "pre-start clear forces + protocol mode (UFCS_ENABLE={} VOOC_ENABLE={} PPS_ENABLE={} BYPASS_FORCE_BUCK={})",
                    cfg.ufcs_enable, cfg.vooc_enable, cfg.pps_enable, cfg.bypass_force_buck
                ),
            );
        } else {
            append_log(
                &log_path,
                "pre-start high-temp hold -> keep stock (forces released)",
            );
        }

        append_log(&log_path, "charger online -> start opluschargeboost run");
        let log_out = OpenOptions::new().create(true).append(true).open(&log_path);
        let rc = match log_out {
            Ok(f) => {
                let f2 = f.try_clone().ok();
                let mut cmd = Command::new(&self_exe);
                cmd.arg("run")
                    .env("MODDIR", &env.mod_dir)
                    .env("LOG_DIR", &env.log_dir)
                    .env("CONF", &env.conf_path)
                    .stdin(Stdio::null())
                    .stdout(Stdio::from(f));
                if let Some(kt) = plug_ktime_s {
                    cmd.env("OPLUSCHARGEBOOST_PLUG_KTIME_S", format!("{:.3}", kt));
                } else {
                    cmd.env_remove("OPLUSCHARGEBOOST_PLUG_KTIME_S");
                }
                if let Some(ferr) = f2 {
                    cmd.stderr(Stdio::from(ferr));
                }
                cmd.status().map(|s| s.code().unwrap_or(1)).unwrap_or(1)
            }
            Err(_) => 1,
        };
        if SVC_STOP.load(Ordering::Relaxed) {
            crate::thermal_guard::cleanup(&env);
            service_clear_hooks(&env);
            let _ = fs::remove_file(env.thermal_file());
            let _ = fs::remove_file(env.state_file());
            if read_trimmed(&env.usb_online_file).as_deref() != Some("1") {
                let _ = fs::remove_file(env.session_adv_file());
            }
            break;
        }

        if rc == 42 || controller_running(&env) {
            append_log(
                &log_path,
                &format!("opluschargeboost already running (rc={}) -> skip post-exit cleanup", rc),
            );
            sleep_stop_aware(60_000);
            continue;
        }

        service_clear_hooks(&env);
        let _ = fs::remove_file(env.thermal_file());
        let _ = fs::remove_file(env.state_file());
        append_log(&log_path, &format!("opluschargeboost exited rc={}", rc));

        // Preserve FAILSAFE CHG_DISABLE=1 latch until unplug if controller exited abnormally.
        if read_trimmed(&env.usb_online_file).as_deref() == Some("1") && is_failsafe_latched(&env) {
            clean_stale_opluschargeboost_lock(&env);
            let _ = fs::remove_file(env.thermal_file());
            let _ = fs::remove_file(env.state_file());
            service_clear_hooks(&env);
            clear_all_forces(&env, true);
            append_log(
                &log_path,
                &format!(
                    "FAILSAFE_LATCH_PRESERVED rc={} -> keep CHG_DISABLE=1 until unplug",
                    rc
                ),
            );
            while !SVC_STOP.load(Ordering::Relaxed)
                && read_trimmed(&env.usb_online_file).as_deref() == Some("1")
                && is_failsafe_latched(&env)
            {
                sleep_stop_aware(5000);
            }
            if SVC_STOP.load(Ordering::Relaxed) {
                break;
            }
            append_log(&log_path, "FAILSAFE_LATCH_ENDED -> release forces");
            let _ = fs::remove_file(env.session_adv_file());
            let _ = service_sync_lifecycle(&env, &log_path, true);
            rotate_log_if_large(&log_path);
            continue;
        }

        if read_trimmed(&env.usb_online_file).as_deref() != Some("1") {
            let _ = fs::remove_file(env.session_adv_file());
        }
        let _ = service_sync_lifecycle(&env, &log_path, true);
        rotate_log_if_large(&log_path);
        if read_trimmed(&env.usb_online_file).as_deref() == Some("1") {
            sleep_stop_aware(60_000);
        }
    }
    crate::thermal_guard::cleanup(&env);
    let _ = fs::remove_file(env.wait_pid_file());
    append_log(&log_path, "service stopped");
    0
}

/// Migrate the pre-rename `cvchg` layout: unload the legacy kernel module name if still
/// loaded, disable the old module directory so its service.sh cannot race the new one,
/// and copy the old config / CSV session logs into the renamed module directory.
fn migrate_legacy_module(env: &SysEnv, log_path: &Path) {
    if crate::sys::read_full(&env.proc_modules)
        .map(|s| s.lines().any(|l| l.starts_with("cvchg ")))
        .unwrap_or(false)
    {
        let rmmod = find_cmd("rmmod");
        let _ = Command::new(&rmmod).arg("cvchg").status();
        append_log(log_path, "legacy cvchg kernel module rmmod attempted after rename");
    }
    let old_dir = env.modules_root.join("cvchg");
    if !old_dir.is_dir() || old_dir == env.mod_dir {
        return;
    }
    let old_prop = fs::read_to_string(old_dir.join("module.prop")).unwrap_or_default();
    if old_prop.contains("id=cvchg") && !old_dir.join("disable").exists() {
        let _ = fs::write(old_dir.join("disable"), "");
        append_log(log_path, "legacy module dir cvchg disabled after rename");
    }
    if !env.conf_path.is_file() {
        let old_conf = old_dir.join("cvchg.conf");
        if old_conf.is_file() && fs::copy(&old_conf, &env.conf_path).is_ok() {
            append_log(log_path, "migrated legacy cvchg.conf -> opluschargeboost.conf");
        }
    }
    let old_logs = old_dir.join("logs");
    if old_logs.is_dir() {
        let _ = fs::create_dir_all(&env.log_dir);
        if let Ok(rd) = fs::read_dir(&old_logs) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if let Some(rest) = name.strip_prefix("cvchg-run-") {
                    let dst = env.log_dir.join(format!("opluschargeboost-run-{}", rest));
                    if !dst.exists() {
                        let _ = fs::copy(e.path(), &dst);
                    }
                }
            }
        }
    }
}

pub fn run_post_fs_data(env: SysEnv) -> i32 {
    let log_path = env.log_file();
    migrate_legacy_module(&env, &log_path);
    kill_module_procs(&env, true);
    clear_all_forces(&env, false);
    let _ = sync_plc_force_buck(&env, false);
    clear_kernel_hooks(&env);
    shell_temp_inject_clear(&env);
    crate::thermal_guard::cleanup(&env);
    ht_hold_clear(&env);
    // NOTE: do NOT delete .ko_insmod_pending here; service.rs checks it after reboot!
    cleanup_transient_files(&env, false);
    0
}

pub fn run_uninstall(env: SysEnv) -> i32 {
    kill_module_procs(&env, true);
    clear_kernel_hooks(&env);
    shell_temp_inject_clear(&env);
    crate::thermal_guard::cleanup(&env);
    if opluschargeboost_loaded(&env) {
        let rmmod_cmd = find_cmd("rmmod");
        let ok = Command::new(&rmmod_cmd)
            .arg("opluschargeboost")
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            thread::sleep(Duration::from_secs(1));
            let ok2 = Command::new(&rmmod_cmd)
                .arg("opluschargeboost")
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok2 {
                eprintln!(
                    "opluschargeboost uninstall: WARN rmmod opluschargeboost failed (hooks already cleared to 0)"
                );
            }
        }
    }
    clear_all_forces(&env, false);
    let _ = sync_plc_force_buck(&env, false);
    let _ = crate::uv_unlock::cleanup_on_uninstall(&env);
    ht_hold_clear(&env);
    cleanup_transient_files(&env, true);
    0
}

fn cleanup_transient_files(env: &SysEnv, include_ko_guard: bool) {
    let logs = env.mod_dir.join("logs");
    let _ = fs::remove_dir_all(logs.join(".opluschargeboost.lock"));
    let _ = fs::remove_dir_all(logs.join(".service.lock"));
    let _ = fs::remove_dir_all(logs.join(".conf.lock"));
    let _ = fs::remove_dir_all(logs.join(".uv.lock"));
    let _ = fs::remove_dir_all(logs.join(".fcc.lock"));
    let _ = fs::remove_file(logs.join(".thermal"));
    let _ = fs::remove_file(logs.join(".state"));
    let _ = fs::remove_file(logs.join(".shell_inject"));
    let _ = fs::remove_file(logs.join(".wait.pid"));
    let _ = fs::remove_file(logs.join(".shell_back_tz"));
    let _ = fs::remove_file(logs.join(".device_model"));
    let _ = fs::remove_file(logs.join(".soc_vendor"));
    let _ = fs::remove_file(logs.join(".batt_num"));
    let _ = fs::remove_file(logs.join(".voocphy_support"));
    let _ = fs::remove_file(logs.join(".ufcs_pr"));
    let _ = fs::remove_file(logs.join(".dt_chg_fv"));
    let _ = fs::remove_file(logs.join(".dt_ddrc"));
    let _ = fs::remove_file(logs.join(".fcc_cache"));
    let _ = fs::remove_file(env.session_adv_file());
    let _ = fs::remove_file(env.ko_last_err_file());
    if include_ko_guard {
        let _ = fs::remove_file(env.ko_guard_file());
    }
    if let Ok(entries) = fs::read_dir(&logs) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.contains(".lock.stale.")
                || name.contains(".tmp.")
            {
                let p = e.path();
                if p.is_dir() {
                    let _ = fs::remove_dir_all(&p);
                } else {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }
}
