// SPDX-License-Identifier: LicenseRef-MITNC-1.0
// Screen-on fast charge (ignore_screen_state / FCC writeback) and cool_down unlock.
// Adapted from XiaohaoQvQ/QuickCharge features.rs (MITNC-1.0); see THIRD_PARTY_NOTICES.md.
// Refresh-rate control (hz_* / mcfr) is intentionally NOT ported.
// Only active on the A17 direct-cap route where no full feedback controller owns current nodes.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::sys::{epoch_secs, read_trimmed, SysEnv};

#[derive(Default)]
pub struct ChargeAccelRt {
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

fn write_node(p: &Path, s: &str) -> bool {
    fs::write(p, s).is_ok()
}

fn fcc_write_proc(p: &Path, s: &str) -> bool {
    let Ok(mut f) = fs::OpenOptions::new().write(true).open(p) else {
        return false;
    };
    f.write_all(s.as_bytes()).is_ok()
}

pub fn screen_on(env: &SysEnv) -> bool {
    let mut any_node = false;
    let mut max = 0i64;
    if let Ok(rd) = fs::read_dir(&env.backlight_dir) {
        for e in rd.flatten() {
            for n in ["actual_brightness", "brightness"] {
                if let Some(v) = read_trimmed(&e.path().join(n)).and_then(|s| s.parse::<i64>().ok())
                {
                    any_node = true;
                    if v > max {
                        max = v;
                    }
                }
            }
        }
    }
    if any_node {
        return max > 0;
    }
    if let Some(v) = read_trimmed(&env.fb_blank_file).and_then(|s| s.parse::<i64>().ok()) {
        return v == 0;
    }
    true
}

fn scr_is_input(p: &Path) -> bool {
    let s = p.to_string_lossy();
    s.contains("/usb/")
        || s.contains("/charger/")
        || s.contains("/pc_port/")
        || s.contains("/wireless/")
        || s.contains("input_current_limit")
}

fn fcc_is_votable(p: &Path) -> bool {
    let name = p
        .parent()
        .and_then(|x| x.file_name())
        .map(|x| x.to_string_lossy().to_ascii_uppercase())
        .unwrap_or_default();
    p.to_string_lossy().contains("/oplus-votable/") || name.contains("FCC")
}

fn fcc_active_path(p: &Path) -> Option<PathBuf> {
    if p.file_name().map(|x| x == "force_val").unwrap_or(false) {
        let a = p.with_file_name("force_active");
        if a.is_file() {
            return Some(a);
        }
    }
    None
}

fn fcc_active(p: &Path) -> bool {
    fcc_active_path(p)
        .and_then(|a| read_trimmed(&a))
        .map(|v| v == "1")
        .unwrap_or(true)
}

fn fcc_write(p: &Path, val: i64) -> bool {
    if let Some(a) = fcc_active_path(p) {
        if !fcc_write_proc(&a, "1\n") {
            return false;
        }
    }
    fcc_write_proc(p, &format!("{}\n", val))
}

fn fcc_restore(p: &Path, val: &str, act: Option<&str>) {
    if fcc_is_votable(p) {
        let _ = fcc_write_proc(p, &format!("{}\n", val));
    } else {
        let _ = write_node(p, val);
    }
    if let Some(a) = fcc_active_path(p) {
        if let Some(act) = act {
            if fcc_is_votable(p) {
                let _ = fcc_write_proc(&a, &format!("{}\n", act));
            } else {
                let _ = write_node(&a, act);
            }
        }
    }
}

fn fcc_orig_line(p: &Path, raw: &str) -> String {
    let act = fcc_active_path(p)
        .and_then(|a| read_trimmed(&a))
        .unwrap_or_else(|| "-".into());
    format!("{}|{}|{}\n", p.display(), raw, act)
}

fn fcc_read_ma(p: &Path) -> Option<i64> {
    let raw = read_trimmed(p)?.parse::<i64>().ok()?;
    let a = raw.abs();
    let s = p.to_string_lossy();
    if fcc_is_votable(p) {
        return Some(if a > 100000 { raw / 1000 } else { raw });
    }
    if a > 100000 {
        return Some(raw / 1000);
    }
    if s.contains("oplus_chg")
        || s.contains("bcc_current")
        || s.contains("bcc_max")
        || s.contains("normal_current_now")
        || s.contains("chg_current_max")
        || s.contains("charge_control_limit")
        || s.contains("step_charging")
    {
        Some(raw)
    } else {
        Some(raw / 1000)
    }
}

fn fcc_unit_ua(p: &Path, cur_raw: i64) -> bool {
    if fcc_is_votable(p) {
        return false;
    }
    if cur_raw > 100000 {
        return true;
    }
    let s = p.to_string_lossy();
    !(s.contains("oplus_chg")
        || s.contains("bcc_current")
        || s.contains("bcc_max")
        || s.contains("normal_current_now")
        || s.contains("step_charging_current")
        || s.contains("input_current_limit")
        || s.contains("charger/current_max"))
}

fn fcc_candidates(env: &SysEnv) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for p in [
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
    ] {
        if p.is_file() && !scr_is_input(&p) {
            v.push(p);
        }
    }
    v
}

