// SPDX-License-Identifier: LicenseRef-MITNC-1.0
// Thermal zone temperature spoofing + battery power_supply/uevent spoofing.
// Adapted from XiaohaoQvQ/QuickCharge (MITNC-1.0); see THIRD_PARTY_NOTICES.md.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::sys::{find_cmd, read_trimmed, SysEnv};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Battery,
    Shell,
    Core,
    Board,
    Other,
}

#[derive(Clone, Debug)]
pub struct Zone {
    pub path: PathBuf,
    pub ty: String,
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

pub fn not_temp(ty: &str) -> bool {
    let t = lower(ty);
    t.contains("hw-trip")
        || t.contains("hw_trip")
        || t.contains("bcl-lvl")
        || t.contains("bcl_lvl")
        || t.contains("ibat-lvl")
        || t.contains("ibat_lvl")
        || t == "vbat"
        || t == "vbatt"
        || t.starts_with("vbat")
        || t.starts_with("vbatt")
}

pub fn class(ty: &str) -> Class {
    if ty.is_empty() || not_temp(ty) {
        return Class::Other;
    }
    let t = lower(ty);
    if t.contains("batt") {
        return Class::Battery;
    }
    if t.starts_with("shell")
        || t.starts_with("back")
        || t.starts_with("case")
        || t.starts_with("skin")
        || t.starts_with("cover")
        || t.starts_with("frame")
    {
        return Class::Shell;
    }
    if t.contains("cpu")
        || t.contains("gpu")
        || t.contains("ddr")
        || t.contains("soc")
        || t.contains("mtktsap")
        || t.contains("mtktsabb")
        || t.starts_with("tzts")
        || t.starts_with("tsen_max")
        || (t.starts_with("ap") && t.chars().nth(2).is_some_and(|c| c.is_ascii_digit()))
    {
        return Class::Core;
    }
    if t.contains("xo-therm")
        || t.contains("xtherm")
        || t.contains("pmic")
        || t.contains("charger")
        || t == "pa"
        || t.ends_with("_pa")
        || t.contains("board")
        || t.contains("sys-therm")
        || t.contains("mtktspa")
        || t.contains("mtktswmt")
        || t.contains("mtktsbtsmdpa")
        || (t.contains("pm") && t.contains("_tz"))
    {
        return Class::Board;
    }
    Class::Other
}

pub fn hot_load(ty: &str) -> bool {
    let t = lower(ty);
    t.ends_with("pa")
        || t.ends_with("_pa")
        || t.contains("wifi")
        || t.contains("wlan")
        || t.contains("mtktswmt")
        || t.contains("mtktsbtsmdpa")
}

pub fn in_scope(ty: &str, scope: &str) -> bool {
    if not_temp(ty) {
        return false;
    }
    match scope {
        "core" => class(ty) == Class::Core,
        "batt" => class(ty) == Class::Battery && !hot_load(ty),
        "noncore" => {
            class(ty) != Class::Core
                && class(ty) != Class::Shell
                && class(ty) != Class::Battery
                && class(ty) != Class::Board
                && !hot_load(ty)
        }
        _ => true,
    }
}

pub fn temp_norm(raw: &str) -> Option<i64> {
    let s = raw.trim();
    let s = s.split('.').next().unwrap_or(s);
    let v: i64 = s.parse().ok()?;
    if v < 0 {
        return None;
    }
    let c = if v >= 2000 {
        v / 1000
    } else if v >= 150 {
        v / 10
    } else {
        v
    };
    if c <= 150 {
        Some(c)
    } else {
        None
    }
}

pub fn scan_zones(env: &SysEnv) -> Vec<Zone> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(&env.thermal_root) else {
        return out;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let n = e.file_name().to_string_lossy().to_string();
        if !n.starts_with("thermal_zone") {
            continue;
        }
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        if let Some(ty) = read_trimmed(&p.join("type")) {
            out.push(Zone { path: p, ty });
        }
    }
    out
}

