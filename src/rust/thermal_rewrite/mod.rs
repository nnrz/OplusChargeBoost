// SPDX-License-Identifier: LicenseRef-MITNC-1.0
// Thermal rewrite subsystem: three-state mode (off / charge-only / always), thermal zone
// spoofing, battery power_supply/uevent spoofing and vendor thermal config overlay.
// Ported and adapted from XiaohaoQvQ/QuickCharge (MITNC-1.0); see THIRD_PARTY_NOTICES.md.

pub mod overlay;
pub mod zones;

use std::fs;

use crate::config::Config;
use crate::sys::{epoch_secs, SysEnv};

pub const SCOPE_CORE: &str = "core";
pub const SCOPE_NONCORE: &str = "noncore";
pub const SCOPE_BATT: &str = "batt";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThermalRewriteCfg {
    /// 0 = off, 1 = charge-only, 2 = always.
    pub mode: u8,
    pub batt_spoof_c: i64,
    pub core_spoof_c: i64,
    pub noncore_spoof_c: i64,
    pub real_stop_c: i64,
    pub overlay_enable: bool,
    pub curve_offset: i64,
}

impl ThermalRewriteCfg {
    pub fn from_config(c: &Config) -> Self {
        Self {
            mode: c.thermal_rewrite_mode,
            batt_spoof_c: c.thermal_batt_spoof,
            core_spoof_c: c.thermal_core_spoof,
            noncore_spoof_c: c.thermal_noncore_spoof,
            real_stop_c: c.thermal_real_stop,
            overlay_enable: c.thermal_overlay_enable == 1,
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
pub struct ThermalRewriteRt {
    last_spoof: u64,
    last_watch: u64,
    last_ns: u64,
    last_uevent: u64,
    wall_latched: bool,
}

fn scope_marker(env: &SysEnv, scope: &str) -> std::path::PathBuf {
    env.thermal_rewrite_dir
        .join(format!("spoof.applied.{}", scope))
}

fn any_spoof_applied(env: &SysEnv) -> bool {
    [SCOPE_CORE, SCOPE_NONCORE, SCOPE_BATT]
        .iter()
        .any(|s| zones::scope_applied(env, s))
}

pub fn cleanup(env: &SysEnv) {
    let zones = zones::scan_zones(env);
    for scope in [SCOPE_CORE, SCOPE_NONCORE, SCOPE_BATT] {
        zones::clear_scope(env, &zones, scope);
    }
    overlay::cleanup(env);
    for scope in [SCOPE_CORE, SCOPE_NONCORE, SCOPE_BATT] {
        let _ = fs::remove_file(scope_marker(env, scope));
    }
    let _ = fs::remove_file(env.thermal_rewrite_dir.join("spoof.battps.list"));
    let _ = fs::remove_file(env.thermal_rewrite_dir.join("spoof.battuevent.list"));
    let _ = fs::remove_file(env.thermal_rewrite_dir.join("spoof.battns.list"));
}

pub fn tick(env: &SysEnv, cfg: &ThermalRewriteCfg, rt: &mut ThermalRewriteRt, charging: bool) {
    let now = epoch_secs();
    if !cfg.enabled() {
        if any_spoof_applied(env) || overlay::any_mounted(env) {
            cleanup(env);
        }
        rt.wall_latched = false;
        return;
    }

    if cfg.overlay_enable {
        if now.saturating_sub(rt.last_watch) >= 15 {
            rt.last_watch = now;
            overlay::mount_watch(env, cfg.curve_offset, cfg.batt_spoof_c > 0);
        }
    } else if overlay::any_mounted(env) {
        overlay::umount_overrides(env);
    }

    let zones = zones::scan_zones(env);
    if !cfg.spoof_active_for(charging) {
        if any_spoof_applied(env) {
            for scope in [SCOPE_CORE, SCOPE_NONCORE, SCOPE_BATT] {
                zones::clear_scope(env, &zones, scope);
            }
        }
        rt.wall_latched = false;
        return;
    }

    // Real battery temperature safety wall (1 °C hysteresis). The sentinel battery
    // zone is never spoofed, so this reading reflects the real battery temperature.
    if let Some(t) = zones::read_real_battery_temp_c(env, &zones) {
        if t >= cfg.real_stop_c {
            rt.wall_latched = true;
        } else if t < cfg.real_stop_c {
            rt.wall_latched = false;
        }
    }

    let batt_allowed = cfg.batt_spoof_c > 0 && !rt.wall_latched;
    if !batt_allowed && zones::scope_applied(env, SCOPE_BATT) {
        zones::clear_scope(env, &zones, SCOPE_BATT);
    }
    if cfg.core_spoof_c <= 0 && zones::scope_applied(env, SCOPE_CORE) {
        zones::clear_scope(env, &zones, SCOPE_CORE);
    }
    if cfg.noncore_spoof_c <= 0 && zones::scope_applied(env, SCOPE_NONCORE) {
        zones::clear_scope(env, &zones, SCOPE_NONCORE);
    }

    if now.saturating_sub(rt.last_spoof) >= 10 {
        rt.last_spoof = now;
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
        if batt_allowed && zones::applied_target(env, SCOPE_BATT) != Some(cfg.batt_spoof_c) {
            zones::apply_scope(env, &zones, SCOPE_BATT, cfg.batt_spoof_c);
        }
    }

    if batt_allowed && zones::scope_applied(env, SCOPE_BATT) {
        if now.saturating_sub(rt.last_ns) >= 60 {
            rt.last_ns = now;
            let _ = zones::mirror_battery_to_namespaces(env);
        }
        if now.saturating_sub(rt.last_uevent) >= 10 {
            rt.last_uevent = now;
            zones::refresh_battery_uevent(env);
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThermalRewriteStatus {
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

pub fn status(env: &SysEnv, cfg: &ThermalRewriteCfg) -> ThermalRewriteStatus {
    let zones = zones::scan_zones(env);
    let mut active: Vec<&str> = Vec::new();
    for (key, scope) in [
        ("batt", SCOPE_BATT),
        ("core", SCOPE_CORE),
        ("noncore", SCOPE_NONCORE),
    ] {
        if zones::scope_applied(env, scope) {
            active.push(key);
        }
    }
    let (hit, total) = overlay::overlay_state(env);
    let overlay_state = if total == 0 {
        "none"
    } else if hit >= total {
        "active"
    } else if hit > 0 {
        "partial"
    } else {
        "none"
    };
    ThermalRewriteStatus {
        mode: cfg.mode,
        spoof_active: !active.is_empty(),
        scopes: active.join(","),
        batt_target_c: cfg.batt_spoof_c,
        real_batt_c: zones::read_real_battery_temp_c(env, &zones),
        batt_on: zones::scope_applied(env, SCOPE_BATT),
        wall_latched: zones::read_real_battery_temp_c(env, &zones)
            .is_some_and(|t| t >= cfg.real_stop_c),
        overlay_state: overlay_state.to_string(),
        overlay_mounted: hit,
        overlay_total: total,
    }
}
