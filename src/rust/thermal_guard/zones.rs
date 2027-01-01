// SPDX-License-Identifier: GPL-2.0-only
// Thermal zone discovery, presentation files and battery power-supply views.
// Original implementation for OplusChargeBoost; no third-party thermal code.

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

fn lowered(value: &str) -> String {
    value.to_ascii_lowercase()
}

pub fn not_temp(ty: &str) -> bool {
    let t = lowered(ty);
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

fn starts_with_any(value: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| value.starts_with(prefix))
}

pub fn class(ty: &str) -> Class {
    if ty.is_empty() || not_temp(ty) {
        return Class::Other;
    }
    let t = lowered(ty);
    if t.contains("batt") {
        return Class::Battery;
    }
    if starts_with_any(&t, &["shell", "back", "case", "skin", "cover", "frame"]) {
        return Class::Shell;
    }
    let core_hint = t.contains("cpu")
        || t.contains("gpu")
        || t.contains("ddr")
        || t.contains("soc")
        || t.contains("mtktsap")
        || t.contains("mtktsabb")
        || t.starts_with("tzts")
        || t.starts_with("tsen_max")
        || (t.starts_with("ap")
            && t.chars().nth(2).is_some_and(|c| c.is_ascii_digit()));
    if core_hint {
        return Class::Core;
    }
    let board_hint = t.contains("xo-therm")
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
        || (t.contains("pm") && t.contains("_tz"));
    if board_hint {
        return Class::Board;
    }
    Class::Other
}

pub fn hot_load(ty: &str) -> bool {
    let t = lowered(ty);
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
    let kind = class(ty);
    match scope {
        "core" => kind == Class::Core,
        "batt" => kind == Class::Battery && !hot_load(ty),
        "noncore" => {
            kind != Class::Core
                && kind != Class::Shell
                && kind != Class::Battery
                && kind != Class::Board
                && !hot_load(ty)
        }
        _ => true,
    }
}

pub fn temp_norm(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    let integer = trimmed.split('.').next().unwrap_or(trimmed);
    let value = integer.parse::<i64>().ok()?;
    if value < 0 {
        return None;
    }
    let celsius = if value >= 2000 {
        value / 1000
    } else if value >= 150 {
        value / 10
    } else {
        value
    };
    (celsius <= 150).then_some(celsius)
}

pub fn scan_zones(env: &SysEnv) -> Vec<Zone> {
    let Ok(entries) = fs::read_dir(&env.thermal_root) else {
        return Vec::new();
    };
    let mut items: Vec<_> = entries.flatten().collect();
    items.sort_by_key(|entry| entry.file_name());
    let mut zones = Vec::new();
    for entry in items {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("thermal_zone") {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if let Some(ty) = read_trimmed(&path.join("type")) {
            zones.push(Zone { path, ty });
        }
    }
    zones
}

pub fn zone_temp(zone: &Zone) -> Option<i64> {
    read_trimmed(&zone.path.join("temp")).and_then(|raw| temp_norm(&raw))
}

pub fn pick_batt_zone(zones: &[Zone]) -> Option<usize> {
    let mut best: Option<(i32, usize)> = None;
    for (index, zone) in zones.iter().enumerate() {
        if class(&zone.ty) != Class::Battery || hot_load(&zone.ty) {
            continue;
        }
        if zone_temp(zone).filter(|value| *value > 0).is_none() {
            continue;
        }
        let name = lowered(&zone.ty);
        let rank = if name == "battery" || name == "batt" {
            0
        } else if name.contains("therm") || name.contains("conn") || name.contains("chg") {
            2
        } else {
            1
        };
        if best.map_or(true, |(best_rank, _)| rank < best_rank) {
            best = Some((rank, index));
            if rank == 0 {
                break;
            }
        }
    }
    best.map(|(_, index)| index)
}

pub fn pick_sentinel(zones: &[Zone]) -> Option<usize> {
    for wanted in [Class::Battery, Class::Board, Class::Other] {
        for (index, zone) in zones.iter().enumerate() {
            if class(&zone.ty) != wanted || hot_load(&zone.ty) {
                continue;
            }
            if zone_temp(zone).filter(|value| *value > 0).is_some() {
                return Some(index);
            }
        }
    }
    zones.iter().enumerate().find_map(|(index, zone)| {
        (hot_load(&zone.ty) && zone_temp(zone).filter(|value| *value > 0).is_some())
            .then_some(index)
    })
}

fn command_ok(program: &Path, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn bind_mount(source: &Path, target: &Path) -> bool {
    let mount = find_cmd("mount");
    let source = source.to_string_lossy();
    let target = target.to_string_lossy();
    command_ok(&mount, &["-o", "bind", &source, &target])
        || command_ok(&mount, &["--bind", &source, &target])
}

fn unmount_lazy(target: &Path) -> bool {
    let umount = find_cmd("umount");
    command_ok(&umount, &["-l", &target.to_string_lossy()])
}

fn run_dir(env: &SysEnv) -> &Path {
    &env.thermal_rewrite_dir
}

fn ensure_run_dir(env: &SysEnv) -> bool {
    let dir = run_dir(env);
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    dir.is_dir()
}

fn source_prefixes(env: &SysEnv) -> Vec<String> {
    let mut prefixes = vec![format!(
        "{}/",
        run_dir(env).to_string_lossy().trim_end_matches('/')
    )];
    if let Ok(canonical) = fs::canonicalize(run_dir(env)) {
        let prefix = format!("{}/", canonical.to_string_lossy().trim_end_matches('/'));
        if !prefixes.contains(&prefix) {
            prefixes.push(prefix);
        }
    }
    prefixes
}

pub fn mountinfo_ours(env: &SysEnv, target: &Path) -> bool {
    let Ok(table) = fs::read_to_string("/proc/self/mountinfo") else {
        return false;
    };
    let prefixes = source_prefixes(env);
    let target_text = target.to_string_lossy();
    table.lines().any(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        fields.len() >= 6
            && fields[4] == target_text.as_ref()
            && prefixes.iter().any(|prefix| fields[3].starts_with(prefix))
    })
}

fn spoof_file(env: &SysEnv, name: &str) -> PathBuf {
    run_dir(env).join(format!("{}.temp", name))
}

fn write_spoof_file(env: &SysEnv, name: &str, value: i64) -> Option<PathBuf> {
    if !ensure_run_dir(env) {
        return None;
    }
    let path = spoof_file(env, name);
    fs::write(&path, format!("{}\n", value)).ok()?;
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o644));
    Some(path)
}

