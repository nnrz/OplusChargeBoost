// SPDX-License-Identifier: GPL-2.0-only
// Vendor thermal configuration overlay for OplusChargeBoost.
// Independent implementation; refresh-rate files are deliberately excluded.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::sys::{find_cmd, read_trimmed, SysEnv, MODULE_VERSION};

const HIGH_TEMP_TAGS: &[(&str, &str)] = &[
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
];

const LEGACY_TAGS: &[(&str, &str)] = &[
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
];

fn target_name(name: &str) -> bool {
    (name.starts_with("sys_high_temp_protect_") && name.ends_with(".xml"))
        || (name.starts_with("sys_thermal_control_config") && name.ends_with(".xml"))
        || name == "sys_thermal_config.xml"
        || name == "devices_config.json"
        || name == "QEGA_Config.txt"
        || (name.starts_with("charging_") && name.ends_with(".txt"))
}

fn collect_targets(base: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(base) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|value| value.to_str()) {
                if target_name(name) {
                    found.push(path);
                }
            }
            continue;
        }
        if !path.is_dir() {
            continue;
        }
        let Ok(children) = fs::read_dir(&path) else {
            continue;
        };
        for child in children.flatten() {
            let child_path = child.path();
            if !child_path.is_file() {
                continue;
            }
            if let Some(name) = child_path.file_name().and_then(|value| value.to_str()) {
                if target_name(name) {
                    found.push(child_path);
                }
            }
        }
    }
    found.sort();
    found
}

fn cfg_dirs(env: &SysEnv) -> Vec<PathBuf> {
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut dirs = Vec::new();
    for dir in &env.thermal_cfg_dirs {
        let key = fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        dirs.push(dir.clone());
    }
    dirs
}

fn replace_literals(mut text: String, pairs: &[(&str, &str)]) -> String {
    for (old, new) in pairs {
        text = text.replace(old, new);
    }
    text
}

fn set_tag_value(text: &str, tag: &str, value: &str) -> String {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let mut out = text.to_string();
    if let Some(start) = out.find(&open) {
        let value_start = start + open.len();
        if let Some(relative_end) = out[value_start..].find(&close) {
            out.replace_range(value_start..value_start + relative_end, value);
        }
    }
    out
}

fn set_attribute_all(text: &str, attribute: &str, value: &str) -> String {
    let needle = format!("{}=\"", attribute);
    let mut out = text.to_string();
    let mut cursor = 0usize;
    while let Some(relative) = out[cursor..].find(&needle) {
        let start = cursor + relative + needle.len();
        let Some(end_relative) = out[start..].find('"') else {
            break;
        };
        out.replace_range(start..start + end_relative, value);
        cursor = start + value.len();
    }
    out
}

fn rewrite_high_temp(text: &str) -> String {
    let mut out = replace_literals(
        text.to_string(),
        &[("=\"true\"", "=\"false\""), (">true<", ">false<")],
    );
    for (tag, value) in HIGH_TEMP_TAGS {
        out = set_tag_value(&out, tag, value);
    }
    out
}

fn rewrite_control(text: &str) -> String {
    let replaced = text.replace("=\"true\"", "=\"false\"");
    let mut out = String::with_capacity(replaced.len());
    for line in replaced.split_inclusive('\n') {
        if line.contains("<gear_config") {
            out.push_str(&set_attribute_all(line, "tempGear", "99"));
        } else {
            out.push_str(line);
        }
    }
    out
}

fn rewrite_legacy(text: &str) -> String {
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        if line.contains("Enable") || line.contains("enable") {
            out.push_str(&line.replace(">1<", ">0<"));
        } else {
            out.push_str(line);
        }
    }
    for (tag, value) in LEGACY_TAGS {
        out = set_tag_value(&out, tag, value);
    }
    out
}

fn rewrite_devices(text: &str) -> String {
    replace_literals(
        text.to_string(),
        &[
            ("150,450]", "100,500]"),
            ("\"high.capacity.threshold\": 100", "\"high.capacity.threshold\": 85"),
        ],
    )
}

fn rewrite_qega(text: &str, batt_spoof: bool) -> String {
    let skin = if batt_spoof { "battery" } else { "xo-therm" };
    let mut out = replace_literals(
        text.to_string(),
        &[
            (
                "SkinTemperatureNode: xo-therm",
                &format!("SkinTemperatureNode: {}", skin),
            ),
            ("100001 hok 48000 1200", "180001 hok 55000 2000"),
            (
                "100001 hok   48000   1200",
                "180001 hok         55000          2000",
            ),
        ],
    );
    out = replace_literals(
        out,
        &[
            ("100001 hok 48000 1200", "100001 hok 52000 2000 1800"),
            (
                "100001 hok   48000   1200",
                "100001 hok   52000   2000   1800",
            ),
        ],
    );
    out
}

