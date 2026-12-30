// SPDX-License-Identifier: LicenseRef-MITNC-1.0
// Vendor thermal config overlay rewriting (bind mounts, plain root only).
// Adapted from XiaohaoQvQ/QuickCharge cfg.rs (MITNC-1.0); see THIRD_PARTY_NOTICES.md.
// Refresh-rate rewriting (thermallevel_to_fps.xml / xf_fps / hz_*) is intentionally NOT ported.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::sys::{find_cmd, read_trimmed, SysEnv, MODULE_VERSION};

fn target_name(name: &str) -> bool {
    (name.starts_with("sys_high_temp_protect_") && name.ends_with(".xml"))
        || (name.starts_with("sys_thermal_control_config") && name.ends_with(".xml"))
        || name == "sys_thermal_config.xml"
        || name == "devices_config.json"
        || name == "QEGA_Config.txt"
        || (name.starts_with("charging_") && name.ends_with(".txt"))
}

fn collect_targets(base: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(base) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_file() {
            if let Some(n) = p.file_name().and_then(|x| x.to_str()) {
                if target_name(n) {
                    out.push(p);
                }
            }
        } else if p.is_dir() {
            if let Ok(rd2) = fs::read_dir(&p) {
                for e2 in rd2.flatten() {
                    let p2 = e2.path();
                    if p2.is_file() {
                        if let Some(n) = p2.file_name().and_then(|x| x.to_str()) {
                            if target_name(n) {
                                out.push(p2);
                            }
                        }
                    }
                }
            }
        }
    }
    out.sort();
    out
}

fn cfg_dirs(env: &SysEnv) -> Vec<PathBuf> {
    let mut out: Vec<(PathBuf, PathBuf)> = Vec::new();
    for d in &env.thermal_cfg_dirs {
        let key = fs::canonicalize(d).unwrap_or_else(|_| d.clone());
        if out.iter().any(|(_, k)| *k == key) {
            continue;
        }
        out.push((d.clone(), key));
    }
    out.into_iter().map(|(d, _)| d).collect()
}

fn xf_high_temp_only(s: &str) -> String {
    let mut out = s.replace("=\"true\"", "=\"false\"");
    out = out.replace(">true<", ">false<");
    out
}

fn xf_control(s: &str) -> String {
    s.replace("=\"true\"", "=\"false\"")
}

fn xf_legacy(s: &str) -> String {
    let mut out = String::new();
    for line in s.split_inclusive('\n') {
        if line.contains("Enable") || line.contains("enable") {
            out.push_str(&line.replace(">1<", ">0<"));
        } else {
            out.push_str(line);
        }
    }
    out
}

fn xf_qega(s: &str, batt_spoof: bool) -> String {
    let sn = if batt_spoof { "battery" } else { "xo-therm" };
    let mut out = s.replace(
        "SkinTemperatureNode: xo-therm",
        &format!("SkinTemperatureNode: {}", sn),
    );
    out = out.replace("100001 hok 48000 1200", "180001 hok 55000 2000");
    out = out.replace(
        "100001 hok   48000   1200",
        "180001 hok         55000          2000",
    );
    out
}

fn xf_curve(offset: i64, s: &str) -> Option<String> {
    let mut valid = 0;
    let mut nz = 0;
    let mut prev = -1i64;
    let mut dir = 0i64;
    let mut mx = 0i64;
    let mut lines_out = Vec::new();
    for line in s.lines() {
        let f: Vec<&str> = line.split(',').collect();
        if f.len() == 3 && f.iter().all(|x| x.trim().parse::<i64>().is_ok()) {
            let v: i64 = f[0].parse().unwrap_or(0);
            valid += 1;
            if v > 600 {
                return None;
            }
            if v != 0 {
                if nz > 0 {
                    if v > prev {
                        if dir < 0 {
                            return None;
                        }
                        dir = 1;
                    } else if v < prev {
                        if dir > 0 {
                            return None;
                        }
                        dir = -1;
                    }
                }
                prev = v;
                nz += 1;
                if v > mx {
                    mx = v;
                }
            }
            let nv = (v + offset).min(600);
            lines_out.push(format!("{},{},{}", nv, f[1], f[2]));
        } else {
            lines_out.push(line.to_string());
        }
    }
    if valid == 0 || nz < 2 || mx < 100 {
        return None;
    }
    let mut out = lines_out.join("\n");
    if s.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

fn xml_balanced(s: &str) -> bool {
    let mut o = 0i64;
    let mut c = 0i64;
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            if i + 1 < b.len() && b[i + 1] == b'/' {
                c += 1;
            } else if i + 1 < b.len() && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'_') {
                let mut j = i;
                while j < b.len() && b[j] != b'>' {
                    j += 1;
                }
                if j == i || j == b.len() || b[j - 1] != b'/' {
                    o += 1;
                }
                i = j;
            }
        }
        i += 1;
    }
    o == c
}

