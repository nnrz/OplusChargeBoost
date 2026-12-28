// SPDX-License-Identifier: GPL-2.0-only
// Generic Linux power_supply sysfs route (non-oplus_chg_v2): read-only telemetry by default,
// optional strict-lower-only current cap on a whitelisted writable node with stock restore.

use std::fs::{self, OpenOptions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::device::probe_cell_series_from_ps;
use crate::sys::{parse_i64_strict, read_trimmed, write_atomic, write_raw_line, SysEnv};

/// Hard battery temperature ceiling (`43.0°C` exclusive) for generic current capping.
pub const GENERIC_CAP_HARD_TEMP_MAX_01C: i64 = 430;
pub const GENERIC_CAP_MIN_TEMP_01C: i64 = 150;
pub const GENERIC_CAP_MAX_SOC: i64 = 95;
pub const GENERIC_CAP_MAX_CELL_MV: i64 = 4500;

const BATT_CURRENT_NODE_WHITELIST: [&str; 5] = [
    "constant_charge_current_max",
    "input_current_limit",
    "charge_control_limit",
    "current_max",
    "fast_charge_current",
];

/// Discovered writable current-limit node and its pre-cap stock reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenericCapNode {
    pub path: PathBuf,
    pub stock_raw: i64,
    pub stock_ma: i64,
    /// True when raw sysfs units are microamps (uA); false when milliamps (mA).
    pub microamp: bool,
}

impl GenericCapNode {
    pub fn ma_to_raw(&self, ma: i64) -> i64 {
        if self.microamp {
            ma.saturating_mul(1000)
        } else {
            ma
        }
    }

    pub fn raw_to_ma(&self, raw: i64) -> i64 {
        if self.microamp {
            raw / 1000
        } else {
            raw
        }
    }
}

/// Generic battery directory capabilities (`cap_node = None` means read-only telemetry).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenericCaps {
    pub batt_dir: PathBuf,
    pub cap_node: Option<GenericCapNode>,
    /// 1 or 2 when inferable from `voltage_max_design`, else 0 (unknown).
    pub cell_series: u8,
}

/// Normalized generic telemetry; `ibat_ma_raw` follows BatteryLog sign convention
/// (NEGATIVE = charging, POSITIVE = discharging).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GenericTelemetry {
    pub vbat_mv: i64,
    pub ibat_ma_raw: i64,
    pub ui_soc: i64,
    pub batt_soc: i64,
    pub batt_temp01: i64,
    pub shell_temp01: i64,
    pub wired_online: i64,
    pub charge_type: i64,
    pub vbus_mv: i64,
    pub adp_power_mw: i64,
    pub valid: bool,
}

/// Pure input snapshot for the generic current-cap safety gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenericGateInput {
    pub cap_ma: i64,
    pub wired_online: bool,
    pub high_temp_hold: bool,
    pub batt_temp01: i64,
    pub vbat_mv: i64,
    pub cell_series: u8,
    pub soc: i64,
    pub target_raw: i64,
    pub stock_raw: i64,
}

/// Status summary exposed to WebUI (`GENERIC_*` keys).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenericStatusInfo {
    pub mode: &'static str,
    pub node: String,
    pub stock_ma: i64,
    pub max_ma: i64,
    pub applied_ma: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct GenericCapState {
    path: PathBuf,
    orig_raw: i64,
    microamp: bool,
    applied_ma: i64,
}

fn orig_state_file(env: &SysEnv) -> PathBuf {
    env.log_dir.join(".generic_cap_orig")
}

fn read_cap_state(env: &SysEnv) -> Option<GenericCapState> {
    let txt = fs::read_to_string(orig_state_file(env)).ok()?;
    let mut path = None;
    let mut orig_raw = None;
    let mut microamp = false;
    let mut applied_ma = 0i64;
    for line in txt.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "PATH" if !v.is_empty() && !v.contains('\n') => path = Some(PathBuf::from(v)),
            "ORIG_RAW" => orig_raw = parse_i64_strict(v).filter(|&n| n > 0),
            "MICROAMP" => microamp = v == "1",
            "APPLIED_MA" => applied_ma = parse_i64_strict(v).unwrap_or(0).max(0),
            _ => {}
        }
    }
    Some(GenericCapState {
        path: path?,
        orig_raw: orig_raw?,
        microamp,
        applied_ma,
    })
}

fn write_cap_state(env: &SysEnv, st: &GenericCapState) -> bool {
    let body = format!(
        "PATH={}\nORIG_RAW={}\nMICROAMP={}\nAPPLIED_MA={}\n",
        st.path.display(),
        st.orig_raw,
        u8::from(st.microamp),
        st.applied_ma
    );
    write_atomic(&orig_state_file(env), &body, 0o600, false).is_ok()
}