fn rewrite_curve(text: &str, offset: i64) -> Option<String> {
    let mut valid = 0usize;
    let mut non_zero = 0usize;
    let mut previous = -1i64;
    let mut direction = 0i64;
    let mut maximum = 0i64;
    let mut lines = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split(',').collect();
        let is_curve = fields.len() == 3
            && fields
                .iter()
                .all(|field| field.trim().parse::<i64>().is_ok());
        if !is_curve {
            lines.push(line.to_string());
            continue;
        }
        let value: i64 = fields[0].parse().unwrap_or(0);
        valid += 1;
        if value > 600 {
            return None;
        }
        if value != 0 {
            if non_zero > 0 {
                if value > previous {
                    if direction < 0 {
                        return None;
                    }
                    direction = 1;
                } else if value < previous {
                    if direction > 0 {
                        return None;
                    }
                    direction = -1;
                }
            }
            previous = value;
            non_zero += 1;
            if value > maximum {
                maximum = value;
            }
        }
        let shifted = (value + offset).min(600);
        lines.push(format!("{},{},{}", shifted, fields[1], fields[2]));
    }
    if valid == 0 || non_zero < 2 || maximum < 100 {
        return None;
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

fn xml_balanced(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut opens = 0i64;
    let mut closes = 0i64;
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] != b'<' {
            index += 1;
            continue;
        }
        if index + 1 < bytes.len() && bytes[index + 1] == b'/' {
            closes += 1;
            index += 1;
            continue;
        }
        if index + 1 < bytes.len()
            && (bytes[index + 1].is_ascii_alphabetic() || bytes[index + 1] == b'_')
        {
            let mut end = index;
            while end < bytes.len() && bytes[end] != b'>' {
                end += 1;
            }
            if end == index || end == bytes.len() || bytes[end - 1] != b'/' {
                opens += 1;
            }
            index = end;
        }
        index += 1;
    }
    opens == closes
}

fn xml_token_count(text: &str) -> i64 {
    let bytes = text.as_bytes();
    let mut count = 0i64;
    for index in 0..bytes.len() {
        if bytes[index] == b'<'
            && index + 1 < bytes.len()
            && (bytes[index + 1].is_ascii_alphabetic()
                || bytes[index + 1] == b'_'
                || bytes[index + 1] == b'/')
        {
            count += 1;
        }
    }
    count
}

fn verify_xml(original: &str, rewritten: &str) -> bool {
    if rewritten.trim().is_empty() {
        return false;
    }
    let leading = rewritten.trim_start_matches('\u{feff}');
    if !leading.starts_with('<') {
        return false;
    }
    xml_balanced(original)
        && xml_balanced(rewritten)
        && xml_token_count(original) == xml_token_count(rewritten)
}

fn verify_json(original: &str, rewritten: &str) -> bool {
    let original_braces = original.chars().filter(|ch| *ch == '{' || *ch == '}').count();
    let rewritten_braces = rewritten.chars().filter(|ch| *ch == '{' || *ch == '}').count();
    original_braces == rewritten_braces && !rewritten.is_empty()
}

pub fn transform_text(
    name: &str,
    original: &str,
    curve_offset: i64,
    batt_spoof: bool,
) -> Option<String> {
    let (rewritten, kind) = if name.starts_with("sys_high_temp_protect_") && name.ends_with(".xml") {
        (rewrite_high_temp(original), "xml")
    } else if name.starts_with("sys_thermal_control_config") && name.ends_with(".xml") {
        (rewrite_control(original), "xml")
    } else if name == "sys_thermal_config.xml" {
        (rewrite_legacy(original), "xml")
    } else if name == "devices_config.json" {
        (rewrite_devices(original), "json")
    } else if name == "QEGA_Config.txt" {
        (rewrite_qega(original, batt_spoof), "text")
    } else if name.starts_with("charging_") && name.ends_with(".txt") {
        (rewrite_curve(original, curve_offset)?, "text")
    } else {
        return None;
    };
    let valid = match kind {
        "xml" => verify_xml(original, &rewritten),
        "json" => verify_json(original, &rewritten),
        _ => !rewritten.is_empty(),
    };
    (valid && rewritten != original).then_some(rewritten)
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
    fn visit(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                visit(&path, out);
            } else if path.is_file() {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    visit(dir, &mut out);
    out.sort();
    out
}

fn backup_original(env: &SysEnv, source: &Path) -> bool {
    let Ok(relative) = source.strip_prefix("/") else {
        return false;
    };
    let target = backup_dir(env).join(relative);
    if target.exists() {
        return true;
    }
    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::copy(source, &target).is_ok()
}

fn fingerprint(curve_offset: i64, batt_spoof: bool) -> String {
    format!("{}-{}-{}", MODULE_VERSION, curve_offset, u8::from(batt_spoof))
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

fn overlay_prefixes(env: &SysEnv) -> Vec<String> {
    let mut prefixes = vec![format!(
        "{}/",
        overrides_dir(env).to_string_lossy().trim_end_matches('/')
    )];
    if let Ok(canonical) = fs::canonicalize(overrides_dir(env)) {
        let prefix = format!("{}/", canonical.to_string_lossy().trim_end_matches('/'));
        if !prefixes.contains(&prefix) {
            prefixes.push(prefix);
        }
    }
    prefixes
}

fn mountinfo_ours(env: &SysEnv, target: &Path) -> bool {
    let Ok(table) = fs::read_to_string("/proc/self/mountinfo") else {
        return false;
    };
    let prefixes = overlay_prefixes(env);
    let target_text = target.to_string_lossy();
    table.lines().any(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        fields.len() >= 6
            && fields[4] == target_text.as_ref()
            && prefixes.iter().any(|prefix| fields[3].starts_with(prefix))
    })
}

pub fn any_mounted(env: &SysEnv) -> bool {
    let Ok(table) = fs::read_to_string("/proc/self/mountinfo") else {
        return false;
    };
    let prefix = format!(
        "{}/",
        overrides_dir(env).to_string_lossy().trim_end_matches('/')
    );
    table.lines().any(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        fields.len() >= 6 && fields[3].starts_with(&prefix)
    })
}