fn scr_node() -> Option<PathBuf> {
    for p in [
        "/sys/module/oplus_chg/parameters/ignore_screen_state",
        "/sys/module/oplus_chg_v2/parameters/ignore_screen_state",
        "/sys/module/oplus_charge/parameters/ignore_screen_state",
        "/sys/module/oplus_chg/parameters/chg_ignore_screen_state",
    ] {
        let pp = PathBuf::from(p);
        if pp.exists() {
            return Some(pp);
        }
    }
    None
}

fn scr_bad(env: &SysEnv, p: &Path) -> bool {
    fs::read_to_string(run_dir(env).join("scr.bad"))
        .map(|s| s.lines().any(|l| l.trim() == p.to_string_lossy()))
        .unwrap_or(false)
}

fn scr_mark_bad(env: &SysEnv, p: &Path) {
    let f = run_dir(env).join("scr.bad");
    let mut s = fs::read_to_string(&f).unwrap_or_default();
    if !s.lines().any(|l| l.trim() == p.to_string_lossy()) {
        s.push_str(&format!("{}\n", p.display()));
        let _ = fs::write(&f, s);
    }
}

fn scr_learned_node(env: &SysEnv) -> Option<PathBuf> {
    let p = read_trimmed(&run_dir(env).join("fcc.node"))?;
    let pb = PathBuf::from(p);
    if pb.is_file() && !scr_bad(env, &pb) {
        Some(pb)
    } else {
        None
    }
}

fn scr_pick(env: &SysEnv, min: i64) -> Option<(PathBuf, i64)> {
    let mut cands = fcc_candidates(env);
    if let Some(l) = scr_learned_node(env) {
        cands.retain(|p| p != &l);
        cands.insert(0, l);
    }
    for p in cands {
        if let Some(v) = fcc_read_ma(&p) {
            if v >= min {
                return Some((p, v));
            }
            if fcc_is_votable(&p) && fcc_active_path(&p).is_some() {
                return Some((p, 12000));
            }
        }
    }
    None
}

fn scr_learn(env: &SysEnv, min: i64) {
    let Some((p, v0)) = scr_pick(env, min) else {
        return;
    };
    let v = v0.min(12000);
    let nodef = run_dir(env).join("fcc.node");
    let prev_node = fs::read_to_string(&nodef).unwrap_or_default();
    if prev_node.trim() != p.to_string_lossy() {
        let _ = fs::remove_file(run_dir(env).join("fcc.norm"));
        let _ = fs::write(&nodef, format!("{}\n", p.display()));
    }
    let normf = run_dir(env).join("fcc.norm");
    let old = fs::read_to_string(&normf)
        .ok()
        .and_then(|x| x.trim().parse::<i64>().ok())
        .unwrap_or(0);
    if v > old {
        let _ = fs::write(&normf, format!("{}\n", v));
    }
}