fn xml_tags(s: &str) -> i64 {
    let mut n = 0;
    let b = s.as_bytes();
    for i in 0..b.len() {
        if b[i] == b'<'
            && i + 1 < b.len()
            && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'_' || b[i + 1] == b'/')
        {
            n += 1;
        }
    }
    n
}

fn verify_xml(orig: &str, out: &str) -> bool {
    if out.trim().is_empty() {
        return false;
    }
    let lead = out.trim_start_matches('\u{feff}');
    if !lead.starts_with('<') {
        return false;
    }
    xml_balanced(orig) && xml_balanced(out) && xml_tags(orig) == xml_tags(out)
}

fn verify_json(orig: &str, out: &str) -> bool {
    let a = orig.chars().filter(|c| *c == '{' || *c == '}').count();
    let b = out.chars().filter(|c| *c == '{' || *c == '}').count();
    a == b && !out.is_empty()
}

fn set_tag_value(s: &str, key: &str, val: &str) -> String {
    let open = format!("<{}>", key);
    let close = format!("</{}>", key);
    let mut out = s.to_string();
    if let Some(i) = out.find(&open) {
        let start = i + open.len();
        if let Some(j) = out[start..].find(&close) {
            out.replace_range(start..start + j, val);
        }
    }
    out
}

fn xf_high_temp_strong(s: &str) -> String {
    let mut out = xf_high_temp_only(s);
    for (k, v) in [
        ("isOpen", "0"),
        ("HighTemperatureProtectSwitch", "false"),
        ("HighTemperatureShutdownSwitch", "false"),
        ("HighTemperatureFirstStepSwitch", "false"),
        ("HighTemperatureProtectFirstStepIn", "550"),
        ("HighTemperatureProtectFirstStepOut", "530"),
        ("HighTemperatureProtectThresholdIn", "570"),
        ("HighTemperatureProtectThresholdOut", "550"),
        ("HighTemperatureProtectShutDown", "750"),
        ("MediumTemperatureProtectThreshold", "10000"),
        ("HighTemperatureDisableFlashSwitch", "false"),
        ("HighTemperatureDisableFlashLimit", "480"),
        ("HighTemperatureEnableFlashLimit", "470"),
        ("HighTemperatureDisableFlashChargeSwitch", "false"),
        ("HighTemperatureDisableFlashChargeLimit", "480"),
        ("HighTemperatureEnableFlashChargeLimit", "470"),
        ("camera_temperature_limit", "520"),
        ("HighTemperatureControlVideoRecordSwitch", "false"),
        ("HighTemperatureDisableVideoRecordLimit", "550"),
        ("HighTemperatureEnableVideoRecordLimit", "520"),
        ("ToleranceThreshold", "50"),
        ("ToleranceStart", "480"),
        ("ToleranceStop", "460"),
    ] {
        out = set_tag_value(&out, k, v);
    }
    out
}

fn set_attr_all(s: &str, key: &str, val: &str) -> String {
    let pat = format!("{}=\"", key);
    let mut out = s.to_string();
    let mut pos = 0usize;
    while let Some(i) = out[pos..].find(&pat) {
        let start = pos + i + pat.len();
        let Some(j) = out[start..].find('"') else {
            break;
        };
        out.replace_range(start..start + j, val);
        pos = start + val.len();
    }
    out
}