pub fn zone_temp(z: &Zone) -> Option<i64> {
    read_trimmed(&z.path.join("temp")).and_then(|s| temp_norm(&s))
}

pub fn pick_batt_zone(zones: &[Zone]) -> Option<usize> {
    let mut best: Option<(i32, usize)> = None;
    for (i, z) in zones.iter().enumerate() {
        if class(&z.ty) != Class::Battery || hot_load(&z.ty) {
            continue;
        }
        if zone_temp(z).filter(|v| *v > 0).is_none() {
            continue;
        }
        let t = lower(&z.ty);
        let rank = if t == "battery" || t == "batt" {
            0
        } else if t.contains("therm") || t.contains("conn") || t.contains("chg") {
            2
        } else {
            1
        };
        if best.map_or(true, |(r, _)| rank < r) {
            best = Some((rank, i));
            if rank == 0 {
                break;
            }
        }
    }
    best.map(|(_, i)| i)
}

pub fn pick_sentinel(zones: &[Zone]) -> Option<usize> {
    for pass in [Class::Battery, Class::Board, Class::Other] {
        for (i, z) in zones.iter().enumerate() {
            if class(&z.ty) != pass || hot_load(&z.ty) {
                continue;
            }
            if zone_temp(z).filter(|v| *v > 0).is_some() {
                return Some(i);
            }
        }
    }
    for (i, z) in zones.iter().enumerate() {
        if hot_load(&z.ty) && zone_temp(z).filter(|v| *v > 0).is_some() {
            return Some(i);
        }
    }
    None
}

fn run_ok(prog: &Path, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn mount_bind(src: &Path, dst: &Path) -> bool {
    let mount = find_cmd("mount");
    let s = src.to_string_lossy();
    let d = dst.to_string_lossy();
    run_ok(&mount, &["-o", "bind", &s, &d]) || run_ok(&mount, &["--bind", &s, &d])
}

fn umount_lazy(path: &Path) -> bool {
    let umount = find_cmd("umount");
    run_ok(&umount, &["-l", &path.to_string_lossy()])
}

fn run_dir(env: &SysEnv) -> &Path {
    &env.thermal_rewrite_dir
}

fn ensure_run_dir(env: &SysEnv) -> bool {
    let d = run_dir(env);
    if fs::create_dir_all(d).is_err() {
        return false;
    }
    let _ = fs::set_permissions(d, fs::Permissions::from_mode(0o700));
    d.is_dir()
}

pub fn mountinfo_ours(env: &SysEnv, target: &Path) -> bool {
    let Ok(s) = fs::read_to_string("/proc/self/mountinfo") else {
        return false;
    };
    let mut prefixes = vec![format!(
        "{}/",
        run_dir(env).to_string_lossy().trim_end_matches('/')
    )];
    if let Ok(c) = fs::canonicalize(run_dir(env)) {
        let p = format!("{}/", c.to_string_lossy().trim_end_matches('/'));
        if !prefixes.contains(&p) {
            prefixes.push(p);
        }
    }
    let t = target.to_string_lossy();
    s.lines().any(|line| {
        let f: Vec<&str> = line.split_whitespace().collect();
        f.len() >= 6 && f[4] == t.as_ref() && prefixes.iter().any(|p| f[3].starts_with(p))
    })
}


fn spoof_file_path(env: &SysEnv, name: &str) -> PathBuf {
    run_dir(env).join(format!("{}.temp", name))
}

fn write_spoof_file(env: &SysEnv, name: &str, val: i64) -> Option<PathBuf> {
    if !ensure_run_dir(env) {
        return None;
    }
    let p = spoof_file_path(env, name);
    fs::write(&p, format!("{}\n", val)).ok()?;
    let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o644));
    Some(p)
}

fn remove_spoof_files(env: &SysEnv, name: &str) {
    let _ = fs::remove_file(run_dir(env).join(format!("{}.temp", name)));
    let _ = fs::remove_file(run_dir(env).join(format!("{}.real", name)));
}

fn list_file(env: &SysEnv, scope: &str) -> PathBuf {
    run_dir(env).join(format!("spoof.{}.list", scope))
}