fn remove_spoof_files(env: &SysEnv, name: &str) {
    let _ = fs::remove_file(run_dir(env).join(format!("{}.temp", name)));
    let _ = fs::remove_file(run_dir(env).join(format!("{}.real", name)));
}

fn list_path(env: &SysEnv, scope: &str) -> PathBuf {
    run_dir(env).join(format!("spoof.{}.list", scope))
}

fn marker_path(env: &SysEnv, scope: &str) -> PathBuf {
    run_dir(env).join(format!("spoof.applied.{}", scope))
}

pub fn scope_applied(env: &SysEnv, scope: &str) -> bool {
    if marker_path(env, scope).is_file() {
        return true;
    }
    fs::read_to_string(list_path(env, scope))
        .map(|text| !text.trim().is_empty())
        .unwrap_or(false)
}

pub fn applied_target(env: &SysEnv, scope: &str) -> Option<i64> {
    read_trimmed(&marker_path(env, scope)).and_then(|text| text.parse::<i64>().ok())
}

pub fn ps_node_key(path: &Path) -> String {
    let mut key = String::new();
    for ch in path.to_string_lossy().chars() {
        key.push(if ch == '/' || ch == '.' { '_' } else { ch });
    }
    key.trim_matches('_').to_string()
}

fn power_supply_nodes(env: &SysEnv) -> Vec<PathBuf> {
    let mut nodes = vec![
        env.ps_batt_dir.join("temp"),
        env.ps_batt_dir.join("batt_temp"),
        env.ps_batt_dir.join("battery_temp"),
        env.ps_root.join("bms/temp"),
        env.ps_root.join("mtk-battery/temp"),
        env.ps_root.join("mtk-gauge/temp"),
        env.oplus_chg_batt_dir.join("batt_temp"),
    ];
    nodes.sort();
    nodes.dedup();
    nodes
}

fn clear_batt_ps(env: &SysEnv) {
    let list = run_dir(env).join("spoof.battps.list");
    if let Ok(text) = fs::read_to_string(&list) {
        for line in text.lines() {
            let node = PathBuf::from(line.trim());
            if node.as_os_str().is_empty() {
                continue;
            }
            if mountinfo_ours(env, &node) {
                unmount_lazy(&node);
            }
            remove_spoof_files(env, &format!("ps_{}", ps_node_key(&node)));
        }
    }
    let _ = fs::remove_file(&list);
}

