// SPDX-License-Identifier: GPL-2.0-only
// Screen-on fast-charge assistance and cool-down unlock for the A17 direct route.
// Independent implementation for OplusChargeBoost; no refresh-rate control.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::sys::{epoch_secs, read_trimmed, SysEnv};

#[derive(Default)]
pub struct ChargeAssistRt {
    screen_on: bool,
    scr_on: bool,
    scr_way: String,
    scr_log: String,
    scr_fail_at: i64,
    cool_low_at: i64,
    cool_prev_p: f64,
    cool_attach: i64,
    cool_level: i64,
    cool_pause_until: i64,
}

fn run_dir(env: &SysEnv) -> &Path {
    &env.thermal_rewrite_dir
}

fn ensure_run_dir(env: &SysEnv) -> bool {
    fs::create_dir_all(run_dir(env)).is_ok()
}

fn now_secs() -> i64 {
    epoch_secs() as i64
}

fn write_screen_state(env: &SysEnv, state: &str) {
    let _ = fs::write(run_dir(env).join("scr.state"), state);
}

fn clear_screen_state(env: &SysEnv) {
    let _ = fs::remove_file(run_dir(env).join("scr.state"));
}

fn write_node(path: &Path, value: &str) -> bool {
    fs::write(path, value).is_ok()
}

fn write_proc(path: &Path, value: &str) -> bool {
    let Ok(mut file) = fs::OpenOptions::new().write(true).open(path) else {
        return false;
    };
    file.write_all(value.as_bytes()).is_ok()
}

pub fn screen_on(env: &SysEnv) -> bool {
    let mut found = false;
    let mut maximum = 0i64;
    if let Ok(entries) = fs::read_dir(&env.backlight_dir) {
        for entry in entries.flatten() {
            for name in ["actual_brightness", "brightness"] {
                if let Some(value) =
                    read_trimmed(&entry.path().join(name)).and_then(|raw| raw.parse::<i64>().ok())
                {
                    found = true;
                    maximum = maximum.max(value);
                }
            }
        }
    }
    if found {
        return maximum > 0;
    }
    if let Some(value) = read_trimmed(&env.fb_blank_file).and_then(|raw| raw.parse::<i64>().ok()) {
        return value == 0;
    }
    true
}

fn is_input_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.contains("/usb/")
        || text.contains("/charger/")
        || text.contains("/pc_port/")
        || text.contains("/wireless/")
        || text.contains("input_current_limit")
}

fn is_votable(path: &Path) -> bool {
    let parent_name = path
        .parent()
        .and_then(|parent| parent.file_name())
        .map(|name| name.to_string_lossy().to_ascii_uppercase())
        .unwrap_or_default();
    path.to_string_lossy().contains("/oplus-votable/") || parent_name.contains("FCC")
}