/// Convert a Linux voltage sysfs raw value to mV (`>100_000` treated as uV).
fn raw_to_mv(raw: i64) -> i64 {
    if raw.abs() > 100_000 {
        raw / 1000
    } else {
        raw
    }
}

/// Convert a Linux current sysfs raw magnitude to mA (`>100_000` treated as uA).
fn raw_current_to_ma(raw: i64) -> i64 {
    if raw.abs() > 100_000 {
        raw.abs() / 1000
    } else {
        raw.abs()
    }
}

fn read_num(path: &Path) -> Option<i64> {
    read_trimmed(path).and_then(|s| parse_i64_strict(&s))
}

fn is_genuine_battery_dir(dir: &Path) -> bool {
    if read_trimmed(&dir.join("type")).as_deref() != Some("Battery") {
        return false;
    }
    let has_v = read_num(&dir.join("voltage_now")).is_some_and(|v| v > 0);
    let has_soc = read_num(&dir.join("capacity")).is_some()
        || (read_num(&dir.join("charge_now")).is_some_and(|v| v > 0)
            && read_num(&dir.join("charge_full")).is_some_and(|v| v > 0));
    has_v && has_soc
}

fn sorted_child_dirs(parent: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort_by(|a, b| {
        let an = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let bn = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let ab = u8::from(an != "battery");
        let bb = u8::from(bn != "battery");
        ab.cmp(&bb).then_with(|| an.cmp(bn))
    });
    dirs
}

fn supply_type(dir: &Path) -> String {
    read_trimmed(&dir.join("type")).unwrap_or_default()
}

/// Locate `(battery_dir, usb_dir)` from `env.ps_batt_dir` or genuine `type=Battery` siblings.
fn locate_generic_dirs(env: &SysEnv) -> Option<(PathBuf, Option<PathBuf>)> {
    let mut candidates = vec![env.ps_batt_dir.clone()];
    if let Some(parent) = env.ps_batt_dir.parent() {
        for p in sorted_child_dirs(parent) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
    }
    let batt_dir = candidates.into_iter().find(|d| is_genuine_battery_dir(d))?;
    let parent = batt_dir.parent().or_else(|| env.ps_batt_dir.parent());
    let mut usb_dir = None;
    let mut mains_dir = None;
    if let Some(parent) = parent {
        for d in sorted_child_dirs(parent) {
            match supply_type(&d).as_str() {
                "USB" => {
                    let is_named_usb = d.file_name().and_then(|s| s.to_str()) == Some("usb");
                    let cur_named_usb = usb_dir
                        .as_ref()
                        .is_some_and(|cur: &PathBuf| cur.file_name().and_then(|s| s.to_str()) == Some("usb"));
                    if usb_dir.is_none() || (is_named_usb && !cur_named_usb) {
                        usb_dir = Some(d);
                    }
                }
                "Mains" if mains_dir.is_none() => {
                    mains_dir = Some(d);
                }
                _ => {}
            }
        }
    }
    Some((batt_dir, usb_dir.or(mains_dir)))
}

fn node_writable_regular(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else { return false };
    if !meta.is_file() || meta.permissions().mode() & 0o222 == 0 {
        return false;
    }
    OpenOptions::new().write(true).open(path).is_ok()
}

fn probe_cap_node(batt_dir: &Path, usb_dir: Option<&Path>) -> Option<GenericCapNode> {
    let mut candidates: Vec<PathBuf> = BATT_CURRENT_NODE_WHITELIST
        .iter()
        .map(|n| batt_dir.join(n))
        .collect();
    if let Some(u) = usb_dir {
        candidates.push(u.join("input_current_limit"));
    }
    for path in candidates {
        if !node_writable_regular(&path) {
            continue;
        }
        let Some(raw) = read_num(&path).filter(|&v| v > 0) else { continue };
        let microamp = raw > 100_000;
        let stock_ma = if microamp { raw / 1000 } else { raw };
        if stock_ma <= 0 {
            continue;
        }
        return Some(GenericCapNode { path, stock_raw: raw, stock_ma, microamp });
    }
    None
}

/// Probe generic `power_supply` capabilities; `Some` with `cap_node=None` is read-only mode.
pub fn discover_generic(env: &SysEnv) -> Option<GenericCaps> {
    let (batt_dir, usb_dir) = locate_generic_dirs(env)?;
    let cap_node = probe_cap_node(&batt_dir, usb_dir.as_deref());
    let cell_series = probe_cell_series_from_ps(&batt_dir).map_or(0, |(s, _)| s);
    Some(GenericCaps { batt_dir, cap_node, cell_series })
}

/// True when a genuine standard Linux `power_supply` battery directory is present.
pub fn generic_sysfs_available(env: &SysEnv) -> bool {
    locate_generic_dirs(env).is_some()
}