pub fn umount_overrides(env: &SysEnv) {
    for file in collect_files(&overrides_dir(env)) {
        let Ok(relative) = file.strip_prefix(overrides_dir(env)) else {
            continue;
        };
        let target = Path::new("/").join(relative);
        if target.exists() && mountinfo_ours(env, &target) {
            unmount_lazy(&target);
        }
    }
    let prefix = format!(
        "{}/",
        overrides_dir(env).to_string_lossy().trim_end_matches('/')
    );
    if let Ok(table) = fs::read_to_string("/proc/self/mountinfo") {
        for line in table.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() >= 6 && fields[3].starts_with(&prefix) {
                unmount_lazy(Path::new(fields[4]));
            }
        }
    }
}

pub fn build_overrides(env: &SysEnv, curve_offset: i64, batt_spoof: bool) {
    let fingerprint = fingerprint(curve_offset, batt_spoof);
    let overrides = overrides_dir(env);
    let count = collect_files(&overrides).len();
    if built_file(env).is_file()
        && read_trimmed(&built_file(env)).as_deref() == Some(fingerprint.as_str())
        && count > 0
    {
        return;
    }
    if any_mounted(env) {
        umount_overrides(env);
    }
    let _ = fs::remove_dir_all(&overrides);
    let _ = fs::create_dir_all(&overrides);
    for base in cfg_dirs(env) {
        if !base.is_dir() {
            continue;
        }
        for source in collect_targets(&base) {
            let Ok(relative) = source.strip_prefix("/") else {
                continue;
            };
            let target = overrides.join(relative);
            let Ok(original) = fs::read_to_string(&source) else {
                continue;
            };
            let name = source
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("");
            let Some(rewritten) = transform_text(name, &original, curve_offset, batt_spoof) else {
                continue;
            };
            if !backup_original(env, &source) {
                continue;
            }
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&target, rewritten);
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o644));
        }
    }
    let _ = fs::write(built_file(env), format!("{}\n", fingerprint));
}

pub fn mount_overrides(env: &SysEnv) {
    let overrides = overrides_dir(env);
    for source in collect_files(&overrides) {
        let Ok(relative) = source.strip_prefix(&overrides) else {
            continue;
        };
        let target = Path::new("/").join(relative);
        if !target.exists() {
            continue;
        }
        if mountinfo_ours(env, &target) {
            unmount_lazy(&target);
        }
        let _ = bind_mount(&source, &target);
    }
}

pub fn overlay_state(env: &SysEnv) -> (usize, usize) {
    let overrides = overrides_dir(env);
    let files = collect_files(&overrides);
    let total = files.len();
    let mut mounted = 0usize;
    for source in &files {
        let Ok(relative) = source.strip_prefix(&overrides) else {
            continue;
        };
        let target = Path::new("/").join(relative);
        if let (Ok(original), Ok(current)) = (fs::read(source), fs::read(&target)) {
            if original == current {
                mounted += 1;
            }
        }
    }
    (mounted, total)
}

pub fn mount_watch(env: &SysEnv, curve_offset: i64, batt_spoof: bool) {
    build_overrides(env, curve_offset, batt_spoof);
    let (mounted, total) = overlay_state(env);
    if total > 0 && mounted < total {
        mount_overrides(env);
    }
}

pub fn cleanup(env: &SysEnv) {
    umount_overrides(env);
    let _ = fs::remove_dir_all(overrides_dir(env));
    let _ = fs::remove_file(built_file(env));
}