fn scr_release(env: &SysEnv, rt: &mut ChargeAccelRt) {
    let f = run_dir(env).join("scr.orig");
    if let Ok(s) = fs::read_to_string(&f) {
        for line in s.lines() {
            let mut it = line.split('|');
            let (Some(p), Some(v)) = (it.next(), it.next()) else {
                continue;
            };
            let act = it.next();
            let pb = PathBuf::from(p);
            if pb.exists() {
                fcc_restore(&pb, v, act);
            }
        }
    }
    let _ = fs::remove_file(&f);
    let _ = fs::remove_file(run_dir(env).join("scr.way"));
    let _ = fs::remove_file(run_dir(env).join("scr.bad"));
    rt.scr_on = false;
    rt.scr_way.clear();
}

fn scr_apply(env: &SysEnv, rt: &mut ChargeAccelRt) -> i32 {
    if let Some(kn) = scr_node() {
        if !fs::read_to_string(run_dir(env).join("scr.orig")).is_ok() {
            if let Some(v) = read_trimmed(&kn) {
                let _ = fs::write(run_dir(env).join("scr.orig"), format!("{}|{}\n", kn.display(), v));
            }
        }
        if !write_node(&kn, "1") || read_trimmed(&kn).as_deref() != Some("1") {
            return 1;
        }
        let _ = fs::write(run_dir(env).join("scr.way"), "kernel");
        rt.scr_on = true;
        rt.scr_way = "kernel".into();
        return 0;
    }
    let Some(p) = scr_learned_node(env) else {
        return 2;
    };
    let tgt = fs::read_to_string(run_dir(env).join("fcc.norm"))
        .ok()
        .and_then(|x| x.trim().parse::<i64>().ok())
        .map(|x| x.min(12000))
        .unwrap_or(0);
    if tgt < 2500 {
        return 2;
    }
    let Some(cur) = fcc_read_ma(&p) else {
        return 1;
    };
    if cur >= tgt * 3 / 4 && fcc_active(&p) {
        let _ = fs::write(run_dir(env).join("scr.way"), "fcc");
        rt.scr_on = true;
        rt.scr_way = "fcc".into();
        return 0;
    }
    let orig = run_dir(env).join("scr.orig");
    if !orig.exists() {
        let raw = read_trimmed(&p).unwrap_or_else(|| cur.to_string());
        let _ = fs::write(&orig, fcc_orig_line(&p, &raw));
    }
    let raw = read_trimmed(&p)
        .and_then(|x| x.parse::<i64>().ok())
        .unwrap_or(cur);
    let val = if fcc_unit_ua(&p, raw) { tgt * 1000 } else { tgt };
    if !fcc_write(&p, val) {
        scr_mark_bad(env, &p);
        return 1;
    }
    match fcc_read_ma(&p) {
        Some(n) if n >= tgt * 8 / 10 && n <= tgt * 3 => {
            let _ = fs::write(run_dir(env).join("scr.way"), "fcc");
            rt.scr_on = true;
            rt.scr_way = "fcc".into();
            0
        }
        _ => {
            scr_mark_bad(env, &p);
            1
        }
    }
}