fn active_path(path: &Path) -> Option<PathBuf> {
    if path.file_name().map(|name| name == "force_val").unwrap_or(false) {
        let candidate = path.with_file_name("force_active");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn fcc_active(path: &Path) -> bool {
    active_path(path)
        .and_then(|candidate| read_trimmed(&candidate))
        .map(|value| value == "1")
        .unwrap_or(true)
}

fn fcc_write(path: &Path, value: i64) -> bool {
    if let Some(active) = active_path(path) {
        if !write_proc(&active, "1\n") {
            return false;
        }
    }
    write_proc(path, &format!("{}\n", value))
}

fn restore_fcc(path: &Path, value: &str, active: Option<&str>) {
    if is_votable(path) {
        let _ = write_proc(path, &format!("{}\n", value));
    } else {
        let _ = write_node(path, value);
    }
    if let Some(active_path) = active_path(path) {
        if let Some(active) = active {
            if is_votable(path) {
                let _ = write_proc(&active_path, &format!("{}\n", active));
            } else {
                let _ = write_node(&active_path, active);
            }
        }
    }
}

fn original_line(path: &Path, raw: &str) -> String {
    let active = active_path(path)
        .and_then(|candidate| read_trimmed(&candidate))
        .unwrap_or_else(|| "-".into());
    format!("{}|{}|{}\n", path.display(), raw, active)
}

fn fcc_read_ma(path: &Path) -> Option<i64> {
    let raw = read_trimmed(path)?.parse::<i64>().ok()?;
    let magnitude = raw.abs();
    let text = path.to_string_lossy();
    if is_votable(path) {
        return Some(if magnitude > 100000 { raw / 1000 } else { raw });
    }
    if magnitude > 100000 {
        return Some(raw / 1000);
    }
    let milliamp_node = text.contains("oplus_chg")
        || text.contains("bcc_current")
        || text.contains("bcc_max")
        || text.contains("normal_current_now")
        || text.contains("chg_current_max")
        || text.contains("charge_control_limit")
        || text.contains("step_charging");
    Some(if milliamp_node { raw } else { raw / 1000 })
}

fn fcc_unit_is_ua(path: &Path, raw: i64) -> bool {
    if is_votable(path) {
        return false;
    }
    if raw > 100000 {
        return true;
    }
    let text = path.to_string_lossy();
    !(text.contains("oplus_chg")
        || text.contains("bcc_current")
        || text.contains("bcc_max")
        || text.contains("normal_current_now")
        || text.contains("step_charging_current")
        || text.contains("input_current_limit")
        || text.contains("charger/current_max"))
}

fn fcc_candidates(env: &SysEnv) -> Vec<PathBuf> {
    let candidates = [
        env.vot_dir.join("WIRED_FCC/force_val"),
        env.vot_dir.join("WLS_FCC/force_val"),
        env.vot_dir.join("FCC/force_val"),
        env.ps_root.join("battery/constant_charge_current_max"),
        env.ps_root.join("battery/constant_charge_current"),
        env.ps_root.join("battery/bcc_current"),
        env.ps_root.join("battery/bcc_max"),
        env.ps_root.join("battery/current_max"),
        env.ps_root.join("usb/current_max"),
        env.oplus_chg_batt_dir.join("bcc_current"),
        env.oplus_chg_batt_dir.join("bcc_max"),
        env.oplus_chg_batt_dir.join("normal_current_now"),
        env.oplus_chg_batt_dir.join("chg_current_max"),
        env.oplus_chg_batt_dir.join("current_max"),
    ];
    candidates
        .into_iter()
        .filter(|path| path.is_file() && !is_input_path(path))
        .collect()
}

fn screen_node() -> Option<PathBuf> {
    for path in [
        "/sys/module/oplus_chg/parameters/ignore_screen_state",
        "/sys/module/oplus_chg_v2/parameters/ignore_screen_state",
        "/sys/module/oplus_charge/parameters/ignore_screen_state",
        "/sys/module/oplus_chg/parameters/chg_ignore_screen_state",
    ] {
        let candidate = PathBuf::from(path);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn bad_node(env: &SysEnv, path: &Path) -> bool {
    fs::read_to_string(run_dir(env).join("scr.bad"))
        .map(|text| text.lines().any(|line| line.trim() == path.to_string_lossy()))
        .unwrap_or(false)
}

fn mark_bad(env: &SysEnv, path: &Path) {
    let file = run_dir(env).join("scr.bad");
    let mut text = fs::read_to_string(&file).unwrap_or_default();
    if !text.lines().any(|line| line.trim() == path.to_string_lossy()) {
        text.push_str(&format!("{}\n", path.display()));
        let _ = fs::write(&file, text);
    }
}

fn learned_node(env: &SysEnv) -> Option<PathBuf> {
    let raw = read_trimmed(&run_dir(env).join("fcc.node"))?;
    let path = PathBuf::from(raw);
    (path.is_file() && !bad_node(env, &path)).then_some(path)
}

fn pick_fcc(env: &SysEnv, minimum: i64) -> Option<(PathBuf, i64)> {
    let mut candidates = fcc_candidates(env);
    if let Some(learned) = learned_node(env) {
        candidates.retain(|path| path != &learned);
        candidates.insert(0, learned);
    }
    for path in candidates {
        if bad_node(env, &path) {
            continue;
        }
        if let Some(value) = fcc_read_ma(&path) {
            if value >= minimum {
                return Some((path, value));
            }
            if is_votable(&path) && active_path(&path).is_some() {
                return Some((path, 12000));
            }
        }
    }
    None
}

fn learn_fcc(env: &SysEnv, minimum: i64) {
    let Some((path, observed)) = pick_fcc(env, minimum) else {
        return;
    };
    let value = observed.min(12000);
    let node_file = run_dir(env).join("fcc.node");
    let previous = fs::read_to_string(&node_file).unwrap_or_default();
    if previous.trim() != path.to_string_lossy() {
        let _ = fs::remove_file(run_dir(env).join("fcc.norm"));
        let _ = fs::write(&node_file, format!("{}\n", path.display()));
    }
    let norm_file = run_dir(env).join("fcc.norm");
    let old = fs::read_to_string(&norm_file)
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok())
        .unwrap_or(0);
    if value > old {
        let _ = fs::write(&norm_file, format!("{}\n", value));
    }
}

fn restore_original_file(env: &SysEnv) {
    let file = run_dir(env).join("scr.orig");
    if let Ok(text) = fs::read_to_string(&file) {
        for line in text.lines() {
            let mut parts = line.split('|');
            let (Some(path), Some(value)) = (parts.next(), parts.next()) else {
                continue;
            };
            let active = parts.next();
            let path = PathBuf::from(path);
            if path.exists() {
                restore_fcc(&path, value, active);
            }
        }
    }
    let _ = fs::remove_file(&file);
}

fn release_screen(env: &SysEnv, rt: &mut ChargeAssistRt) {
    restore_original_file(env);
    let _ = fs::remove_file(run_dir(env).join("scr.way"));
    let _ = fs::remove_file(run_dir(env).join("scr.bad"));
    clear_screen_state(env);
    rt.scr_on = false;
    rt.scr_way.clear();
}

fn bcc_node(env: &SysEnv) -> Option<PathBuf> {
    [
        env.oplus_chg_batt_dir.join("bcc_current"),
        env.ps_batt_dir.join("bcc_current"),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

fn bcc_target_ma(env: &SysEnv, cfg: &Config) -> i64 {
    let cap = read_trimmed(&env.opluschargeboost_param_dir.join("svooc_ibus_ma"))
        .and_then(|text| text.parse::<i64>().ok())
        .filter(|value| *value >= 2500)
        .unwrap_or(cfg.svooc_cap_max);
    cap.clamp(2500, 12000)
}

fn apply_bcc_fallback(env: &SysEnv, cfg: &Config, rt: &mut ChargeAssistRt) -> i32 {
    let Some(node) = bcc_node(env) else {
        return 2;
    };
    if bad_node(env, &node) {
        return 2;
    }
    let target = bcc_target_ma(env, cfg);
    if target < 2500 {
        return 2;
    }
    let Some(raw) = read_trimmed(&node).and_then(|text| text.parse::<i64>().ok()) else {
        return 1;
    };
    if raw > 0 && raw >= target * 3 / 4 {
        let _ = fs::write(run_dir(env).join("scr.way"), "bcc");
        rt.scr_on = true;
        rt.scr_way = "bcc".into();
        return 0;
    }
    let original = run_dir(env).join("scr.orig");
    if !original.exists() {
        let _ = fs::write(&original, original_line(&node, &raw.to_string()));
    }
    if write_node(&node, &format!("{}\n", target)) {
        if let Some(now) = read_trimmed(&node).and_then(|text| text.parse::<i64>().ok()) {
            if now >= target * 8 / 10 && now <= target * 3 {
                let _ = fs::write(run_dir(env).join("scr.way"), "bcc");
                rt.scr_on = true;
                rt.scr_way = "bcc".into();
                return 0;
            }
        }
    }
    mark_bad(env, &node);
    restore_original_file(env);
    rt.scr_on = false;
    rt.scr_way.clear();
    1
}

fn apply_screen(env: &SysEnv, cfg: &Config, rt: &mut ChargeAssistRt) -> i32 {
    if let Some(kernel_node) = screen_node() {
        let original = run_dir(env).join("scr.orig");
        let had_original = original.exists();
        if !had_original {
            if let Some(value) = read_trimmed(&kernel_node) {
                let _ = fs::write(
                    &original,
                    format!("{}|{}\n", kernel_node.display(), value),
                );
            }
        }
        let written = write_node(&kernel_node, "1")
            && read_trimmed(&kernel_node).as_deref() == Some("1");
        if written {
            let _ = fs::write(run_dir(env).join("scr.way"), "kernel");
            rt.scr_on = true;
            rt.scr_way = "kernel".into();
            return 0;
        }
        if !had_original {
            let _ = fs::remove_file(&original);
        }
        // Kernel parameter exists but is not writable; fall back to FCC/bcc.
    }

    if let Some(path) = learned_node(env) {
        let target = fs::read_to_string(run_dir(env).join("fcc.norm"))
            .ok()
            .and_then(|text| text.trim().parse::<i64>().ok())
            .map(|value| value.min(12000))
            .unwrap_or(0);
        if target >= 2500 {
            if let Some(current) = fcc_read_ma(&path) {
                if current >= target * 3 / 4 && fcc_active(&path) {
                    let _ = fs::write(run_dir(env).join("scr.way"), "fcc");
                    rt.scr_on = true;
                    rt.scr_way = "fcc".into();
                    return 0;
                }
                let original = run_dir(env).join("scr.orig");
                if !original.exists() {
                    let raw = read_trimmed(&path).unwrap_or_else(|| current.to_string());
                    let _ = fs::write(&original, original_line(&path, &raw));
                }
                let raw = read_trimmed(&path)
                    .and_then(|text| text.parse::<i64>().ok())
                    .unwrap_or(current);
                let value = if fcc_unit_is_ua(&path, raw) {
                    target * 1000
                } else {
                    target
                };
                if fcc_write(&path, value) {
                    if let Some(now) = fcc_read_ma(&path) {
                        if now >= target * 8 / 10 && now <= target * 3 {
                            let _ = fs::write(run_dir(env).join("scr.way"), "fcc");
                            rt.scr_on = true;
                            rt.scr_way = "fcc".into();
                            return 0;
                        }
                    }
                }
                mark_bad(env, &path);
                restore_original_file(env);
                rt.scr_on = false;
                rt.scr_way.clear();
            }
        }
    }

    apply_bcc_fallback(env, cfg, rt)
}
fn screen_tick(env: &SysEnv, cfg: &Config, rt: &mut ChargeAssistRt, charging: bool) {
    let master = cfg.charge_accel_enable == 1;
    let enabled = master && cfg.screen_fast_charge == 1;
    if !enabled || !charging {
        if rt.scr_on || run_dir(env).join("scr.orig").exists() {
            release_screen(env, rt);
        }
        let state = if !master {
            "master_off"
        } else if cfg.screen_fast_charge != 1 {
            "disabled"
        } else {
            "not_charging"
        };
        write_screen_state(env, state);
        return;
    }
    if !rt.screen_on {
        learn_fcc(env, 500);
        if screen_node().is_some() && rt.scr_on {
            release_screen(env, rt);
        }
        write_screen_state(env, "screen_off");
        return;
    }
    learn_fcc(env, 2500);
    match apply_screen(env, cfg, rt) {
        0 => {
            if rt.scr_log != rt.scr_way {
                rt.scr_log = rt.scr_way.clone();
            }
            write_screen_state(env, &rt.scr_way.clone());
        }
        2 => {
            if rt.screen_on && rt.scr_log != "wait" {
                rt.scr_log = "wait".into();
            }
            write_screen_state(env, "waiting");
        }
        _ => {
            if rt.scr_on {
                release_screen(env, rt);
            }
            if rt.screen_on {
                let now = now_secs();
                if rt.scr_log != "fail" || now - rt.scr_fail_at >= 1800 {
                    rt.scr_log = "fail".into();
                    rt.scr_fail_at = now;
                }
            }
            write_screen_state(env, "failed");
        }
    }
}

fn cool_node(env: &SysEnv) -> Option<PathBuf> {
    let mut candidates = vec![
        env.oplus_chg_batt_dir.join("cool_down"),
        env.oplus_chg_batt_dir.join("oplus_cool_down"),
    ];
    if let Some(parent) = env.oplus_chg_batt_dir.parent() {
        candidates.push(parent.join("charger/cool_down"));
    }
    candidates.into_iter().find(|path| path.exists())
}

fn restore_cool(env: &SysEnv) {
    let file = run_dir(env).join("cool.orig");
    if let Ok(text) = fs::read_to_string(&file) {
        for line in text.lines() {
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() >= 2 && Path::new(parts[0]).exists() {
                let _ = write_node(Path::new(parts[0]), &format!("{}\n", parts[1]));
            }
        }
    }
    let _ = fs::remove_file(&file);
}

fn battery_power_w(env: &SysEnv) -> Option<f64> {
    let battery = crate::sys::read_battery_log(env)?;
    Some((battery.vbat_mv as f64 * battery.ibat_raw.abs() as f64) / 1_000_000.0)
}

fn battery_temp_c(env: &SysEnv) -> Option<i64> {
    crate::sys::read_battery_log(env).map(|battery| battery.batt_temp / 10)
}

fn cool_tick(env: &SysEnv, cfg: &Config, rt: &mut ChargeAssistRt, charging: bool, now: i64) {
    let Some(node) = cool_node(env) else {
        return;
    };
    let Some(current) = read_trimmed(&node).and_then(|text| text.parse::<i64>().ok()) else {
        return;
    };
    if cfg.charge_accel_enable != 1 || cfg.cool_down_unlock != 1 || !charging {
        if run_dir(env).join("cool.orig").exists() {
            restore_cool(env);
        }
        rt.cool_attach = 0;
        rt.cool_low_at = 0;
        return;
    }
    let original = run_dir(env).join("cool.orig");
    if let Ok(text) = fs::read_to_string(&original) {
        let parts: Vec<&str> = text.trim().split('|').collect();
        if parts.len() >= 4 {
            let at: i64 = parts[2].parse().unwrap_or(0);
            if now < at {
                let _ = fs::remove_file(&original);
            } else if current != 0 {
                let _ = fs::remove_file(&original);
                let _ = fs::write(run_dir(env).join("cool.wait"), format!("{}|60\n", now));
                rt.cool_attach = 0;
                rt.cool_low_at = 0;
                return;
            } else if now - at >= 20 {
                let previous_power: f64 = parts[3].parse().unwrap_or(0.0);
                let power = battery_power_w(env).unwrap_or(0.0);
                if power < previous_power + 0.2 {
                    restore_cool(env);
                    let file = run_dir(env).join("cool.bad");
                    let count = fs::read_to_string(&file)
                        .ok()
                        .and_then(|value| {
                            value
                                .split('|')
                                .nth(1)
                                .and_then(|part| part.trim().parse::<i64>().ok())
                        })
                        .unwrap_or(0)
                        + 1;
                    let _ = fs::write(&file, format!("{}|{}\n", now, count));
                    let _ = fs::write(run_dir(env).join("cool.wait"), format!("{}|120\n", now));
                    rt.cool_attach = 0;
                    rt.cool_low_at = 0;
                    return;
                }
                let _ = fs::remove_file(&original);
                let _ = fs::remove_file(run_dir(env).join("cool.bad"));
                rt.cool_pause_until = now + 60;
                rt.cool_low_at = 0;
                return;
            } else {
                return;
            }
        } else {
            let _ = fs::remove_file(&original);
        }
    }
    if current == 0 {
        rt.cool_low_at = 0;
        rt.cool_attach = 0;
        return;
    }
    let bad_count = fs::read_to_string(run_dir(env).join("cool.bad"))
        .ok()
        .and_then(|value| {
            value
                .split('|')
                .nth(1)
                .and_then(|part| part.trim().parse::<i64>().ok())
        })
        .unwrap_or(0);
    if bad_count >= 3 {
        return;
    }
    if let Ok(text) = fs::read_to_string(run_dir(env).join("cool.wait")) {
        let parts: Vec<&str> = text.trim().split('|').collect();
        if parts.len() >= 2 {
            let at: i64 = parts[0].parse().unwrap_or(0);
            let cooldown: i64 = parts[1].parse().unwrap_or(60);
            if now < at {
                let _ = fs::remove_file(run_dir(env).join("cool.wait"));
            } else if now - at < cooldown {
                return;
            } else {
                let _ = fs::remove_file(run_dir(env).join("cool.wait"));
            }
        }
    }
    if rt.cool_attach == 0 || now < rt.cool_attach {
        rt.cool_attach = now;
        rt.cool_low_at = 0;
        return;
    }
    if now - rt.cool_attach < 30 {
        return;
    }
    if rt.cool_pause_until > now {
        return;
    }
    let temperature = battery_temp_c(env).unwrap_or(0);
    if temperature >= 40 {
        rt.cool_low_at = 0;
        return;
    }
    let power = battery_power_w(env).unwrap_or(0.0);
    if power <= 0.0 || power >= 30.0 {
        rt.cool_low_at = 0;
        return;
    }
    if rt.cool_low_at == 0 || rt.cool_level != current || now - rt.cool_low_at > 45 {
        rt.cool_level = current;
        rt.cool_low_at = now;
        return;
    }
    if now - rt.cool_low_at < 8 {
        return;
    }
    let _ = fs::write(
        &original,
        format!("{}|{}|{}|{:.2}\n", node.display(), current, now, power),
    );
    if write_node(&node, "0\n")
        && read_trimmed(&node).and_then(|text| text.parse::<i64>().ok()) == Some(0)
    {
        rt.cool_prev_p = power;
        rt.cool_pause_until = now + 60;
        rt.cool_low_at = 0;
    } else {
        let _ = fs::remove_file(&original);
    }
}

pub fn tick(env: &SysEnv, cfg: &Config, rt: &mut ChargeAssistRt, charging: bool) {
    tick_at(env, cfg, rt, charging, now_secs());
}

pub fn tick_at(
    env: &SysEnv,
    cfg: &Config,
    rt: &mut ChargeAssistRt,
    charging: bool,
    now: i64,
) {
    if !ensure_run_dir(env) {
        return;
    }
    let screen = screen_on(env);
    rt.screen_on = screen;
    screen_tick(env, cfg, rt, charging);
    cool_tick(env, cfg, rt, charging, now);
}

pub fn cleanup(env: &SysEnv, rt: &mut ChargeAssistRt) {
    release_screen(env, rt);
    clear_screen_state(env);
    restore_cool(env);
}

#[derive(Clone, Debug)]
pub struct ChargeAssistStatus {
    pub screen_on: bool,
    pub scr_way: String,
    pub screen_state: String,
    pub fcc_target_ma: Option<i64>,
    pub cool_down: Option<i64>,
    pub cool_unlocked: bool,
}

pub fn status(env: &SysEnv) -> ChargeAssistStatus {
    let scr_way = read_trimmed(&run_dir(env).join("scr.way")).unwrap_or_default();
    let screen_state = read_trimmed(&run_dir(env).join("scr.state")).unwrap_or_default();
    let fcc_target_ma = read_trimmed(&run_dir(env).join("fcc.norm"))
        .and_then(|text| text.parse::<i64>().ok());
    let cool_down = cool_node(env)
        .and_then(|node| read_trimmed(&node))
        .and_then(|text| text.parse::<i64>().ok());
    ChargeAssistStatus {
        screen_on: screen_on(env),
        scr_way,
        screen_state,
        fcc_target_ma,
        cool_down,
        cool_unlocked: run_dir(env).join("cool.orig").exists(),
    }
}