fn read_charge_type(usb_dir: Option<&Path>, batt_dir: &Path, wired_online: i64) -> i64 {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(u) = usb_dir {
        for f in ["usb_type", "real_type", "charge_type"] {
            if let Some(v) = read_trimmed(&u.join(f)) {
                if !v.is_empty() {
                    candidates.push(v);
                }
            }
        }
    }
    if let Some(v) = read_trimmed(&batt_dir.join("charge_type")) {
        if !v.is_empty() {
            candidates.push(v);
        }
    }
    for c in candidates {
        let u = c.to_ascii_uppercase();
        if u.contains("SVOOC") || u.contains("VOOC") {
            return 14;
        }
        if u.contains("UFCS") {
            return 15;
        }
        if u.contains("PD") {
            return 6;
        }
        if u.contains("DCP") {
            return 4;
        }
        if u.contains("SDP") || u == "USB" {
            return 1;
        }
    }
    if wired_online == 1 { 4 } else { 1 }
}

/// Read standard `power_supply` battery + USB telemetry (no voter / battery_log dependency).
pub fn read_generic_telemetry(env: &SysEnv) -> GenericTelemetry {
    let Some((batt_dir, usb_dir)) = locate_generic_dirs(env) else {
        return GenericTelemetry::default();
    };
    let v_raw = read_num(&batt_dir.join("voltage_now")).unwrap_or(0);
    let vbat_mv = raw_to_mv(v_raw);
    let capacity = read_num(&batt_dir.join("capacity"));
    let (ui_soc, batt_soc) = if let Some(c) = capacity {
        (c.clamp(0, 100), c.clamp(0, 100))
    } else {
        let cn = read_num(&batt_dir.join("charge_now")).unwrap_or(0);
        let cf = read_num(&batt_dir.join("charge_full")).unwrap_or(0);
        let pct = if cf > 0 { (cn.saturating_mul(100) / cf).clamp(0, 100) } else { 0 };
        (pct, pct)
    };
    let temp_raw = read_num(&batt_dir.join("temp")).unwrap_or(0);
    let batt_temp01 = if temp_raw.abs() > 500 { temp_raw / 100 } else { temp_raw };
    let status = read_trimmed(&batt_dir.join("status")).unwrap_or_default();

    let mut saw_online_node = false;
    let mut any_online = false;
    if let Some(parent) = batt_dir.parent() {
        for d in sorted_child_dirs(parent) {
            let ty = supply_type(&d);
            let name_is_supply = matches!(
                d.file_name().and_then(|s| s.to_str()).unwrap_or(""),
                "usb" | "ac" | "wireless" | "mains"
            );
            if matches!(ty.as_str(), "USB" | "Mains" | "Wireless") || name_is_supply {
                if let Some(v) = read_num(&d.join("online")) {
                    saw_online_node = true;
                    if v == 1 {
                        any_online = true;
                    }
                }
            }
        }
    }
    let wired_online = if saw_online_node {
        i64::from(any_online)
    } else {
        i64::from(status.eq_ignore_ascii_case("Charging"))
    };

    let i_raw = read_num(&batt_dir.join("current_now")).unwrap_or(0);
    let cur_ma = raw_current_to_ma(i_raw);
    // Linux current_now is positive on most charging ICs; normalize to BatteryLog convention
    // (negative while charging, positive while discharging).
    let ibat_ma_raw = if status.eq_ignore_ascii_case("Discharging") {
        cur_ma
    } else if status.eq_ignore_ascii_case("Charging") || wired_online == 1 {
        -cur_ma
    } else {
        cur_ma
    };

    let charge_type = read_charge_type(usb_dir.as_deref(), &batt_dir, wired_online);
    let mut vbus_mv = 0;
    let mut adp_power_mw = 0;
    if let Some(u) = usb_dir.as_deref() {
        vbus_mv = read_num(&u.join("voltage_now")).map_or(0, raw_to_mv);
        let ic_ma = read_num(&u.join("current_max"))
            .or_else(|| read_num(&u.join("current_now")))
            .map_or(0, raw_current_to_ma);
        if vbus_mv > 0 && ic_ma > 0 {
            adp_power_mw = (vbus_mv.saturating_mul(ic_ma) / 1000).clamp(0, 300_000);
        }
    }

    GenericTelemetry {
        vbat_mv,
        ibat_ma_raw,
        ui_soc,
        batt_soc,
        batt_temp01,
        shell_temp01: batt_temp01,
        wired_online,
        charge_type,
        vbus_mv,
        adp_power_mw,
        valid: vbat_mv > 0,
    }
}