fn scr_tick(env: &SysEnv, cfg: &Config, rt: &mut ChargeAccelRt, charging: bool) {
    let enabled = cfg.screen_fast_charge == 1;
    if !enabled || !charging {
        if rt.scr_on || run_dir(env).join("scr.orig").exists() {
            scr_release(env, rt);
        }
        return;
    }
    if !rt.screen_on {
        scr_learn(env, 500);
        if scr_node().is_some() && rt.scr_on {
            scr_release(env, rt);
        }
        return;
    }
    scr_learn(env, 2500);
    let rc = scr_apply(env, rt);
    match rc {
        0 => {
            if rt.scr_log != rt.scr_way {
                rt.scr_log = rt.scr_way.clone();
            }
        }
        2 => {
            if rt.screen_on && rt.scr_log != "wait" {
                rt.scr_log = "wait".into();
            }
        }
        _ => {
            if rt.scr_on {
                scr_release(env, rt);
            }
            if rt.screen_on {
                let now = now_secs();
                if rt.scr_log != "fail" || now - rt.scr_fail_at >= 1800 {
                    rt.scr_log = "fail".into();
                    rt.scr_fail_at = now;
                }
            }
        }
    }
}

fn cool_node(env: &SysEnv) -> Option<PathBuf> {
    let mut cands = vec![
        env.oplus_chg_batt_dir.join("cool_down"),
        env.oplus_chg_batt_dir.join("oplus_cool_down"),
    ];
    if let Some(parent) = env.oplus_chg_batt_dir.parent() {
        cands.push(parent.join("charger/cool_down"));
    }
    cands.into_iter().find(|p| p.exists())
}

fn cool_restore(env: &SysEnv) {
    let f = run_dir(env).join("cool.orig");
    if let Ok(s) = fs::read_to_string(&f) {
        for line in s.lines() {
            let p: Vec<&str> = line.split('|').collect();
            if p.len() >= 2 && Path::new(p[0]).exists() {
                let _ = write_node(Path::new(p[0]), &format!("{}\n", p[1]));
            }
        }
    }
    let _ = fs::remove_file(&f);
}

fn battery_power_w(env: &SysEnv) -> Option<f64> {
    let b = crate::sys::read_battery_log(env)?;
    Some((b.vbat_mv as f64 * b.ibat_raw.abs() as f64) / 1_000_000.0)
}

fn real_battery_temp_c(env: &SysEnv) -> Option<i64> {
    crate::sys::read_battery_log(env).map(|b| b.batt_temp / 10)
}