fn clear_batt_uevent(env: &SysEnv) {
    let list = run_dir(env).join("spoof.battuevent.list");
    if let Ok(text) = fs::read_to_string(&list) {
        for line in text.lines() {
            let target = PathBuf::from(line.trim());
            if target.as_os_str().is_empty() {
                continue;
            }
            if mountinfo_ours(env, &target) {
                unmount_lazy(&target);
            }
        }
    }
    let _ = fs::remove_file(&list);
    let _ = fs::remove_file(run_dir(env).join("uevent.battery.temp"));
    let _ = fs::remove_file(run_dir(env).join("uevent.battery.orig"));
}

fn process_argv0(pid: i32) -> String {
    fs::read(format!("/proc/{}/cmdline", pid))
        .ok()
        .and_then(|bytes| {
            bytes
                .split(|byte| *byte == 0)
                .next()
                .map(|part| String::from_utf8_lossy(part).to_string())
        })
        .unwrap_or_default()
}

fn is_health_core(argv0: &str) -> bool {
    let text = argv0.to_lowercase();
    text.contains("system_server")
        || text.contains("health-service")
        || text.contains("healthd")
        || text.contains("android.hardware.health")
        || text.contains("syshealthmon")
        || (text.starts_with("/vendor/bin/hw/") && text.contains("health"))
        || (text.starts_with("/system/bin/") && text.contains("health"))
}

fn is_health_target(argv0: &str) -> bool {
    let text = argv0.to_lowercase();
    is_health_core(argv0)
        || text.contains("plusplusbattery")
        || text.contains("omarea")
        || text.contains("zygote")
}

fn health_target_pids() -> Vec<i32> {
    let mut pids = Vec::new();
    let self_pid = std::process::id() as i32;
    let Ok(entries) = fs::read_dir("/proc") else {
        return pids;
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        if is_health_target(&process_argv0(pid)) {
            pids.push(pid);
        }
    }
    pids
}

