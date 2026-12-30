// SPDX-License-Identifier: GPL-2.0-only
// Thermal guard: applies an independent, opt-in temperature presentation policy
// and vendor configuration overlay while keeping a real battery safety wall.
// This implementation is original to OplusChargeBoost.

pub mod overlay;
pub mod zones;

use std::fs;
use std::path::PathBuf;

use crate::config::Config;
use crate::sys::{epoch_secs, SysEnv};

pub const SCOPE_CORE: &str = "core";
pub const SCOPE_NONCORE: &str = "noncore";
pub const SCOPE_BATT: &str = "batt";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThermalGuardCfg {
    pub mode: u8,
    pub batt_spoof_c: i64,
    pub core_spoof_c: i64,
    pub noncore_spoof_c: i64,
    pub real_stop_c: i64,
    pub overlay_enable: bool,
    pub curve_offset: i64,
}

impl ThermalGuardCfg {
    pub fn from_config(c: &Config) -> Self {
        let master = c.charge_accel_enable == 1;
        Self {
            mode: if master { c.thermal_rewrite_mode } else { 0 },
            batt_spoof_c: c.thermal_batt_spoof,
            core_spoof_c: c.thermal_core_spoof,
            noncore_spoof_c: c.thermal_noncore_spoof,
            real_stop_c: c.thermal_real_stop,
            overlay_enable: master && c.thermal_overlay_enable == 1,
            curve_offset: c.thermal_curve_offset,
        }
    }

    pub fn enabled(&self) -> bool {
        self.mode != 0
    }

    pub fn spoof_active_for(&self, charging: bool) -> bool {
        self.mode == 2 || (self.mode == 1 && charging)
    }
}

#[derive(Default)]
pub struct ThermalGuardRt {
    next_scope_apply: u64,
    next_overlay_check: u64,
    next_namespace_sync: u64,
    next_uevent_refresh: u64,
    safety_wall: bool,
}

fn state_path(env: &SysEnv, name: &str) -> PathBuf {
    env.thermal_rewrite_dir.join(name)
}

fn scope_marker(env: &SysEnv, scope: &str) -> PathBuf {
    state_path(env, &format!("spoof.applied.{}", scope))
}

fn scope_list(env: &SysEnv, scope: &str) -> PathBuf {
    state_path(env, &format!("spoof.{}.list", scope))
}

fn any_scope_active(env: &SysEnv) -> bool {
    [SCOPE_CORE, SCOPE_NONCORE, SCOPE_BATT]
        .iter()
        .any(|scope| zones::scope_applied(env, scope))
}

fn clear_all_scopes(env: &SysEnv, zones: &[zones::Zone]) {
    for scope in [SCOPE_CORE, SCOPE_NONCORE, SCOPE_BATT] {
        zones::clear_scope(env, zones, scope);
    }
}

fn reset_scope_state(env: &SysEnv) {
    for scope in [SCOPE_CORE, SCOPE_NONCORE, SCOPE_BATT] {
        let _ = fs::remove_file(scope_marker(env, scope));
        let _ = fs::remove_file(scope_list(env, scope));
    }
}

pub fn cleanup(env: &SysEnv) {
    let zones = zones::scan_zones(env);
    clear_all_scopes(env, &zones);
    overlay::cleanup(env);
    reset_scope_state(env);
    for name in [
        "spoof.battps.list",
        "spoof.battuevent.list",
        "spoof.battns.list",
    ] {
        let _ = fs::remove_file(state_path(env, name));
    }
}