fn cool_tick(env: &SysEnv, cfg: &Config, rt: &mut ChargeAccelRt, charging: bool, now: i64) {
    let Some(node) = cool_node(env) else {
        return;
    };
    let Some(cur) = read_trimmed(&node).and_then(|s| s.parse::<i64>().ok()) else {
        return;
    };
    let disabled = cfg.cool_down_unlock != 1 || !charging;
    if disabled {
        if run_dir(env).join("cool.orig").exists() {
            cool_restore(env);
        }
        rt.cool_attach = 0;
        rt.cool_low_at = 0;
        return;
    }
    let orig = run_dir(env).join("cool.orig");
    if let Ok(s) = fs::read_to_string(&orig) {
        let p: Vec<&str> = s.trim().split('|').collect();
        if p.len() >= 4 {
            let at: i64 = p[2].parse().unwrap_or(0);
            if now < at {
                let _ = fs::remove_file(&orig);
            } else if cur != 0 {
                let _ = fs::remove_file(&orig);
                let _ = fs::write(run_dir(env).join("cool.wait"), format!("{}|60\n", now));
                rt.cool_attach = 0;
                rt.cool_low_at = 0;
                return;
            } else if now - at >= 20 {
                let prevp: f64 = p[3].parse().unwrap_or(0.0);
                let pwr = battery_power_w(env).unwrap_or(0.0);
                if pwr < prevp + 0.2 {
                    cool_restore(env);
                    let f = run_dir(env).join("cool.bad");
                    let n = fs::read_to_string(&f)
                        .ok()
                        .and_then(|x| x.split('|').nth(1).and_then(|y| y.trim().parse::<i64>().ok()))
                        .unwrap_or(0)
                        + 1;
                    let _ = fs::write(&f, format!("{}|{}\n", now, n));
                    let _ = fs::write(run_dir(env).join("cool.wait"), format!("{}|120\n", now));
                    rt.cool_attach = 0;
                    rt.cool_low_at = 0;
                    return;
                }
                let _ = fs::remove_file(&orig);
                let _ = fs::remove_file(run_dir(env).join("cool.bad"));
                rt.cool_pause_until = now + 60;
                rt.cool_low_at = 0;
                return;
            } else {
                return;
            }
        } else {
            let _ = fs::remove_file(&orig);
        }
    }
    if cur == 0 {
        rt.cool_low_at = 0;
        rt.cool_attach = 0;
        return;
    }
    let bad_n = fs::read_to_string(run_dir(env).join("cool.bad"))
        .ok()
        .and_then(|x| x.split('|').nth(1).and_then(|y| y.trim().parse::<i64>().ok()))
        .unwrap_or(0);
    if bad_n >= 3 {
        return;
    }
    if let Ok(s) = fs::read_to_string(run_dir(env).join("cool.wait")) {
        let p: Vec<&str> = s.trim().split('|').collect();
        if p.len() >= 2 {
            let at: i64 = p[0].parse().unwrap_or(0);
            let cd: i64 = p[1].parse().unwrap_or(60);
            if now < at {
                let _ = fs::remove_file(run_dir(env).join("cool.wait"));
            } else if now - at < cd {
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
    let bt = real_battery_temp_c(env).unwrap_or(0);
    if bt >= 40 {
        rt.cool_low_at = 0;
        return;
    }
    let pwr = battery_power_w(env).unwrap_or(0.0);
    if pwr <= 0.0 || pwr >= 30.0 {
        rt.cool_low_at = 0;
        return;
    }
    if rt.cool_low_at == 0 || rt.cool_level != cur || now - rt.cool_low_at > 45 {
        rt.cool_level = cur;
        rt.cool_low_at = now;
        return;
    }
    if now - rt.cool_low_at < 8 {
        return;
    }
    let _ = fs::write(
        &orig,
        format!("{}|{}|{}|{:.2}\n", node.display(), cur, now, pwr),
    );
    if write_node(&node, "0\n") && read_trimmed(&node).and_then(|s| s.parse::<i64>().ok()) == Some(0)
    {
        rt.cool_prev_p = pwr;
        rt.cool_pause_until = now + 60;
        rt.cool_low_at = 0;
    } else {
        let _ = fs::remove_file(&orig);
    }
}

pub fn tick(env: &SysEnv, cfg: &Config, rt: &mut ChargeAccelRt, charging: bool) {
    tick_at(env, cfg, rt, charging, now_secs());
}

pub fn tick_at(env: &SysEnv, cfg: &Config, rt: &mut ChargeAccelRt, charging: bool, now: i64) {
    if !ensure_run_dir(env) {
        return;
    }
    let on = screen_on(env);
    rt.screen_on = on;
    scr_tick(env, cfg, rt, charging);
    cool_tick(env, cfg, rt, charging, now);
}

pub fn cleanup(env: &SysEnv, rt: &mut ChargeAccelRt) {
    scr_release(env, rt);
    cool_restore(env);
}

#[derive(Clone, Debug)]
pub struct ChargeAccelStatus {
    pub screen_on: bool,
    pub scr_way: String,
    pub fcc_target_ma: Option<i64>,
    pub cool_down: Option<i64>,
    pub cool_unlocked: bool,
}

pub fn status(env: &SysEnv) -> ChargeAccelStatus {
    let scr_way = read_trimmed(&run_dir(env).join("scr.way")).unwrap_or_default();
    let fcc_target_ma = read_trimmed(&run_dir(env).join("fcc.norm")).and_then(|s| s.parse().ok());
    let cool_down = cool_node(env).and_then(|n| read_trimmed(&n)).and_then(|s| s.parse().ok());
    ChargeAccelStatus {
        screen_on: screen_on(env),
        scr_way,
        fcc_target_ma,
        cool_down,
        cool_unlocked: run_dir(env).join("cool.orig").exists(),
    }
}