fn xf_control_strong(s: &str) -> String {
    let out = xf_control(s);
    let mut o = String::with_capacity(out.len());
    for line in out.split_inclusive('\n') {
        if line.contains("<gear_config") {
            o.push_str(&set_attr_all(line, "tempGear", "99"));
        } else {
            o.push_str(line);
        }
    }
    o
}

fn xf_legacy_strong(s: &str) -> String {
    let mut out = xf_legacy(s);
    for (k, v) in [
        ("isOpen", "0"),
        ("more_heat_threshold", "550"),
        ("heat_threshold", "530"),
        ("less_heat_threshold", "500"),
        ("preheat_threshold", "480"),
        ("preheat_dex_oat_threshold", "460"),
        ("thermal_battery_temp", "0"),
        ("is_feature_on", "0"),
        ("is_upload_log", "0"),
        ("is_upload_errlog", "0"),
    ] {
        out = set_tag_value(&out, k, v);
    }
    out
}

fn xf_devices_strong(s: &str) -> String {
    let mut out = s.replace("150,450]", "100,500]");
    out = out.replace("\"high.capacity.threshold\": 100", "\"high.capacity.threshold\": 85");
    out
}

fn xf_qega_strong(s: &str, batt_spoof: bool) -> String {
    let mut out = xf_qega(s, batt_spoof);
    out = out.replace("100001 hok 48000 1200", "100001 hok 52000 2000 1800");
    out = out.replace(
        "100001 hok   48000   1200",
        "100001 hok   52000   2000   1800",
    );
    out
}

pub fn transform_text(name: &str, os: &str, curve_offset: i64, batt_spoof: bool) -> Option<String> {
    let (out, kind) = if name.starts_with("sys_high_temp_protect_") && name.ends_with(".xml") {
        (xf_high_temp_strong(os), "xml")
    } else if name.starts_with("sys_thermal_control_config") && name.ends_with(".xml") {
        (xf_control_strong(os), "xml")
    } else if name == "sys_thermal_config.xml" {
        (xf_legacy_strong(os), "xml")
    } else if name == "devices_config.json" {
        (xf_devices_strong(os), "json")
    } else if name == "QEGA_Config.txt" {
        (xf_qega_strong(os, batt_spoof), "text")
    } else if name.starts_with("charging_") && name.ends_with(".txt") {
        (xf_curve(curve_offset, os)?, "text")
    } else {
        return None;
    };
    let ok = match kind {
        "xml" => verify_xml(os, &out),
        "json" => verify_json(os, &out),
        _ => !out.is_empty(),
    };
    if ok && out != os {
        Some(out)
    } else {
        None
    }
}

pub fn overrides_dir(env: &SysEnv) -> PathBuf {
    env.thermal_rewrite_dir.join("overrides")
}

fn backup_dir(env: &SysEnv) -> PathBuf {
    env.thermal_rewrite_dir.join("backup")
}

fn built_file(env: &SysEnv) -> PathBuf {
    env.thermal_rewrite_dir.join("built.id")
}

fn collect_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(d) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.is_file() {
                out.push(p);
            }
        }
    }
    walk(dir, &mut out);
    out.sort();
    out
}

fn backup_orig(env: &SysEnv, src: &Path) -> bool {
    let Ok(rel) = src.strip_prefix("/") else {
        return false;
    };
    let bk = backup_dir(env).join(rel);
    if bk.exists() {
        return true;
    }
    if let Some(p) = bk.parent() {
        let _ = fs::create_dir_all(p);
    }
    fs::copy(src, &bk).is_ok()
}

fn fingerprint(curve_offset: i64, batt_spoof: bool) -> String {
    format!("{}-{}-{}", MODULE_VERSION, curve_offset, u8::from(batt_spoof))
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
    let u = find_cmd("umount");
    run_ok(&u, &["-l", &path.to_string_lossy()])
}