pub fn tick(env: &SysEnv, cfg: &ThermalGuardCfg, rt: &mut ThermalGuardRt, charging: bool) {
    let now = epoch_secs();
    if !cfg.enabled() {
        if any_scope_active(env) || overlay::any_mounted(env) {
            cleanup(env);
        }
        rt.safety_wall = false;
        return;
    }

    if cfg.overlay_enable {
        if now.saturating_sub(rt.next_overlay_check) >= 15 {
            rt.next_overlay_check = now;
            overlay::mount_watch(env, cfg.curve_offset, cfg.batt_spoof_c > 0);
        }
    } else if overlay::any_mounted(env) {
        overlay::umount_overrides(env);
    }

    let zones = zones::scan_zones(env);
    if !cfg.spoof_active_for(charging) {
        if any_scope_active(env) {
            clear_all_scopes(env, &zones);
        }
        rt.safety_wall = false;
        return;
    }

    if let Some(real_c) = zones::read_real_battery_temp_c(env, &zones) {
        rt.safety_wall = real_c >= cfg.real_stop_c;
    }

    let battery_allowed = cfg.batt_spoof_c > 0 && !rt.safety_wall;
    if !battery_allowed && zones::scope_applied(env, SCOPE_BATT) {
        zones::clear_scope(env, &zones, SCOPE_BATT);
    }
    if cfg.core_spoof_c <= 0 && zones::scope_applied(env, SCOPE_CORE) {
        zones::clear_scope(env, &zones, SCOPE_CORE);
    }
    if cfg.noncore_spoof_c <= 0 && zones::scope_applied(env, SCOPE_NONCORE) {
        zones::clear_scope(env, &zones, SCOPE_NONCORE);
    }

    if now.saturating_sub(rt.next_scope_apply) >= 10 {
        rt.next_scope_apply = now;
        if cfg.core_spoof_c > 0
            && zones::applied_target(env, SCOPE_CORE) != Some(cfg.core_spoof_c)
        {
            zones::apply_scope(env, &zones, SCOPE_CORE, cfg.core_spoof_c);
        }
        if cfg.noncore_spoof_c > 0
            && zones::applied_target(env, SCOPE_NONCORE) != Some(cfg.noncore_spoof_c)
        {
            zones::apply_scope(env, &zones, SCOPE_NONCORE, cfg.noncore_spoof_c);
        }
        if battery_allowed
            && zones::applied_target(env, SCOPE_BATT) != Some(cfg.batt_spoof_c)
        {
            zones::apply_scope(env, &zones, SCOPE_BATT, cfg.batt_spoof_c);
        }
    }

    if battery_allowed && zones::scope_applied(env, SCOPE_BATT) {
        if now.saturating_sub(rt.next_namespace_sync) >= 60 {
            rt.next_namespace_sync = now;
            let _ = zones::mirror_battery_to_namespaces(env);
        }
        if now.saturating_sub(rt.next_uevent_refresh) >= 10 {
            rt.next_uevent_refresh = now;
            zones::refresh_battery_uevent(env);
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThermalGuardStatus {
    pub mode: u8,
    pub spoof_active: bool,
    pub scopes: String,
    pub batt_target_c: i64,
    pub real_batt_c: Option<i64>,
    pub batt_on: bool,
    pub wall_latched: bool,
    pub overlay_state: String,
    pub overlay_mounted: usize,
    pub overlay_total: usize,
}

pub fn status(env: &SysEnv, cfg: &ThermalGuardCfg) -> ThermalGuardStatus {
    let zones = zones::scan_zones(env);
    let mut active = Vec::new();
    for (label, scope) in [
        ("batt", SCOPE_BATT),
        ("core", SCOPE_CORE),
        ("noncore", SCOPE_NONCORE),
    ] {
        if zones::scope_applied(env, scope) {
            active.push(label);
        }
    }
    let (mounted, total) = overlay::overlay_state(env);
    let overlay_state = if total == 0 {
        "none"
    } else if mounted >= total {
        "active"
    } else if mounted > 0 {
        "partial"
    } else {
        "none"
    };
    let real_batt = zones::read_real_battery_temp_c(env, &zones);
    ThermalGuardStatus {
        mode: cfg.mode,
        spoof_active: !active.is_empty(),
        scopes: active.join(","),
        batt_target_c: cfg.batt_spoof_c,
        real_batt_c: real_batt,
        batt_on: zones::scope_applied(env, SCOPE_BATT),
        wall_latched: real_batt.is_some_and(|t| t >= cfg.real_stop_c),
        overlay_state: overlay_state.to_string(),
        overlay_mounted: mounted,
        overlay_total: total,
    }
}