/// Pure safety gate: cap only when strictly safer/lower than stock; otherwise `None` (restore stock).
pub fn decide_generic_cap(input: &GenericGateInput) -> Option<i64> {
    if input.cap_ma <= 0 || !input.wired_online || input.high_temp_hold {
        return None;
    }
    if !(GENERIC_CAP_MIN_TEMP_01C..GENERIC_CAP_HARD_TEMP_MAX_01C).contains(&input.batt_temp01) {
        return None;
    }
    if input.vbat_mv <= 0 || input.soc < 0 || input.soc > GENERIC_CAP_MAX_SOC {
        return None;
    }
    let per_cell_mv = if input.cell_series == 2 {
        input.vbat_mv / 2
    } else {
        input.vbat_mv
    };
    if per_cell_mv > GENERIC_CAP_MAX_CELL_MV {
        return None;
    }
    if input.target_raw <= 0 || input.target_raw >= input.stock_raw {
        return None;
    }
    Some(input.target_raw)
}

/// Apply a desired generic cap or restore stock. Never raises current above saved original.
/// Returns currently applied cap in mA (`0` when restored / read-only).
pub fn apply_generic_cap_step(env: &SysEnv, caps: &GenericCaps, input: &GenericGateInput) -> i64 {
    let Some(node) = caps.cap_node.as_ref() else {
        if !env.dry_run {
            let _ = restore_generic_cap(env);
        }
        return 0;
    };
    let existing = read_cap_state(env).filter(|st| st.path == node.path);
    let live_raw = read_num(&node.path).unwrap_or(node.stock_raw);

    if let Some(target_raw) = decide_generic_cap(input) {
        let orig_raw = existing.as_ref().map_or(live_raw, |st| st.orig_raw);
        if target_raw <= 0 || target_raw >= orig_raw {
            if !env.dry_run {
                let _ = restore_generic_cap(env);
            }
            return 0;
        }
        let applied_ma = node.raw_to_ma(target_raw);
        if target_raw > live_raw {
            // Never raise current above the node's current setting.
            return 0;
        }
        if target_raw == live_raw {
            if !env.dry_run {
                let _ = write_cap_state(
                    env,
                    &GenericCapState {
                        path: node.path.clone(),
                        orig_raw,
                        microamp: node.microamp,
                        applied_ma,
                    },
                );
            }
            return applied_ma;
        }
        if env.dry_run {
            return applied_ma;
        }
        if write_raw_line(&node.path, &target_raw.to_string()).is_ok() {
            let _ = write_cap_state(
                env,
                &GenericCapState {
                    path: node.path.clone(),
                    orig_raw,
                    microamp: node.microamp,
                    applied_ma,
                },
            );
            return applied_ma;
        }
        return 0;
    }

    if !env.dry_run {
        let need_restore = existing.as_ref().is_some_and(|st| st.applied_ma != 0 || live_raw != st.orig_raw);
        if need_restore {
            let _ = restore_generic_cap(env);
        }
    }
    0
}

/// Saved original raw value for `path` (survives service restarts while cap is active).
pub fn effective_stock_raw(env: &SysEnv, path: &Path) -> Option<i64> {
    read_cap_state(env)
        .filter(|st| st.path == path)
        .map(|st| st.orig_raw)
}

/// Restore the saved original raw value back to its exact saved node path (never above orig).
pub fn restore_generic_cap(env: &SysEnv) -> bool {
    let Some(mut st) = read_cap_state(env) else { return true };
    if st.orig_raw <= 0 || !st.path.is_file() {
        return false;
    }
    if !env.dry_run {
        if write_raw_line(&st.path, &st.orig_raw.to_string()).is_err() {
            return false;
        }
        st.applied_ma = 0;
        let _ = write_cap_state(env, &st);
    }
    true
}

/// Compute `GENERIC_*` status fields (pure read of sysfs + saved state file).
pub fn generic_status_snapshot(env: &SysEnv, is_generic_route: bool, cap_ma: i64) -> GenericStatusInfo {
    let node = discover_generic(env).and_then(|c| c.cap_node);
    let st = read_cap_state(env);
    let matching_st = node.as_ref().and_then(|n| st.as_ref().filter(|s| s.path == n.path));
    let stock_ma = matching_st
        .map(|s| {
            if s.microamp { s.orig_raw / 1000 } else { s.orig_raw }
        })
        .or_else(|| node.as_ref().map(|n| n.stock_ma))
        .unwrap_or(0);
    let applied_ma = if is_generic_route {
        matching_st.map_or(0, |s| s.applied_ma)
    } else {
        0
    };
    let mode = if is_generic_route && cap_ma > 0 && node.is_some() { "cap" } else { "readonly" };
    let node_str = if is_generic_route {
        node.as_ref().map_or_else(String::new, |n| n.path.display().to_string())
    } else {
        String::new()
    };
    GenericStatusInfo {
        mode,
        node: node_str,
        stock_ma,
        max_ma: if is_generic_route { cap_ma.max(0) } else { 0 },
        applied_ma,
    }
}