fn applied_marker(env: &SysEnv, scope: &str) -> PathBuf {
    run_dir(env).join(format!("spoof.applied.{}", scope))
}

pub fn scope_applied(env: &SysEnv, scope: &str) -> bool {
    let m = applied_marker(env, scope);
    if m.is_file() {
        return true;
    }
    fs::read_to_string(list_file(env, scope))
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

pub fn applied_target(env: &SysEnv, scope: &str) -> Option<i64> {
    read_trimmed(&applied_marker(env, scope)).and_then(|s| s.parse::<i64>().ok())
}

pub fn ps_node_key(p: &Path) -> String {
    let mut out = String::new();
    for c in p.to_string_lossy().chars() {
        out.push(if c == '/' || c == '.' { '_' } else { c });
    }
    out.trim_matches('_').to_string()
}

fn ps_nodes(env: &SysEnv) -> Vec<PathBuf> {
    let mut v = vec![
        env.ps_batt_dir.join("temp"),
        env.ps_batt_dir.join("batt_temp"),
        env.ps_batt_dir.join("battery_temp"),
        env.ps_root.join("bms/temp"),
        env.ps_root.join("mtk-battery/temp"),
        env.ps_root.join("mtk-gauge/temp"),
        env.oplus_chg_batt_dir.join("batt_temp"),
    ];
    v.sort();
    v.dedup();
    v
}

fn clear_batt_ps(env: &SysEnv) {
    let list = run_dir(env).join("spoof.battps.list");
    if let Ok(s) = fs::read_to_string(&list) {
        for line in s.lines() {
            let n = PathBuf::from(line.trim());
            if n.as_os_str().is_empty() {
                continue;
            }
            if mountinfo_ours(env, &n) {
                umount_lazy(&n);
            }
            remove_spoof_files(env, &format!("ps_{}", ps_node_key(&n)));
        }
    }
    let _ = fs::remove_file(&list);
}

fn clear_batt_uevent(env: &SysEnv) {
    let list = run_dir(env).join("spoof.battuevent.list");
    if let Ok(s) = fs::read_to_string(&list) {
        for line in s.lines() {
            let t = PathBuf::from(line.trim());
            if t.as_os_str().is_empty() {
                continue;
            }
            if mountinfo_ours(env, &t) {
                umount_lazy(&t);
            }
        }
    }
    let _ = fs::remove_file(&list);
    let _ = fs::remove_file(run_dir(env).join("uevent.battery.temp"));
    let _ = fs::remove_file(run_dir(env).join("uevent.battery.orig"));
}

fn proc_argv0(pid: i32) -> String {
    fs::read(format!("/proc/{}/cmdline", pid))
        .ok()
        .and_then(|b| {
            b.split(|c| *c == 0)
                .next()
                .map(|x| String::from_utf8_lossy(x).to_string())
        })
        .unwrap_or_default()
}

fn is_health_core(argv0: &str) -> bool {
    let s = argv0.to_lowercase();
    s.contains("system_server")
        || s.contains("health-service")
        || s.contains("healthd")
        || s.contains("android.hardware.health")
        || s.contains("syshealthmon")
        || (s.starts_with("/vendor/bin/hw/") && s.contains("health"))
        || (s.starts_with("/system/bin/") && s.contains("health"))
}

fn is_health_target(argv0: &str) -> bool {
    let s = argv0.to_lowercase();
    is_health_core(argv0)
        || s.contains("plusplusbattery")
        || s.contains("omarea")
        || s.contains("zygote")
}

fn health_target_pids() -> Vec<i32> {
    let mut out = Vec::new();
    let me = std::process::id() as i32;
    let Ok(rd) = fs::read_dir("/proc") else {
        return out;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(pid) = name.parse::<i32>() else {
            continue;
        };
        if pid == me {
            continue;
        }
        if is_health_target(&proc_argv0(pid)) {
            out.push(pid);
        }
    }
    out
}

fn ns_run(pid: i32, mount: bool, src: Option<&str>, target: &str) -> bool {
    let mut args: Vec<String> = vec!["-t".to_string(), pid.to_string(), "-m".to_string()];
    if mount {
        args.extend(
            [
                "/system/bin/mount",
                "-o",
                "bind",
                src.unwrap_or(""),
                target,
            ]
            .iter()
            .map(|x| x.to_string()),
        );
    } else {
        args.push("/system/bin/umount".to_string());
        args.push(target.to_string());
    }
    let mut candidates: Vec<(String, Vec<String>)> = Vec::new();
    candidates.push((find_cmd("nsenter").to_string_lossy().to_string(), args.clone()));
    if Path::new("/system/bin/toybox").exists() {
        let mut a = vec!["nsenter".to_string()];
        a.extend(args.clone());
        candidates.push(("/system/bin/toybox".to_string(), a));
    }
    for bb in ["/data/adb/magisk/busybox", "/data/adb/ksu/bin/busybox"] {
        if Path::new(bb).exists() {
            let mut a = vec!["nsenter".to_string()];
            a.extend(args.clone());
            candidates.push((bb.to_string(), a));
        }
    }
    candidates.iter().any(|(prog, a)| {
        let refs: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
        Command::new(prog)
            .args(refs)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    })
}

pub fn clear_battery_namespaces(env: &SysEnv) {
    let list = run_dir(env).join("spoof.battns.list");
    let Ok(s) = fs::read_to_string(&list) else {
        return;
    };
    let targets: Vec<String> = s
        .lines()
        .filter_map(|l| l.split_once('|'))
        .map(|(a, _)| a.trim().to_string())
        .collect();
    if targets.is_empty() {
        return;
    }
    for pid in health_target_pids() {
        for target in &targets {
            let _ = ns_run(pid, false, None, target);
        }
        let _ = fs::remove_file(run_dir(env).join(format!("ns.{}.done", pid)));
    }
    let _ = fs::remove_file(&list);
}

pub fn mirror_battery_to_namespaces(env: &SysEnv) -> bool {
    let list = run_dir(env).join("spoof.battns.list");
    let Ok(s) = fs::read_to_string(&list) else {
        return false;
    };
    let maps: Vec<(String, String)> = s
        .lines()
        .filter_map(|l| l.split_once('|'))
        .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
        .collect();
    if maps.is_empty() {
        return false;
    }
    let pids = health_target_pids();
    if pids.is_empty() {
        return false;
    }
    let mut any = false;
    for pid in pids {
        let marker = run_dir(env).join(format!("ns.{}.done", pid));
        if marker.exists() {
            any = true;
            continue;
        }
        let mut all = true;
        for (target, src) in &maps {
            if !ns_run(pid, true, Some(src), target) {
                all = false;
            }
        }
        if all {
            let _ = fs::write(&marker, "");
            any = true;
        }
    }
    any
}

fn apply_batt_ps(env: &SysEnv, celsius: i64, real_c: Option<i64>) -> bool {
    if !ensure_run_dir(env) {
        return false;
    }
    let mut ls = String::new();
    let mut ns = String::new();
    let mut ok = false;
    for n in ps_nodes(env) {
        if !n.is_file() {
            continue;
        }
        let Some(raws) = read_trimmed(&n) else {
            continue;
        };
        let Ok(raw) = raws.parse::<i64>() else {
            continue;
        };
        let key = ps_node_key(&n);
        let bak = run_dir(env).join(format!("ps_{}.real", key));
        let raw_real = read_trimmed(&bak)
            .and_then(|x| x.parse::<i64>().ok())
            .unwrap_or(raw);
        let mut unit: Option<i32> = None;
        if let Some(real) = real_c.filter(|r| *r > 0) {
            if (raw_real - real * 1000).abs() <= 3000 {
                unit = Some(0);
            } else if (raw_real - real * 10).abs() <= 30 {
                unit = Some(1);
            } else if (raw_real - real).abs() <= 3 {
                unit = Some(2);
            }
        }
        let unit = unit.unwrap_or(if raw_real >= 1000 { 0 } else { 1 });
        let val = match unit {
            0 => celsius * 1000,
            2 => celsius,
            _ => celsius * 10,
        };
        let Some(tf) = write_spoof_file(env, &format!("ps_{}", key), val) else {
            continue;
        };
        if !bak.is_file() {
            let _ = fs::write(&bak, format!("{}\n", raw_real));
        }
        umount_lazy(&n);
        if mount_bind(&tf, &n) {
            ls.push_str(&format!("{}\n", n.display()));
            ns.push_str(&format!("{}|{}\n", n.display(), tf.display()));
            ok = true;
        }
    }
    let _ = fs::write(run_dir(env).join("spoof.battps.list"), ls);
    let _ = fs::write(run_dir(env).join("spoof.battns.list"), ns);
    ok
}

fn render_battery_uevent(env: &SysEnv, backup: &str, celsius: i64) -> String {
    let dir = &env.ps_batt_dir;
    let mut out = String::new();
    let mut has_temp = false;
    for line in backup.lines() {
        let Some((k, v)) = line.split_once('=') else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        let mut val = v.to_string();
        if k == "POWER_SUPPLY_TEMP" || k == "TEMP" {
            has_temp = true;
            val = (celsius * 10).to_string();
        } else if let Some(fname) = k.strip_prefix("POWER_SUPPLY_") {
            let f = fname.to_ascii_lowercase();
            if let Some(cur) = read_trimmed(&dir.join(&f)) {
                val = cur;
            }
        }
        out.push_str(k);
        out.push('=');
        out.push_str(&val);
        out.push('\n');
    }
    if !has_temp {
        out.push_str(&format!("POWER_SUPPLY_TEMP={}\n", celsius * 10));
    }
    out
}

fn apply_batt_uevent(env: &SysEnv, celsius: i64) -> bool {
    let target = env.ps_batt_dir.join("uevent");
    if !target.is_file() {
        return false;
    }
    let backup_path = run_dir(env).join("uevent.battery.orig");
    if !backup_path.is_file() {
        if mountinfo_ours(env, &target) {
            return false;
        }
        let Ok(s) = fs::read_to_string(&target) else {
            return false;
        };
        if s.trim().is_empty() {
            return false;
        }
        let _ = fs::write(&backup_path, &s);
    }
    let Ok(backup) = fs::read_to_string(&backup_path) else {
        return false;
    };
    let text = render_battery_uevent(env, &backup, celsius);
    let tf = run_dir(env).join("uevent.battery.temp");
    if fs::write(&tf, &text).is_err() {
        return false;
    }
    let _ = fs::set_permissions(&tf, fs::Permissions::from_mode(0o644));
    umount_lazy(&target);
    if mount_bind(&tf, &target) {
        let _ = fs::write(
            run_dir(env).join("spoof.battuevent.list"),
            format!("{}\n", target.display()),
        );
        let mut ns = fs::read_to_string(run_dir(env).join("spoof.battns.list")).unwrap_or_default();
        ns.push_str(&format!("{}|{}\n", target.display(), tf.display()));
        let _ = fs::write(run_dir(env).join("spoof.battns.list"), ns);
        true
    } else {
        false
    }
}

pub fn refresh_battery_uevent(env: &SysEnv) {
    let backup_path = run_dir(env).join("uevent.battery.orig");
    let Ok(backup) = fs::read_to_string(&backup_path) else {
        return;
    };
    let Ok(cs) = read_trimmed(&applied_marker(env, "batt"))
        .unwrap_or_default()
        .parse::<i64>()
    else {
        return;
    };
    let target = env.ps_batt_dir.join("uevent");
    if !mountinfo_ours(env, &target) {
        return;
    }
    let text = render_battery_uevent(env, &backup, cs);
    let tf = run_dir(env).join("uevent.battery.temp");
    if fs::write(&tf, &text).is_ok() {
        let _ = fs::set_permissions(&tf, fs::Permissions::from_mode(0o644));
    }
}

pub fn apply_scope(env: &SysEnv, zones: &[Zone], scope: &str, celsius: i64) -> usize {
    if !(20..=100).contains(&celsius) {
        return 0;
    }
    if !ensure_run_dir(env) {
        return 0;
    }
    let sentinel = pick_batt_zone(zones).or_else(|| pick_sentinel(zones));
    let mut list_s = String::new();
    let mut n = 0usize;
    for (zi, z) in zones.iter().enumerate() {
        if !in_scope(&z.ty, scope) {
            continue;
        }
        if sentinel == Some(zi) {
            continue;
        }
        let tp = z.path.join("temp");
        let Some(raw) = read_trimmed(&tp) else {
            continue;
        };
        let first = raw
            .split('.')
            .next()
            .unwrap_or(&raw)
            .parse::<i64>()
            .unwrap_or(0);
        let ctx_name = z.path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let bak = run_dir(env).join(format!("{}.real", ctx_name));
        if !bak.is_file() {
            let _ = fs::write(&bak, &raw);
        }
        let val = if first >= 2000 {
            celsius * 1000
        } else if first >= 150 {
            celsius * 10
        } else {
            celsius
        };
        let Some(tf) = write_spoof_file(env, &ctx_name, val) else {
            continue;
        };
        umount_lazy(&tp);
        if mount_bind(&tf, &tp) {
            n += 1;
            list_s.push_str(&format!("{}\n", z.path.display()));
        }
    }
    if scope == "batt" {
        let real_c = pick_batt_zone(zones).and_then(|i| zone_temp(&zones[i]));
        if apply_batt_ps(env, celsius, real_c) {
            n += 1;
        }
        if apply_batt_uevent(env, celsius) {
            n += 1;
        }
    }
    let _ = fs::write(list_file(env, scope), list_s);
    if n > 0 {
        let _ = fs::write(applied_marker(env, scope), format!("{}\n", celsius));
    } else {
        let _ = fs::remove_file(applied_marker(env, scope));
    }
    n
}

pub fn clear_scope(env: &SysEnv, zones: &[Zone], scope: &str) {
    let list = list_file(env, scope);
    let mut left: Vec<PathBuf> = Vec::new();
    if let Ok(s) = fs::read_to_string(&list) {
        for line in s.lines() {
            let z = PathBuf::from(line.trim());
            if z.as_os_str().is_empty() {
                continue;
            }
            let target = z.join("temp");
            if mountinfo_ours(env, &target) {
                umount_lazy(&target);
                if mountinfo_ours(env, &target) {
                    left.push(z);
                    continue;
                }
            }
            if let Some(b) = z.file_name() {
                remove_spoof_files(env, &b.to_string_lossy());
            }
        }
    }
    for z in zones {
        if !in_scope(&z.ty, scope) {
            continue;
        }
        let target = z.path.join("temp");
        let mut keep = false;
        if mountinfo_ours(env, &target) {
            umount_lazy(&target);
            if mountinfo_ours(env, &target) {
                keep = true;
            }
        }
        if keep {
            if !left.contains(&z.path) {
                left.push(z.path.clone());
            }
            continue;
        }
        if let Some(b) = z.path.file_name() {
            remove_spoof_files(env, &b.to_string_lossy());
        }
    }
    if left.is_empty() {
        let _ = fs::remove_file(&list);
        let _ = fs::remove_file(applied_marker(env, scope));
    } else {
        let mut out = String::new();
        for p in &left {
            out.push_str(&format!("{}\n", p.display()));
        }
        let _ = fs::write(&list, out);
    }
    if scope == "batt" {
        clear_batt_ps(env);
        clear_batt_uevent(env);
        clear_battery_namespaces(env);
    }
}

pub fn read_real_battery_temp_c(env: &SysEnv, zones: &[Zone]) -> Option<i64> {
    if let Some(i) = pick_batt_zone(zones) {
        if let Some(v) = zone_temp(&zones[i]) {
            return Some(v);
        }
    }
    crate::sys::read_battery_log(env).map(|b| b.batt_temp / 10)
}