fn namespace_command(pid: i32, mount: bool, source: Option<&str>, target: &str) -> bool {
    let mut args: Vec<String> = vec![
        "-t".to_string(),
        pid.to_string(),
        "-m".to_string(),
    ];
    if mount {
        args.extend(
            [
                "/system/bin/mount",
                "-o",
                "bind",
                source.unwrap_or(""),
                target,
            ]
            .iter()
            .map(|part| part.to_string()),
        );
    } else {
        args.push("/system/bin/umount".to_string());
        args.push(target.to_string());
    }
    let mut commands: Vec<(String, Vec<String>)> = Vec::new();
    commands.push((
        find_cmd("nsenter").to_string_lossy().to_string(),
        args.clone(),
    ));
    if Path::new("/system/bin/toybox").exists() {
        let mut toybox_args = vec!["nsenter".to_string()];
        toybox_args.extend(args.clone());
        commands.push(("/system/bin/toybox".to_string(), toybox_args));
    }
    for busybox in ["/data/adb/magisk/busybox", "/data/adb/ksu/bin/busybox"] {
        if Path::new(busybox).exists() {
            let mut busybox_args = vec!["nsenter".to_string()];
            busybox_args.extend(args.clone());
            commands.push((busybox.to_string(), busybox_args));
        }
    }
    commands.iter().any(|(program, command_args)| {
        let refs: Vec<&str> = command_args.iter().map(String::as_str).collect();
        Command::new(program)
            .args(refs)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}

pub fn clear_battery_namespaces(env: &SysEnv) {
    let list = run_dir(env).join("spoof.battns.list");
    let Ok(text) = fs::read_to_string(&list) else {
        return;
    };
    let targets: Vec<String> = text
        .lines()
        .filter_map(|line| line.split_once('|'))
        .map(|(target, _)| target.trim().to_string())
        .collect();
    if targets.is_empty() {
        return;
    }
    for pid in health_target_pids() {
        for target in &targets {
            let _ = namespace_command(pid, false, None, target);
        }
        let _ = fs::remove_file(run_dir(env).join(format!("ns.{}.done", pid)));
    }
    let _ = fs::remove_file(&list);
}

pub fn mirror_battery_to_namespaces(env: &SysEnv) -> bool {
    let list = run_dir(env).join("spoof.battns.list");
    let Ok(text) = fs::read_to_string(&list) else {
        return false;
    };
    let maps: Vec<(String, String)> = text
        .lines()
        .filter_map(|line| line.split_once('|'))
        .map(|(target, source)| (target.trim().to_string(), source.trim().to_string()))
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
        for (target, source) in &maps {
            if !namespace_command(pid, true, Some(source), target) {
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
    let mut ps_list = String::new();
    let mut ns_list = String::new();
    let mut any = false;
    for node in power_supply_nodes(env) {
        if !node.is_file() {
            continue;
        }
        let Some(raw_text) = read_trimmed(&node) else {
            continue;
        };
        let Ok(raw) = raw_text.parse::<i64>() else {
            continue;
        };
        let key = ps_node_key(&node);
        let backup = run_dir(env).join(format!("ps_{}.real", key));
        let real_raw = read_trimmed(&backup)
            .and_then(|text| text.parse::<i64>().ok())
            .unwrap_or(raw);
        let unit = real_c
            .filter(|value| *value > 0)
            .and_then(|real| {
                if (real_raw - real * 1000).abs() <= 3000 {
                    Some(0)
                } else if (real_raw - real * 10).abs() <= 30 {
                    Some(1)
                } else if (real_raw - real).abs() <= 3 {
                    Some(2)
                } else {
                    None
                }
            })
            .unwrap_or(if real_raw >= 1000 { 0 } else { 1 });
        let value = match unit {
            0 => celsius * 1000,
            2 => celsius,
            _ => celsius * 10,
        };
        let Some(temp_file) = write_spoof_file(env, &format!("ps_{}", key), value) else {
            continue;
        };
        if !backup.is_file() {
            let _ = fs::write(&backup, format!("{}\n", real_raw));
        }
        unmount_lazy(&node);
        if bind_mount(&temp_file, &node) {
            ps_list.push_str(&format!("{}\n", node.display()));
            ns_list.push_str(&format!("{}|{}\n", node.display(), temp_file.display()));
            any = true;
        }
    }
    let _ = fs::write(run_dir(env).join("spoof.battps.list"), ps_list);
    let _ = fs::write(run_dir(env).join("spoof.battns.list"), ns_list);
    any
}

fn render_battery_uevent(env: &SysEnv, original: &str, celsius: i64) -> String {
    let dir = &env.ps_batt_dir;
    let mut out = String::new();
    let mut has_temp = false;
    for line in original.lines() {
        let Some((key, value)) = line.split_once('=') else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        let mut next = value.to_string();
        if key == "POWER_SUPPLY_TEMP" || key == "TEMP" {
            has_temp = true;
            next = (celsius * 10).to_string();
        } else if let Some(field) = key.strip_prefix("POWER_SUPPLY_") {
            let file = field.to_ascii_lowercase();
            if let Some(current) = read_trimmed(&dir.join(&file)) {
                next = current;
            }
        }
        out.push_str(key);
        out.push('=');
        out.push_str(&next);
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
        let Ok(text) = fs::read_to_string(&target) else {
            return false;
        };
        if text.trim().is_empty() {
            return false;
        }
        let _ = fs::write(&backup_path, &text);
    }
    let Ok(original) = fs::read_to_string(&backup_path) else {
        return false;
    };
    let rendered = render_battery_uevent(env, &original, celsius);
    let temp_file = run_dir(env).join("uevent.battery.temp");
    if fs::write(&temp_file, &rendered).is_err() {
        return false;
    }
    let _ = fs::set_permissions(&temp_file, fs::Permissions::from_mode(0o644));
    unmount_lazy(&target);
    if bind_mount(&temp_file, &target) {
        let _ = fs::write(
            run_dir(env).join("spoof.battuevent.list"),
            format!("{}\n", target.display()),
        );
        let mut ns = fs::read_to_string(run_dir(env).join("spoof.battns.list")).unwrap_or_default();
        ns.push_str(&format!("{}|{}\n", target.display(), temp_file.display()));
        let _ = fs::write(run_dir(env).join("spoof.battns.list"), ns);
        true
    } else {
        false
    }
}

pub fn refresh_battery_uevent(env: &SysEnv) {
    let backup_path = run_dir(env).join("uevent.battery.orig");
    let Ok(original) = fs::read_to_string(&backup_path) else {
        return;
    };
    let Ok(celsius) = read_trimmed(&marker_path(env, "batt"))
        .unwrap_or_default()
        .parse::<i64>()
    else {
        return;
    };
    let target = env.ps_batt_dir.join("uevent");
    if !mountinfo_ours(env, &target) {
        return;
    }
    let rendered = render_battery_uevent(env, &original, celsius);
    let temp_file = run_dir(env).join("uevent.battery.temp");
    if fs::write(&temp_file, rendered).is_ok() {
        let _ = fs::set_permissions(&temp_file, fs::Permissions::from_mode(0o644));
    }
}


fn real_zone_temp_c(env: &SysEnv, zone: &Zone) -> Option<i64> {
    let name = zone.path.file_name()?.to_string_lossy().to_string();
    let backup = run_dir(env).join(format!("{}.real", name));
    if let Some(raw) = read_trimmed(&backup) {
        temp_norm(&raw)
    } else {
        zone_temp(zone)
    }
}

pub fn apply_scope(env: &SysEnv, zones: &[Zone], scope: &str, celsius: i64) -> usize {
    if !(20..=100).contains(&celsius) || !ensure_run_dir(env) {
        return 0;
    }
    let sentinel = pick_batt_zone(zones).or_else(|| pick_sentinel(zones));
    let mut list = String::new();
    let mut count = 0usize;
    for (index, zone) in zones.iter().enumerate() {
        if !in_scope(&zone.ty, scope) || sentinel == Some(index) {
            continue;
        }
        let temp_path = zone.path.join("temp");
        let Some(raw) = read_trimmed(&temp_path) else {
            continue;
        };
        let first = raw
            .split('.')
            .next()
            .unwrap_or(&raw)
            .parse::<i64>()
            .unwrap_or(0);
        let name = zone
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if real_zone_temp_c(env, zone).is_some_and(|real| real <= celsius) {
            if mountinfo_ours(env, &temp_path) {
                unmount_lazy(&temp_path);
            }
            remove_spoof_files(env, &name);
            continue;
        }
        let backup = run_dir(env).join(format!("{}.real", name));
        if !backup.is_file() {
            let _ = fs::write(&backup, &raw);
        }
        let value = if first >= 2000 {
            celsius * 1000
        } else if first >= 150 {
            celsius * 10
        } else {
            celsius
        };
        let spoof_path = spoof_file(env, &name);
        if mountinfo_ours(env, &temp_path)
            && read_trimmed(&spoof_path).and_then(|raw| raw.parse::<i64>().ok()) == Some(value)
        {
            count += 1;
            list.push_str(&format!("{}\n", zone.path.display()));
            continue;
        }
        let Some(temp_file) = write_spoof_file(env, &name, value) else {
            continue;
        };
        unmount_lazy(&temp_path);
        if bind_mount(&temp_file, &temp_path) {
            count += 1;
            list.push_str(&format!("{}\n", zone.path.display()));
        }
    }
    if scope == "batt" {
        let real_c = pick_batt_zone(zones).and_then(|index| zone_temp(&zones[index]));
        if real_c.is_some_and(|real| real > celsius) {
            if apply_batt_ps(env, celsius, real_c) {
                count += 1;
            }
            if apply_batt_uevent(env, celsius) {
                count += 1;
            }
        }
    }
    let _ = fs::write(list_path(env, scope), list);
    if count > 0 {
        let _ = fs::write(marker_path(env, scope), format!("{}\n", celsius));
    } else {
        let _ = fs::remove_file(marker_path(env, scope));
    }
    count
}

pub fn clear_scope(env: &SysEnv, zones: &[Zone], scope: &str) {
    let list = list_path(env, scope);
    let mut remaining: Vec<PathBuf> = Vec::new();
    if let Ok(text) = fs::read_to_string(&list) {
        for line in text.lines() {
            let zone = PathBuf::from(line.trim());
            if zone.as_os_str().is_empty() {
                continue;
            }
            let target = zone.join("temp");
            if mountinfo_ours(env, &target) {
                unmount_lazy(&target);
                if mountinfo_ours(env, &target) {
                    remaining.push(zone);
                    continue;
                }
            }
            if let Some(name) = zone.file_name() {
                remove_spoof_files(env, &name.to_string_lossy());
            }
        }
    }
    for zone in zones {
        if !in_scope(&zone.ty, scope) {
            continue;
        }
        let target = zone.path.join("temp");
        let mut keep = false;
        if mountinfo_ours(env, &target) {
            unmount_lazy(&target);
            if mountinfo_ours(env, &target) {
                keep = true;
            }
        }
        if keep {
            if !remaining.contains(&zone.path) {
                remaining.push(zone.path.clone());
            }
            continue;
        }
        if let Some(name) = zone.path.file_name() {
            remove_spoof_files(env, &name.to_string_lossy());
        }
    }
    if remaining.is_empty() {
        let _ = fs::remove_file(&list);
        let _ = fs::remove_file(marker_path(env, scope));
    } else {
        let mut text = String::new();
        for path in &remaining {
            text.push_str(&format!("{}\n", path.display()));
        }
        let _ = fs::write(&list, text);
    }
    if scope == "batt" {
        clear_batt_ps(env);
        clear_batt_uevent(env);
        clear_battery_namespaces(env);
    }
}

pub fn read_real_battery_temp_c(env: &SysEnv, zones: &[Zone]) -> Option<i64> {
    if let Some(index) = pick_batt_zone(zones) {
        if let Some(value) = zone_temp(&zones[index]) {
            return Some(value);
        }
    }
    crate::sys::read_battery_log(env).map(|battery| battery.batt_temp / 10)
}