fn mountinfo_ours(env: &SysEnv, target: &Path) -> bool {
    let Ok(s) = fs::read_to_string("/proc/self/mountinfo") else {
        return false;
    };
    let mut prefixes = vec![format!(
        "{}/",
        overrides_dir(env).to_string_lossy().trim_end_matches('/')
    )];
    if let Ok(c) = fs::canonicalize(overrides_dir(env)) {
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

pub fn any_mounted(env: &SysEnv) -> bool {
    let Ok(s) = fs::read_to_string("/proc/self/mountinfo") else {
        return false;
    };
    let pfx = format!(
        "{}/",
        overrides_dir(env).to_string_lossy().trim_end_matches('/')
    );
    s.lines().any(|line| {
        let f: Vec<&str> = line.split_whitespace().collect();
        f.len() >= 6 && f[3].starts_with(&pfx)
    })
}

pub fn umount_overrides(env: &SysEnv) {
    for f in collect_files(&overrides_dir(env)) {
        let Ok(rel) = f.strip_prefix(overrides_dir(env)) else {
            continue;
        };
        let dst = Path::new("/").join(rel);
        if dst.exists() && mountinfo_ours(env, &dst) {
            umount_lazy(&dst);
        }
    }
    if let Ok(s) = fs::read_to_string("/proc/self/mountinfo") {
        let pfx = format!(
            "{}/",
            overrides_dir(env).to_string_lossy().trim_end_matches('/')
        );
        for line in s.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() >= 6 && f[3].starts_with(&pfx) {
                umount_lazy(Path::new(f[4]));
            }
        }
    }
}

pub fn build_overrides(env: &SysEnv, curve_offset: i64, batt_spoof: bool) {
    let fp = fingerprint(curve_offset, batt_spoof);
    let odir = overrides_dir(env);
    let count = collect_files(&odir).len();
    if built_file(env).is_file()
        && read_trimmed(&built_file(env)).as_deref() == Some(fp.as_str())
        && count > 0
    {
        return;
    }
    if any_mounted(env) {
        umount_overrides(env);
    }
    let _ = fs::remove_dir_all(&odir);
    let _ = fs::create_dir_all(&odir);
    for base in cfg_dirs(env) {
        if !base.is_dir() {
            continue;
        }
        for src in collect_targets(&base) {
            let Ok(rel) = src.strip_prefix("/") else {
                continue;
            };
            let dst = odir.join(rel);
            let Ok(os) = fs::read_to_string(&src) else {
                continue;
            };
            let name = src.file_name().and_then(|x| x.to_str()).unwrap_or("");
            let Some(out) = transform_text(name, &os, curve_offset, batt_spoof) else {
                continue;
            };
            if !backup_orig(env, &src) {
                continue;
            }
            if let Some(p) = dst.parent() {
                let _ = fs::create_dir_all(p);
            }
            let _ = fs::write(&dst, out);
            let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o644));
        }
    }
    let _ = fs::write(built_file(env), format!("{}\n", fp));
}

pub fn mount_overrides(env: &SysEnv) {
    let odir = overrides_dir(env);
    let files = collect_files(&odir);
    if files.is_empty() {
        return;
    }
    for src in &files {
        let Ok(rel) = src.strip_prefix(&odir) else {
            continue;
        };
        let dst = Path::new("/").join(rel);
        if !dst.exists() {
            continue;
        }
        if mountinfo_ours(env, &dst) {
            umount_lazy(&dst);
        }
        let _ = mount_bind(src, &dst);
    }
}

pub fn overlay_state(env: &SysEnv) -> (usize, usize) {
    let odir = overrides_dir(env);
    let files = collect_files(&odir);
    let total = files.len();
    let mut hit = 0;
    for src in &files {
        let Ok(rel) = src.strip_prefix(&odir) else {
            continue;
        };
        let dst = Path::new("/").join(rel);
        if let (Ok(a), Ok(b)) = (fs::read(src), fs::read(&dst)) {
            if a == b {
                hit += 1;
            }
        }
    }
    (hit, total)
}

pub fn mount_watch(env: &SysEnv, curve_offset: i64, batt_spoof: bool) {
    build_overrides(env, curve_offset, batt_spoof);
    let (hit, total) = overlay_state(env);
    if total > 0 && hit < total {
        mount_overrides(env);
    }
}

pub fn cleanup(env: &SysEnv) {
    umount_overrides(env);
    let _ = fs::remove_dir_all(overrides_dir(env));
    let _ = fs::remove_file(built_file(env));
}
