// SPDX-License-Identifier: GPL-2.0-only
// Fork-specific regression tests migrated from the pre-split tests.rs.

use super::*;
use crate::config::{conf_update_keys, load_config_and_policy, render_default_conf_for_policy};
use crate::control::{parse_warm_stat, run_controller};
use crate::device::{
    check_platform_support, run_recon, select_ko_for_kernel, DevicePolicy, KoSelection,
    PlatformCaps,
};
use crate::service::{plan_ko_load, KoLoadPlan};
use crate::sys::{read_trimmed, sync_protocol_disables, EXPECTED_KO_ABI};
use crate::units::Temp01C;
use crate::webui::dispatch_webui;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

#[test]
fn test_ready_root_revalidates_live_mountinfo_after_selection() {
    use crate::vot::{discover, CandidateState, VoterBackend, VoterRoot};

    let (base, env) = make_temp_env("voter_live_mount");
    let debugfs = base.join("debug fs");
    let debug_vot = debugfs.join("oplus-votable");
    fs::create_dir_all(&debug_vot).unwrap();
    let escaped = debugfs.to_string_lossy().replace(' ', "\\040");
    let rw = format!(
        "1 0 1:1 / / rw shared:1 - ext4 /dev/root rw\n2 0 1:2 / {} rw shared:2 - debugfs debugfs rw,size=1M\n",
        escaped
    );
    let ro = format!(
        "1 0 1:1 / / rw shared:1 - ext4 /dev/root rw\n2 0 1:2 / {} ro shared:2 - debugfs debugfs ro,size=1M\n",
        escaped
    );
    let unmounted = "1 0 1:1 / / rw shared:1 - ext4 /dev/root rw\n";
    let mountinfo = base.join("mountinfo");
    fs::write(&mountinfo, &rw).unwrap();
    let missing_proc = base.join("no-proc-votable");
    let mut sel = discover(None, &missing_proc, &mountinfo);
    assert_eq!(sel.candidates.len(), 3);
    assert_eq!(sel.candidates[0].backend, VoterBackend::Procfs);
    assert_eq!(sel.candidates[0].state, CandidateState::Missing);
    assert_eq!(sel.candidates[1].backend, VoterBackend::Debugfs);
    assert_eq!(sel.candidates[1].state, CandidateState::Ready);
    sel.selected = Some(VoterRoot { path: debug_vot.clone(), backend: VoterBackend::Debugfs });
    assert_eq!(sel.ready_root(&debug_vot), Some(debug_vot.as_path()));

    // A selection cached from discovery must not stay writable after the
    // live mount becomes read-only, disappears, or its mountinfo is unreadable.
    fs::write(&mountinfo, &ro).unwrap();
    assert_eq!(sel.ready_root(&debug_vot), None);
    fs::write(&mountinfo, unmounted).unwrap();
    assert_eq!(sel.ready_root(&debug_vot), None, "unmounted debugfs leaves parent ext4 covering the dir");
    fs::write(&mountinfo, &rw).unwrap();
    assert_eq!(sel.ready_root(&debug_vot), Some(debug_vot.as_path()));
    fs::remove_file(&mountinfo).unwrap();
    assert_eq!(sel.ready_root(&debug_vot), None);
    fs::write(&mountinfo, &rw).unwrap();
    assert_eq!(sel.ready_root(&debug_vot), Some(debug_vot.as_path()));
    assert_eq!(sel.ready_root(&env.vot_dir), None);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_a17_direct_high_temp_hold_latches_hysteresis() {
    use crate::service::latch_high_temp_hold;
    use crate::sys::{ht_hold_exists, ht_hold_set};

    let (base, env) = make_temp_env("a17_ht_hold");
    let log = base.join("direct-service.log");
    fs::write(&log, "").unwrap();
    assert!(!ht_hold_exists(&env));

    // Below engage while disengaged: no latch and no write to stock.
    assert!(!latch_high_temp_hold(&env, Some(490), 495, 475, &log));
    assert!(!ht_hold_exists(&env));
    // At engage: start holding and create the durable stock marker.
    assert!(latch_high_temp_hold(&env, Some(495), 495, 475, &log));
    assert!(ht_hold_exists(&env));
    // Between resume and engage the hysteresis keeps the stock marker latched.
    assert!(latch_high_temp_hold(&env, Some(480), 495, 475, &log));
    assert!(ht_hold_exists(&env));
    // Only at/below resume does it clear and resume charging current.
    assert!(!latch_high_temp_hold(&env, Some(475), 495, 475, &log));
    assert!(!ht_hold_exists(&env));
    let txt = fs::read_to_string(&log).unwrap();
    assert!(txt.contains("HIGH_TEMP_HOLD_SERVICE temp=495 >= 495 -> stock"), "{}", txt);
    assert!(txt.contains("HIGH_TEMP_RESUME_SERVICE temp=475 <= 475"), "{}", txt);
    assert_eq!(txt.matches("HIGH_TEMP_HOLD_SERVICE").count(), 1, "{}", txt);
    assert_eq!(txt.matches("HIGH_TEMP_RESUME_SERVICE").count(), 1, "{}", txt);
    // With an existing latch and no fresh reading, the shared helper falls back
    // to read_battery_log, matching the voter lifecycle's existing semantics.
    ht_hold_set(&env);
    let fallback_active = latch_high_temp_hold(&env, None, 495, 475, &log);
    assert_eq!(fallback_active, ht_hold_exists(&env));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_device_product_reads_cache_and_env_override() {
    let (base, env) = make_temp_env("device_product_cache");
    assert_eq!(crate::sys::get_device_product(&env), "MOCK_BOARD");
    fs::write(env.device_product_cache_file(), "CUSTOM_CODE\n").unwrap();
    assert_eq!(crate::sys::get_device_product(&env), "CUSTOM_CODE");
    fs::write(env.device_product_cache_file(), "UNKNOWN\n").unwrap();
    assert_eq!(crate::sys::get_device_product(&env), "UNKNOWN");
    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_a17_battery_log_vbus_mv_alias_parses_full_record() {
    let (base, env) = make_temp_env("a17_battlog");
    fs::write(
        &env.head_file,
        ",batt_temp,shell_temp,vbat_mv,vbat_min_mv,ibat_ma,input_cur_limit,charging_cur_set,batt_soc,ui_soc,wired_online,charge_type,ibus_ma,vbus_mv,smooth_soc,led_on,notify_code,stop_chg,mmi_chg,dischg_flag,user_usbtemp,float_voltage,otg_switch,cool_down,bcc_cool_down,normal_cool_down,subtype,sw_full,hw_full_by_sw,subboard_temp,in_rechging,prop_status,charging_state,pd_svooc,ac_online, [voocphy]:current_max, current_ap, current_batt_temp, current_bcc, current_slow_chg, adapter_version,fastchg_notify_status, fastchg_to_warm, oplus_voocphy_get_fastchg_to_warm, fastchg_dummy_start,fastchg_err_commu, fastchg_check_stop, fastchg_real_allow\n",
    )
    .unwrap();
    fs::write(
        &env.content_file,
        ",321,399,4155,4155,-109,2000,2200,71,71,1,5,0,8514,71,1,0,1,1,0,0,4470,0,3,0,3,0,0,0,-2740,0,1,1,0,1,30,12,30,0,0,106,2,0,0,0,0,0,1\n",
    )
    .unwrap();
    let b = crate::sys::read_battery_log(&env).expect("A17 battery_log with vbus_mv");
    assert_eq!(b.batt_temp, 321);
    assert_eq!(b.shell_temp, 399);
    assert_eq!(b.vbat_mv, 4155);
    assert_eq!(b.ibat_raw, -109);
    assert_eq!(b.batt_soc, 71);
    assert_eq!(b.ui_soc, 71);
    assert_eq!(b.wired_online, 1);
    assert_eq!(b.charge_type, 5);
    assert_eq!(b.wired_vbus_mv, 8514);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_a17_full_guard_gate_and_virtual_clock_lease() {
    use crate::service::{
        a17_full_guard_safe, A17FullGuardAction, A17FullGuardLease, A17FullGuardObs,
    };

    let base = A17FullGuardObs {
        guard_ready: true,
        vooc_enabled: true,
        cap_valid: true,
        wired_online: true,
        high_temp_hold: false,
        batt_temp_01c: Some(350),
        vbat_mv: Some(4200),
        ui_soc: Some(50),
        batt_soc: Some(50),
    };
    assert!(a17_full_guard_safe(&base));
    assert!(a17_full_guard_safe(&A17FullGuardObs {
        batt_temp_01c: Some(429),
        vbat_mv: Some(4350),
        ui_soc: Some(90),
        batt_soc: Some(90),
        ..base
    }));
    for bad in [
        A17FullGuardObs { guard_ready: false, ..base },
        A17FullGuardObs { vooc_enabled: false, ..base },
        A17FullGuardObs { cap_valid: false, ..base },
        A17FullGuardObs { wired_online: false, ..base },
        A17FullGuardObs { high_temp_hold: true, ..base },
        A17FullGuardObs { batt_temp_01c: Some(430), ..base },
        A17FullGuardObs { batt_temp_01c: Some(149), ..base },
        A17FullGuardObs { batt_temp_01c: None, ..base },
        A17FullGuardObs { vbat_mv: Some(4351), ..base },
        A17FullGuardObs { vbat_mv: Some(0), ..base },
        A17FullGuardObs { vbat_mv: None, ..base },
        A17FullGuardObs { ui_soc: Some(91), ..base },
        A17FullGuardObs { batt_soc: Some(91), ..base },
        A17FullGuardObs { ui_soc: Some(-1), ..base },
        A17FullGuardObs { ui_soc: None, ..base },
        A17FullGuardObs { batt_soc: None, ..base },
    ] {
        assert!(!a17_full_guard_safe(&bad), "unsafe observation accepted: {:?}", bad);
    }

    let mut lease = A17FullGuardLease::default();
    assert!(!lease.active(0));
    assert_eq!(lease.observe(0, true, true), A17FullGuardAction::Renew);
    assert!(lease.active(0));
    assert!(lease.active(5999));
    assert!(!lease.active(6000));
    assert_eq!(lease.observe(1000, true, true), A17FullGuardAction::None);
    assert!(lease.active(1000));
    assert_eq!(lease.observe(2000, true, true), A17FullGuardAction::Renew);
    assert_eq!(lease.observe(4000, true, false), A17FullGuardAction::None);
    assert!(lease.active(7999));
    assert!(!lease.active(8000));
    assert_eq!(lease.observe(8000, true, false), A17FullGuardAction::None);
    assert_eq!(lease.observe(9000, true, true), A17FullGuardAction::Renew);
    assert!(lease.active(9000));
    assert_eq!(lease.observe(9500, false, true), A17FullGuardAction::None);
    assert!(!lease.active(9500));
    lease.clear();
}

#[test]
fn test_a17_full_guard_stat_and_opt_in_parsing() {
    let (base, env) = make_temp_env("a17_full_stat");
    let stat = env.opluschargeboost_param_dir.join("a17_full_stat");
    let guard = env.opluschargeboost_param_dir.join("a17_full_guard");
    assert_eq!(crate::device::a17_full_stat(&env), None);
    assert_eq!(crate::device::a17_full_guard_requested(&env), 0);
    fs::write(&stat, "1 7 3 4 1\n").unwrap();
    assert_eq!(crate::device::a17_full_stat(&env), Some((true, 7, 3, 4, true)));
    fs::write(&guard, "1\n").unwrap();
    assert_eq!(crate::device::a17_full_guard_requested(&env), 1);
    fs::write(&guard, "2\n").unwrap();
    assert_eq!(crate::device::a17_full_guard_requested(&env), 0);
    for bad in [
        "1 7 3 4",
        "1 7 3 4 1 9",
        "2 7 3 4 1",
        "1 -1 3 4 1",
        "1 7 3 4 2",
    ] {
        fs::write(&stat, format!("{}\n", bad)).unwrap();
        assert_eq!(crate::device::a17_full_stat(&env), None, "{}", bad);
    }
    let _ = fs::remove_dir_all(base);
}

fn write_fake_ko(path: &PathBuf, vermagic: &str) {
    let modinfo = format!("vermagic={}\0", vermagic).into_bytes();
    let shstr = b"\0.modinfo\0.shstrtab\0";
    let mod_off = 64usize;
    let shstr_off = mod_off + modinfo.len();
    let shoff = (shstr_off + shstr.len() + 7) & !7;
    let mut data = vec![0u8; shoff + 3 * 64];
    data[0..4].copy_from_slice(b"\x7fELF");
    data[4] = 2;
    data[5] = 1;
    data[0x28..0x30].copy_from_slice(&(shoff as u64).to_le_bytes());
    data[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
    data[0x3c..0x3e].copy_from_slice(&3u16.to_le_bytes());
    data[0x3e..0x40].copy_from_slice(&2u16.to_le_bytes());
    data[mod_off..mod_off + modinfo.len()].copy_from_slice(&modinfo);
    data[shstr_off..shstr_off + shstr.len()].copy_from_slice(shstr);
    let mut sec = |idx: usize, name: u32, ty: u32, off: usize, size: usize| {
        let h = shoff + idx * 64;
        data[h..h + 4].copy_from_slice(&name.to_le_bytes());
        data[h + 4..h + 8].copy_from_slice(&ty.to_le_bytes());
        data[h + 0x18..h + 0x20].copy_from_slice(&(off as u64).to_le_bytes());
        data[h + 0x20..h + 0x28].copy_from_slice(&(size as u64).to_le_bytes());
        data[h + 0x30..h + 0x38].copy_from_slice(&1u64.to_le_bytes());
    };
    sec(1, 1, 1, mod_off, modinfo.len());
    sec(2, 10, 3, shstr_off, shstr.len());
    fs::write(path, data).unwrap();
}

#[test]
fn test_android17_direct_route_is_exact_kmi_voter_first_and_runtime_stat_gated() {

    let (base, env) = make_temp_env("a17_direct");
    let osrel = "5.15.197-android13-8-o-01222-g2edadc49749d";
    let vm515 = "5.15.180 SMP preempt mod_unload modversions aarch64";
    fs::write(&env.osrelease_file, format!("{}\n", osrel)).unwrap();
    let ko_dir = env.mod_dir.join("bin/ko");
    fs::create_dir_all(&ko_dir).unwrap();
    let module = ko_dir.join("5.15-android13-8-4k.ko");
    write_fake_ko(&module, vm515);

    // Strict voter backend wins whenever it is actually usable.
    assert_eq!(crate::device::a17_direct_candidate(&env), Some(module.clone()));
    assert_eq!(
        crate::device::platform_preflight(&env),
        Ok(crate::device::PlatformRoute::Voter)
    );

    // With no voter backend, only the exact 5.15 KMI + major-matching module opens the direct route.
    fs::remove_dir_all(&env.vot_dir).unwrap();
    assert!(check_platform_support(&env).is_err());
    assert_eq!(
        crate::device::platform_preflight(&env),
        Ok(crate::device::PlatformRoute::A17DirectSvoocCap { module: module.clone() })
    );
    let direct_diag = crate::device::voter_discovery_report(&env);
    assert!(
        direct_diag.contains("a17_direct_candidate="),
        "{}",
        direct_diag
    );
    assert!(
        direct_diag.contains("voter route unavailable; a17-svooc-cap-only direct route available"),
        "{}",
        direct_diag
    );

    // Boot-time payload existence is not runtime proof: a17_stat ok=1 is required.
    assert!(crate::device::a17_direct_stat(&env).is_none());
    assert!(!crate::device::a17_direct_hook_ready(&env));
    let stat = env.opluschargeboost_param_dir.join("a17_stat");
    fs::write(&stat, "0 0 0\n").unwrap();
    assert_eq!(crate::device::a17_direct_stat(&env), Some((false, 0, 0)));
    assert!(!crate::device::a17_direct_hook_ready(&env));
    fs::write(&stat, "1 12 3\n").unwrap();
    assert_eq!(crate::device::a17_direct_stat(&env), Some((true, 12, 3)));
    assert!(crate::device::a17_direct_hook_ready(&env));
    fs::write(&stat, "1 12\n").unwrap();
    assert_eq!(crate::device::a17_direct_stat(&env), None);
    fs::write(&stat, "1 -1 0\n").unwrap();
    assert_eq!(crate::device::a17_direct_stat(&env), None);

    // Weak or wrong vermagic, wrong kernel KMI, or a missing module must fail closed.
    for weak in [
        "5.15.0-gdeadbeef",
        "5.15.0-gdeadbeef SMP preempt mod_unload modversions aarch64",
        "5.15.180 SMP preempt mod_unload modversions",
        "5.15.180 SMP preempt mod_unload modversions 16k",
        "5.15.180+ SMP preempt mod_unload modversions aarch64",
    ] {
        write_fake_ko(&module, weak);
        assert_eq!(crate::device::a17_direct_candidate(&env), None, "{}", weak);
        assert!(crate::device::platform_preflight(&env).is_err());
    }
    write_fake_ko(&module, "6.6.118-gabc SMP preempt mod_unload modversions aarch64");
    assert_eq!(crate::device::a17_direct_candidate(&env), None);
    assert!(crate::device::platform_preflight(&env).is_err());
    fs::remove_file(&module).unwrap();
    assert_eq!(crate::device::a17_direct_candidate(&env), None);
    assert!(crate::device::platform_preflight(&env).is_err());
    write_fake_ko(&module, vm515);
    fs::write(
        &env.osrelease_file,
        "6.6.118-android15-8-gb1422e39c313-abogki552867473-4k\n",
    )
    .unwrap();
    assert_eq!(crate::device::a17_direct_candidate(&env), None);
    assert!(crate::device::platform_preflight(&env).is_err());

    // A17 route status is gated by the live a17_stat probe, and A17 config
    // mutations must not touch legacy voter/hook parameters.
    fs::write(&env.osrelease_file, format!("{}\n", osrel)).unwrap();
    fs::write(&stat, "1 12 3\n").unwrap();
    assert!(matches!(
        crate::device::platform_preflight(&env),
        Ok(crate::device::PlatformRoute::A17DirectSvoocCap { .. })
    ));
    let a17_status = crate::webui::cmd_status(&env);
    assert!(
        a17_status.contains("PLATFORM_ROUTE=a17-svooc-cap-only\n"),
        "{}",
        a17_status
    );
    assert!(a17_status.contains("A17_DIRECT_READY=1\n"), "{}", a17_status);
    assert!(a17_status.contains("A17_STAT=1 12 3\n"), "{}", a17_status);
    assert!(a17_status.contains("A17_FULL_GUARD=\n"), "{}", a17_status);
    assert!(a17_status.contains("A17_FULL_STAT=\n"), "{}", a17_status);
    assert!(a17_status.contains("CTL_PHASE=stopped\n"), "{}", a17_status);

    let init_cap = env.opluschargeboost_param_dir.join("svooc_init_cap_ma");
    fs::write(&init_cap, "777\n").unwrap();
    let (code, out) = crate::webui::cmd_set_conf(&env, &["SVOOC_CAP_MAX=5000".to_string()]);
    assert_eq!(code, 0, "{}", out);
    assert!(out.contains("REPLUG_REQUIRED=0\n"), "{}", out);
    assert_eq!(fs::read_to_string(&init_cap).unwrap().trim(), "777");
    let (code, out) = crate::webui::cmd_reset_conf(&env);
    assert_eq!(code, 0, "{}", out);
    assert!(out.contains("REPLUG_REQUIRED=0\n"), "{}", out);
    assert_eq!(fs::read_to_string(&init_cap).unwrap().trim(), "777");
    fs::write(&stat, "0 0 0\n").unwrap();
    let a17_status_not_ready = crate::webui::cmd_status(&env);
    assert!(
        a17_status_not_ready.contains("A17_DIRECT_READY=0\n"),
        "{}",
        a17_status_not_ready
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_voter_discovery_auto_strict_gate_and_diagnostics() {
    use crate::device::{select_voter, voter_discovery_report};
    use crate::sys::{read_trimmed, set_disable_node_unlocked, vset_votable};
    use crate::vot::{discover, CandidateState, VoterBackend};

    let (base, mut env) = make_temp_env("voter_backend");
    let real_vot = env.vot_dir.clone();
    let debugfs = base.join("debug fs");
    fs::create_dir_all(&debugfs).unwrap();
    let debug_vot = debugfs.join("oplus-votable");
    std::os::unix::fs::symlink(&real_vot, &debug_vot).unwrap();
    let proc_vot = base.join("proc-vot");
    std::os::unix::fs::symlink(&real_vot, &proc_vot).unwrap();
    let mountinfo = base.join("mountinfo");
    let dbg_escaped = debugfs.to_string_lossy().replace(' ', "\\040");
    let rw_mountinfo = format!(
        "1 0 1:1 / / rw shared:1 - ext4 /dev/root rw\n2 0 1:2 / {} rw shared:2 - debugfs debugfs rw,size=1M\n",
        dbg_escaped,
    );
    let ro_mountinfo = format!(
        "1 0 1:1 / / rw shared:1 - ext4 /dev/root rw\n2 0 1:2 / {} ro shared:2 - debugfs debugfs ro,size=1M\n",
        dbg_escaped,
    );
    fs::write(&mountinfo, &rw_mountinfo).unwrap();

    // Auto mode: escaped debugfs mount is discovered; procfs wins when both
    // candidates pass the full capability + three-file gate.
    let auto = discover(None, &proc_vot, &mountinfo);
    assert!(!auto.explicit);
    assert!(auto.mountinfo_error.is_none());
    assert_eq!(auto.debugfs_mounts.len(), 1);
    assert_eq!(auto.debugfs_mounts[0].path, debugfs);
    assert!(!auto.debugfs_mounts[0].read_only);
    assert_eq!(auto.candidates.len(), 3);
    assert_eq!(auto.candidates[0].backend, VoterBackend::Procfs);
    assert_eq!(auto.candidates[0].state, CandidateState::Ready);
    assert_eq!(auto.candidates[1].backend, VoterBackend::Debugfs);
    assert_eq!(auto.candidates[1].state, CandidateState::Ready);
    assert_eq!(auto.candidates[2].backend, VoterBackend::Debugfs);
    assert_eq!(auto.candidates[2].path, debugfs.join("battery_debug/votables"));
    assert!(auto.candidates[2].uv_only);
    env.voter = auto;
    env.vot_dir = proc_vot.clone();
    select_voter(&mut env);
    assert_eq!(env.voter.selected.as_ref().unwrap().path, proc_vot);
    assert_eq!(env.voter.selected.as_ref().unwrap().backend, VoterBackend::Procfs);
    assert_eq!(env.vot_dir, proc_vot);
    assert!(env.voter.ready_root(&env.vot_dir).is_some());
    assert!(check_platform_support(&env).is_ok());
    assert!(vset_votable(&env, &env.vot_dir.join("FV_MAX/force_val"), "1"));
    assert_eq!(read_trimmed(&env.vot_dir.join("FV_MAX/force_val")).as_deref(), Some("1"));
    assert!(vset_votable(&env, &env.vot_dir.join("FV_MAX/force_val"), "0"));
    let ok_report = voter_discovery_report(&env);
    assert!(ok_report.contains("mode=auto\nselected="), "{}", ok_report);
    assert!(ok_report.contains("backend=procfs"), "{}", ok_report);
    assert!(ok_report.contains(&format!("debugfs_mount={} read_only=false", debugfs.display())), "{}", ok_report);
    assert!(ok_report.contains("support=ok\n"), "{}", ok_report);
    assert!(ok_report.contains(&format!("voter_node={}/FV_MAX state=status,force_val,force_active", proc_vot.display())), "{}", ok_report);

    // Auto reprobe switches to debugfs when procfs disappears, then back to
    // procfs when it returns. Both paths still pass the same capability gate.
    fs::remove_file(&proc_vot).unwrap();
    env.refresh_voter_selection_from(&proc_vot, &mountinfo);
    assert_eq!(env.voter.selected.as_ref().unwrap().path, debug_vot);
    assert_eq!(env.voter.selected.as_ref().unwrap().backend, VoterBackend::Debugfs);
    assert_eq!(env.vot_dir, debug_vot);
    assert!(check_platform_support(&env).is_ok());
    assert!(vset_votable(&env, &env.vot_dir.join("FV_MAX/force_val"), "1"));
    assert!(vset_votable(&env, &env.vot_dir.join("FV_MAX/force_val"), "0"));
    std::os::unix::fs::symlink(&real_vot, &proc_vot).unwrap();
    env.refresh_voter_selection_from(&proc_vot, &mountinfo);
    assert_eq!(env.voter.selected.as_ref().unwrap().path, proc_vot);
    assert_eq!(env.voter.selected.as_ref().unwrap().backend, VoterBackend::Procfs);
    assert_eq!(env.vot_dir, proc_vot);

    // A debugfs mount marked ro must fail closed: never select it and never
    // chmod/write a node under it (including dry-run paths).
    fs::write(&mountinfo, &ro_mountinfo).unwrap();
    fs::remove_file(&proc_vot).unwrap();
    env.voter = discover(None, &proc_vot, &mountinfo);
    env.vot_dir = proc_vot.clone();
    select_voter(&mut env);
    assert!(env.voter.selected.is_none());
    assert_eq!(env.vot_dir, proc_vot);
    assert_eq!(env.voter.candidates[0].state, CandidateState::Missing);
    assert_eq!(env.voter.candidates[1].state, CandidateState::ReadOnly);
    let ro_reason = check_platform_support(&env).unwrap_err();
    assert!(ro_reason.contains("read-only"), "{}", ro_reason);
    assert!(ro_reason.contains("debugfs"), "{}", ro_reason);
    // Manual `run` and every WebUI hardware/config-mutation command share the
    // same gate, so they cannot bypass install/service checks with a direct call.
    assert_eq!(run_controller(env.clone()), 1);
    for (cmd, extra) in [
        ("set_conf", Some("ufcs_enable=0")),
        ("reset_conf", None),
        ("stop_and_clear", None),
        ("clear_forces", None),
        ("restart_service", None),
        ("set_hook", Some("full_hook=1")),
    ] {
        let mut argv = vec![cmd.to_string()];
        if let Some(extra) = extra {
            argv.push(extra.to_string());
        }
        let (code, out) = dispatch_webui(&env, &argv);
        assert_eq!(code, 1, "{} bypassed platform gate: {}", cmd, out);
        assert!(out.contains("CODE=unsupported_platform"), "{}: {}", cmd, out);
    }
    let fv = real_vot.join("FV_MAX/force_val");
    let chg_active = real_vot.join("CHG_DISABLE/force_active");
    // vset_votable restores kernel-style 0444 after a successful write.
    fs::set_permissions(&fv, fs::Permissions::from_mode(0o644)).unwrap();
    fs::set_permissions(&chg_active, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(&fv, "0\n").unwrap();
    fs::write(&chg_active, "0\n").unwrap();
    for path in [&fv, &chg_active] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o444)).unwrap();
    }
    assert!(!vset_votable(&env, &debug_vot.join("FV_MAX/force_val"), "1"));
    assert!(!set_disable_node_unlocked(&env, "CHG_DISABLE", 1));
    let mut dry = env.clone();
    dry.dry_run = true;
    assert!(!vset_votable(&dry, &debug_vot.join("FV_MAX/force_val"), "1"));
    assert!(!set_disable_node_unlocked(&dry, "CHG_DISABLE", 1));
    for path in [&fv, &chg_active] {
        assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o444);
        assert_eq!(read_trimmed(path).as_deref(), Some("0"));
        fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
    }

    // Explicit VOT is strict: a missing override never falls back to a valid
    // procfs/debugfs candidate, and auto refresh must not replace it.
    let bad = base.join("explicit-missing");
    let mut explicit = env.clone();
    explicit.voter = discover(Some(&bad), &proc_vot, &mountinfo);
    explicit.vot_dir = bad.clone();
    select_voter(&mut explicit);
    assert!(explicit.voter.explicit);
    assert!(explicit.voter.selected.is_none());
    assert_eq!(explicit.vot_dir, bad);
    assert!(!vset_votable(&explicit, &proc_vot.join("FV_MAX/force_val"), "1"));
    assert_eq!(read_trimmed(&fv).as_deref(), Some("0"));
    std::os::unix::fs::symlink(&real_vot, &proc_vot).unwrap();
    let snapshot = explicit.voter.clone();
    explicit.refresh_voter_selection_from(&proc_vot, &mountinfo);
    assert_eq!(explicit.voter, snapshot);
    assert_eq!(explicit.vot_dir, bad);
    let explicit_reason = check_platform_support(&explicit).unwrap_err();
    assert!(explicit_reason.contains("mode=explicit"), "{}", explicit_reason);

    // Explicit valid debugfs root works, but removing one required file from
    // FV_MAX makes the platform unsupported and blocks every node write.
    fs::write(&mountinfo, &rw_mountinfo).unwrap();
    env.voter = discover(Some(&debug_vot), &proc_vot, &mountinfo);
    env.vot_dir = debug_vot.clone();
    select_voter(&mut env);
    assert_eq!(env.voter.selected.as_ref().unwrap().backend, VoterBackend::Explicit);
    assert!(check_platform_support(&env).is_ok());
    let fv_status = real_vot.join("FV_MAX/status");
    let saved_fv_status = fs::read(&fv_status).unwrap();
    fs::remove_file(&fv_status).unwrap();
    assert!(!PlatformCaps::probe_votables_at(&real_vot).has_fv_max);
    assert!(!PlatformCaps::probe(&env).has_fv_max);
    env.voter = discover(Some(&debug_vot), &proc_vot, &mountinfo);
    select_voter(&mut env);
    assert!(env.voter.selected.is_none());
    let missing_reason = check_platform_support(&env).unwrap_err();
    assert!(missing_reason.contains("FV_MAX"), "{}", missing_reason);
    let missing_report = voter_discovery_report(&env);
    assert!(missing_report.contains("support=unsupported"), "{}", missing_report);
    assert!(missing_report.contains(&format!("voter_node={}/FV_MAX state=missing[status]", debug_vot.display())), "{}", missing_report);
    fs::set_permissions(&fv, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(!vset_votable(&env, &debug_vot.join("FV_MAX/force_val"), "1"));
    assert_eq!(fs::metadata(&fv).unwrap().permissions().mode() & 0o777, 0o444);
    assert_eq!(read_trimmed(&fv).as_deref(), Some("0"));
    fs::set_permissions(&fv, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(&fv_status, saved_fv_status).unwrap();

    // A present-but-incomplete optional *_DISABLE node is not a clean stock-only
    // skip: report failure instead of silently pretending the sync succeeded.
    env.voter = discover(Some(&debug_vot), &proc_vot, &mountinfo);
    env.vot_dir = debug_vot.clone();
    select_voter(&mut env);
    assert!(check_platform_support(&env).is_ok());
    let disable_val = real_vot.join("UFCS_DISABLE/force_val");
    let saved_disable_val = fs::read(&disable_val).unwrap();
    fs::remove_file(&disable_val).unwrap();
    let partial_caps = PlatformCaps::probe(&env);
    assert!(partial_caps.has_ufcs_disable);
    assert!(!sync_protocol_disables(&env, 1, 1, 1));
    assert!(!vset_votable(&env, &debug_vot.join("UFCS_DISABLE/force_val"), "1"));
    assert!(!disable_val.exists());
    fs::write(&disable_val, saved_disable_val).unwrap();

    // Read-only recon prints candidate/mount diagnostics but must not read or
    // leak status contents when no writable backend was selected.
    fs::write(&mountinfo, &ro_mountinfo).unwrap();
    fs::remove_file(&proc_vot).unwrap();
    let mut recon_env = env.clone();
    recon_env.voter = discover(None, &proc_vot, &mountinfo);
    recon_env.vot_dir = proc_vot.clone();
    select_voter(&mut recon_env);
    let ufcs_status = real_vot.join("UFCS_CURR/status");
    let saved_ufcs_status = fs::read(&ufcs_status).unwrap();
    let canary = "OPLUSCHARGEBOOST_STATUS_CONTENT_MUST_NOT_LEAK";
    fs::write(&ufcs_status, format!("{}\n", canary)).unwrap();
    let recon = run_recon(&recon_env);
    fs::write(&ufcs_status, saved_ufcs_status).unwrap();
    assert!(recon.contains("[VOTER_DISCOVERY]\n"), "{}", recon);
    assert!(recon.contains("mode=auto\nselected=none"), "{}", recon);
    assert!(recon.contains(&format!("debugfs_mount={} read_only=true", debugfs.display())), "{}", recon);
    assert!(recon.contains(&format!("voter_candidate={} backend=debugfs state=read-only", debug_vot.display())), "{}", recon);
    assert!(recon.contains(&format!("voter_node={}/FV_MAX state=status,force_val,force_active", debug_vot.display())), "{}", recon);
    assert!(recon.contains("[VOTABLES]\nsource=unavailable (no ready voter backend; status reads skipped)"), "{}", recon);
    assert!(!recon.contains(canary), "status contents leaked into read-only recon");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_515_kernel_requires_exact_kmi_without_cross_version_fallback() {
    let (base, env) = make_temp_env("open515");
    let osrel = "5.15.197-android13-8-o-01222-g2edadc49749d";
    let ko_dir = env.mod_dir.join("bin/ko");
    fs::create_dir_all(&ko_dir).unwrap();
    fs::write(ko_dir.join("6.1-android14-11-4k.ko"), b"fake-61-ko").unwrap();
    fs::write(ko_dir.join("6.6-android15-8-4k.ko"), b"fake-66-ko").unwrap();
    fs::write(env.mod_dir.join("bin/opluschargeboost.ko"), b"legacy-residual-ko").unwrap();

    let kmi = Some("5.15-android13-8-4k".to_string());
    let none = KoSelection::NoneAvailable { kmi: kmi.clone() };
    assert_eq!(select_ko_for_kernel(&env.mod_dir, osrel), none);
    // 未装载：计划不加载，绝不复用 6.x / legacy 残留候选。
    fs::write(&env.proc_modules, "oplus_chg_v2 100000 0 - Live 0x0\n").unwrap();
    assert_eq!(plan_ko_load(&env, osrel, false), KoLoadPlan::FreshLoad(none.clone()));

    // 已载旧 ABI：没有替换候选时不卸载/不加载；控制器运行时保留。
    fs::write(&env.proc_modules, "opluschargeboost 65536 0 - Live 0x0\n").unwrap();
    fs::write(env.opluschargeboost_param_dir.join("ko_abi"), "1\n").unwrap();
    assert_eq!(
        plan_ko_load(&env, osrel, false),
        KoLoadPlan::KeepStale { loaded_abi: Some(1), reason: "no_replacement_ko" }
    );
    assert_eq!(
        plan_ko_load(&env, osrel, true),
        KoLoadPlan::KeepStale { loaded_abi: Some(1), reason: "controller_running" }
    );
    // 已载当前 ABI：直接复用。
    fs::write(env.opluschargeboost_param_dir.join("ko_abi"), format!("{}\n", EXPECTED_KO_ABI)).unwrap();
    assert_eq!(plan_ko_load(&env, osrel, false), KoLoadPlan::AlreadyCurrent(EXPECTED_KO_ABI));

    // 专用 KMI 候选存在时精确命中并按热替换/装载规划。
    let ko515 = ko_dir.join("5.15-android13-8-4k.ko");
    fs::write(&ko515, b"fake-515-ko").unwrap();
    let matched = KoSelection::MatchedKmi {
        path: ko515.clone(),
        kmi: "5.15-android13-8-4k".to_string(),
    };
    assert_eq!(select_ko_for_kernel(&env.mod_dir, osrel), matched);
    fs::write(env.opluschargeboost_param_dir.join("ko_abi"), "1\n").unwrap();
    assert_eq!(
        plan_ko_load(&env, osrel, false),
        KoLoadPlan::HotReplace { loaded_abi: Some(1), selection: KoSelection::MatchedKmi { path: ko515, kmi: "5.15-android13-8-4k".to_string() } }
    );
    // Existing KMI dispatch for other kernels is unchanged.
    let _ = fs::remove_file(env.opluschargeboost_param_dir.join("ko_abi"));
    fs::write(&env.proc_modules, "oplus_chg_v2 100000 0 - Live 0x0\n").unwrap();
    assert!(matches!(
        plan_ko_load(&env, "6.1.141-android14-11-o-g41d58e50fc53", false),
        KoLoadPlan::FreshLoad(KoSelection::MatchedKmi { .. })
    ));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_a17_debugfs_uv_only_root_fallback() {
    use crate::device::{check_platform_support, select_voter};
    use crate::vot::discover;

    let (base, mut env) = make_temp_env("uv_only_root");
    let debugfs = base.join("debugfs");
    let uv_root = debugfs.join("battery_debug/votables");
    let gauge = uv_root.join("GAUGE_SHUTDOWN_VOLTAGE");
    fs::create_dir_all(&gauge).unwrap();
    fs::write(gauge.join("force_active"), "0\n").unwrap();
    fs::write(gauge.join("force_val"), "0\n").unwrap();
    fs::write(gauge.join("status"), "GAUGE_SHUTDOWN_VOLTAGE: effective=0\n").unwrap();
    let mountinfo = base.join("mountinfo-uv");
    fs::write(
        &mountinfo,
        format!(
            "1 0 1:1 / / rw shared:1 - ext4 /dev/root rw\n2 0 1:2 / {} rw shared:2 - debugfs debugfs rw,size=1M\n",
            debugfs.to_string_lossy().replace(' ', "\\040")
        ),
    )
    .unwrap();
    let proc_missing = base.join("no-proc-votable");
    env.voter = discover(None, &proc_missing, &mountinfo);
    env.vot_dir = proc_missing.clone();
    select_voter(&mut env);
    assert!(env.voter.selected.is_none());
    assert_eq!(env.vot_dir, uv_root);
    assert!(env.voter.candidates.iter().any(|c| c.path == uv_root && c.uv_only));
    assert!(check_platform_support(&env).is_err());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_installer_gates_voter_through_check_platform_binary() {
    let script = std::path::Path::new("dist/opluschargeboost/customize.sh");
    let body = fs::read_to_string(script).expect("installer script must be readable from crate root");
    assert!(body.contains("\"$MODPATH/bin/opluschargeboost\" check-platform"));
    assert!(!body.contains("/proc/oplus-votable"));
    assert!(body.contains("缺少平台校验程序"));
    assert!(body.contains("不兼容的充电平台"));
    let output = std::process::Command::new("sh")
        .arg("-n")
        .arg(script)
        .output()
        .expect("sh must be available to validate installer syntax");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn test_ko_abi11_canary_recon_and_stat_compat() {
    let (base, env) = make_temp_env("ko_abi9_canary");
    assert_eq!(EXPECTED_KO_ABI, 11);

    // 1. 9-col puc_stat (with orig_last_vbat) remains 100% compatible with existing 8-col consumers
    fs::write(
        env.opluschargeboost_param_dir.join("puc_stat"),
        "12 3 1 0 1 888 0 0 4480\n",
    )
    .unwrap();
    let (rc, st) = dispatch_webui(&env, &["status".into()]);
    assert_eq!(rc, 0);
    assert!(st.contains("PUC_STAT=12 3 1 0 1 888 0 0 4480\n"), "{}", st);
    assert!(st.contains("PUC_PATCHED=3\n"), "{}", st);
    assert!(st.contains("PUC_SKIPPED=0\n"), "{}", st);

    // 2. 18-col svooc_stat & 15-col warm_stat unchanged; svooc_canary exported in recon when present
    let sv = crate::control::parse_svooc_stat("1 1 1 500 73 0 480 0 1 1 440 495 500 1 1 1 50 1")
        .expect("18-col svooc_stat");
    assert!(sv.curr_ok && sv.full_ok && sv.warm_ok && sv.pcc_bypass && sv.vphy_warm_act);
    assert!(sv.txbuff_ok && sv.init_orig == 50 && sv.init_sent);

    let ws = parse_warm_stat("1 1 1 440 1 0 0 0 20 2 1 495 510 0 0").expect("15-col warm_stat");
    assert_eq!(ws.skipped, 1);
    assert_eq!(ws.captured_target_temp(Some(15)), Some(Temp01C(495)));
    assert_eq!(ws.captured_over_high_temp(Some(15)), Some(Temp01C(510)));

    let recon_no_canary = run_recon(&env);
    assert!(!recon_no_canary.contains("svooc_canary="));
    fs::write(env.opluschargeboost_param_dir.join("svooc_canary"), "1\n").unwrap();
    let recon_canary = run_recon(&env);
    assert!(recon_canary.contains("svooc_canary=1\n"), "{}", recon_canary);

    let _ = fs::remove_dir_all(base);
}

fn setup_generic_ps_tree(ps_root: &std::path::Path) -> PathBuf {
    let batt = ps_root.join("battery");
    let usb = ps_root.join("usb");
    fs::create_dir_all(&batt).unwrap();
    fs::create_dir_all(&usb).unwrap();
    fs::write(batt.join("type"), "Battery\n").unwrap();
    fs::write(batt.join("voltage_now"), "4250000\n").unwrap();
    fs::write(batt.join("capacity"), "50\n").unwrap();
    fs::write(batt.join("temp"), "320\n").unwrap();
    fs::write(batt.join("status"), "Charging\n").unwrap();
    fs::write(batt.join("current_now"), "3000000\n").unwrap();
    fs::write(batt.join("voltage_max_design"), "4500000\n").unwrap();
    fs::write(usb.join("type"), "USB\n").unwrap();
    fs::write(usb.join("online"), "1\n").unwrap();
    fs::write(usb.join("voltage_now"), "9000000\n").unwrap();
    fs::write(usb.join("current_max"), "2000000\n").unwrap();
    fs::write(usb.join("usb_type"), "DCP\n").unwrap();
    batt
}

fn write_test_fake_ko(path: &std::path::Path, vermagic: &str) {
    let mod_off = 64usize;
    let modinfo = format!("vermagic={}\0name=opluschargeboost\0\0", vermagic);
    let modinfo = modinfo.as_bytes();
    let shstr = b"\0.modinfo\0.mod\0.shstrtab\0";
    let shstr_off = mod_off + modinfo.len();
    let shoff = (shstr_off + shstr.len() + 7) & !7;
    let mut data = vec![0u8; shoff + 3 * 64];
    data[0..4].copy_from_slice(b"\x7fELF");
    data[4] = 2;
    data[5] = 1;
    data[0x28..0x30].copy_from_slice(&(shoff as u64).to_le_bytes());
    data[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
    data[0x3c..0x3e].copy_from_slice(&3u16.to_le_bytes());
    data[0x3e..0x40].copy_from_slice(&2u16.to_le_bytes());
    data[mod_off..mod_off + modinfo.len()].copy_from_slice(modinfo);
    data[shstr_off..shstr_off + shstr.len()].copy_from_slice(shstr);
    let mut sec = |idx: usize, name: u32, ty: u32, off: usize, size: usize| {
        let h = shoff + idx * 64;
        data[h..h + 4].copy_from_slice(&name.to_le_bytes());
        data[h + 4..h + 8].copy_from_slice(&ty.to_le_bytes());
        data[h + 0x18..h + 0x20].copy_from_slice(&(off as u64).to_le_bytes());
        data[h + 0x20..h + 0x28].copy_from_slice(&(size as u64).to_le_bytes());
        data[h + 0x30..h + 0x38].copy_from_slice(&1u64.to_le_bytes());
    };
    sec(1, 1, 1, mod_off, modinfo.len());
    sec(2, 10, 3, shstr_off, shstr.len());
    fs::write(path, data).unwrap();
}

#[test]
fn test_generic_cap_config_parse_validate_sanitize_persist_emit() {
    let (base, env) = make_temp_env("gen_cfg");
    let pol = DevicePolicy::resolve(&env, 0);
    let def = Config::default_for(&pol);
    assert_eq!(def.generic_cap_ma, 0);
    assert!(def.validate_for(&pol).is_ok());
    assert!(def.emit_cfg_kv().contains("CFG_GENERIC_CAP_MA=0\n"));
    let tmpl = render_default_conf_for_policy(&pol);
    assert!(tmpl.contains("# GENERIC_CAP_MA=0"), "{}", tmpl);

    for good in [0, 300, 4500, 20000] {
        let txt = format!("GENERIC_CAP_MA={}\n", good);
        let c = Config::parse_str_for(&txt, &pol);
        assert_eq!(c.generic_cap_ma, good);
        assert!(c.validate_for(&pol).is_ok(), "{}", good);
    }
    for bad in [1, 100, 299, 20001, 50000] {
        let mut c = def.clone();
        c.generic_cap_ma = bad;
        let e = c.validate_for(&pol).unwrap_err();
        assert_eq!(e.code, "invalid_value");
        assert_eq!(e.detail, "GENERIC_CAP_MA");
        c.sanitize_for(&pol);
        assert_eq!(c.generic_cap_ma, 0, "sanitize {}", bad);
    }

    let mut c = def.clone();
    assert!(c.set_var("GENERIC_CAP_MA", "6000").is_ok());
    assert_eq!(c.generic_cap_ma, 6000);
    let err = c.set_var("GENERIC_CAP_MA", "abc").unwrap_err();
    assert_eq!(err.code, "invalid_value");

    // Persist through conf_update_keys + reload and emit.
    assert!(conf_update_keys(&env, &["GENERIC_CAP_MA=3800".to_string()], false));
    let (reloaded, _) = load_config_and_policy(&env);
    assert_eq!(reloaded.generic_cap_ma, 3800);
    assert!(reloaded.emit_cfg_kv().contains("CFG_GENERIC_CAP_MA=3800\n"));
    let raw = fs::read_to_string(&env.conf_path).unwrap();
    assert!(raw.contains("GENERIC_CAP_MA=3800\n"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_generic_discovery_telemetry_units_and_route_preflight() {
    use crate::device::{platform_preflight, PlatformRoute};
    use crate::generic::{
        discover_generic, generic_sysfs_available, read_generic_telemetry,
    };

    // Non-Oplus fixture: voter nodes absent, non-A17 KMI, standard power_supply present.
    let (base, env) = make_temp_env("gen_disc");
    let ps_root = base.join("ps_main");
    let batt = setup_generic_ps_tree(&ps_root);
    let mut env = env;
    env.ps_batt_dir = ps_root.join("nonexistent_batt_name");
    fs::remove_dir_all(&env.vot_dir).unwrap();

    // Sibling `battery` dir discovered via parent scan with type=Battery.
    assert_eq!(batt, ps_root.join("battery"));
    assert!(generic_sysfs_available(&env));
    assert_eq!(platform_preflight(&env), Ok(PlatformRoute::GenericSysfs));

    // Read-only when no writable current-limit node exists.
    let ro_caps = discover_generic(&env).unwrap();
    assert_eq!(ro_caps.batt_dir, batt);
    assert!(ro_caps.cap_node.is_none());
    assert_eq!(ro_caps.cell_series, 1);

    // Telemetry: uV->mV, uA->mA negative while Charging, temp tenths, charge_type DCP->4.
    let t = read_generic_telemetry(&env);
    assert!(t.valid);
    assert_eq!(t.vbat_mv, 4250);
    assert_eq!(t.ibat_ma_raw, -3000);
    assert_eq!(t.ui_soc, 50);
    assert_eq!(t.batt_soc, 50);
    assert_eq!(t.batt_temp01, 320);
    assert_eq!(t.shell_temp01, 320);
    assert_eq!(t.wired_online, 1);
    assert_eq!(t.charge_type, 4);
    assert_eq!(t.vbus_mv, 9000);
    assert_eq!(t.adp_power_mw, 18000);

    // Discharging flips sign to positive; milli-C temp and charge_now/charge_full SOC work.
    fs::write(batt.join("status"), "Discharging\n").unwrap();
    fs::write(batt.join("current_now"), "1500000\n").unwrap();
    fs::write(batt.join("temp"), "28900\n").unwrap();
    fs::write(batt.join("online"), "0\n").unwrap();
    fs::remove_file(batt.join("capacity")).unwrap();
    fs::write(batt.join("charge_now"), "4000000\n").unwrap();
    fs::write(batt.join("charge_full"), "8000000\n").unwrap();
    let usb_dir = batt.parent().unwrap().join("usb");
    fs::write(usb_dir.join("online"), "0\n").unwrap();
    fs::write(usb_dir.join("usb_type"), "PD_PPS\n").unwrap();
    let t2 = read_generic_telemetry(&env);
    assert_eq!(t2.ibat_ma_raw, 1500);
    assert_eq!(t2.batt_temp01, 289);
    assert_eq!(t2.ui_soc, 50);
    assert_eq!(t2.batt_soc, 50);
    assert_eq!(t2.wired_online, 0);
    assert_eq!(t2.charge_type, 6);

    // Restore charging for charge_type mappings.
    fs::write(batt.join("status"), "Charging\n").unwrap();
    fs::write(batt.join("capacity"), "60\n").unwrap();
    fs::write(usb_dir.join("online"), "1\n").unwrap();
    for (usb_ty, want) in [("SVOOC", 14), ("UFCS", 15), ("SDP", 1)] {
        fs::write(usb_dir.join("usb_type"), format!("{}\n", usb_ty)).unwrap();
        assert_eq!(read_generic_telemetry(&env).charge_type, want, "{}", usb_ty);
    }
    fs::write(usb_dir.join("usb_type"), "DCP\n").unwrap();

    // Whitelist fixed order: constant_charge_current_max > input_current_limit > ... > current_max.
    use std::os::unix::fs::PermissionsExt;
    fs::write(batt.join("current_max"), "7000\n").unwrap();
    fs::write(batt.join("input_current_limit"), "5000000\n").unwrap();
    let c1 = discover_generic(&env).unwrap().cap_node.unwrap();
    assert_eq!(c1.path, batt.join("input_current_limit"));
    assert!(c1.microamp);
    assert_eq!(c1.stock_raw, 5_000_000);
    assert_eq!(c1.stock_ma, 5000);
    assert_eq!(c1.ma_to_raw(3000), 3_000_000);
    assert_eq!(c1.raw_to_ma(5_000_000), 5000);

    // mA unit heuristic when raw <= 100_000, skipped when higher-priority node is 0444.
    fs::write(batt.join("constant_charge_current_max"), "6000\n").unwrap();
    fs::set_permissions(
        batt.join("constant_charge_current_max"),
        fs::Permissions::from_mode(0o444),
    ).unwrap();
    fs::remove_file(batt.join("input_current_limit")).unwrap();
    fs::write(batt.join("charge_control_limit"), "4000\n").unwrap();
    let c2 = discover_generic(&env).unwrap().cap_node.unwrap();
    assert_eq!(c2.path, batt.join("charge_control_limit"));
    assert!(!c2.microamp);
    assert_eq!(c2.ma_to_raw(1500), 1500);
    assert_eq!(c2.raw_to_ma(4000), 4000);

    // Invalid battery dir (type != Battery) fails preflight closed when voter absent.
    fs::write(batt.join("type"), "Mains\n").unwrap();
    assert!(!generic_sysfs_available(&env));
    assert!(platform_preflight(&env).is_err());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_decide_generic_cap_safety_boundaries() {
    use crate::generic::{decide_generic_cap, GenericGateInput};
    let base = GenericGateInput {
        cap_ma: 3000,
        wired_online: true,
        high_temp_hold: false,
        batt_temp01: 320,
        vbat_mv: 4200,
        cell_series: 1,
        soc: 50,
        target_raw: 3_000_000,
        stock_raw: 5_000_000,
    };
    assert_eq!(decide_generic_cap(&base), Some(3_000_000));

    let mut t = base;
    t.batt_temp01 = 429;
    assert_eq!(decide_generic_cap(&t), Some(3_000_000), "42.9C allowed");
    t.batt_temp01 = 430;
    assert_eq!(decide_generic_cap(&t), None, "43.0C blocked");
    t.batt_temp01 = 150;
    assert!(decide_generic_cap(&t).is_some());
    t.batt_temp01 = 149;
    assert!(decide_generic_cap(&t).is_none());

    assert!(decide_generic_cap(&GenericGateInput { high_temp_hold: true, ..base }).is_none());
    assert!(decide_generic_cap(&GenericGateInput { wired_online: false, ..base }).is_none());
    assert!(decide_generic_cap(&GenericGateInput { cap_ma: 0, ..base }).is_none());

    assert!(decide_generic_cap(&GenericGateInput { soc: 95, ..base }).is_some());
    assert!(decide_generic_cap(&GenericGateInput { soc: 96, ..base }).is_none());

    // Per-cell voltage <= 4500 mV (scaled by cell_series).
    assert!(decide_generic_cap(&GenericGateInput { vbat_mv: 4500, cell_series: 1, ..base }).is_some());
    assert!(decide_generic_cap(&GenericGateInput { vbat_mv: 4501, cell_series: 1, ..base }).is_none());
    assert!(decide_generic_cap(&GenericGateInput { vbat_mv: 9000, cell_series: 2, ..base }).is_some());
    assert!(decide_generic_cap(&GenericGateInput { vbat_mv: 9002, cell_series: 2, ..base }).is_none());

    // NEVER raise current: target >= stock rejected.
    assert!(decide_generic_cap(&GenericGateInput { target_raw: 5_000_000, ..base }).is_none());
    assert!(decide_generic_cap(&GenericGateInput { target_raw: 6_000_000, ..base }).is_none());
    assert!(decide_generic_cap(&GenericGateInput { target_raw: 0, ..base }).is_none());
}

#[test]
fn test_generic_apply_and_restore_stock_only_saved_path() {
    use crate::generic::{
        apply_generic_cap_step, discover_generic, effective_stock_raw, restore_generic_cap,
        GenericGateInput,
    };
    let (base, env) = make_temp_env("gen_restore");
    let batt = setup_generic_ps_tree(&base.join("ps_restore"));
    let mut env = env;
    env.ps_batt_dir = batt.clone();
    fs::remove_dir_all(&env.vot_dir).unwrap();
    let node_path = batt.join("input_current_limit");
    fs::write(&node_path, "5000000\n").unwrap();
    let decoy = batt.join("fast_charge_current");
    fs::write(&decoy, "8000000\n").unwrap();

    let caps = discover_generic(&env).unwrap();
    let input = GenericGateInput {
        cap_ma: 2000,
        wired_online: true,
        high_temp_hold: false,
        batt_temp01: 300,
        vbat_mv: 4200,
        cell_series: 1,
        soc: 40,
        target_raw: caps.cap_node.as_ref().unwrap().ma_to_raw(2000),
        stock_raw: caps.cap_node.as_ref().unwrap().stock_raw,
    };
    assert_eq!(apply_generic_cap_step(&env, &caps, &input), 2000);
    assert_eq!(fs::read_to_string(&node_path).unwrap().trim(), "2000000");
    assert!(env.log_dir.join(".generic_cap_orig").is_file());
    assert_eq!(effective_stock_raw(&env, &node_path), Some(5_000_000));

    // Idempotent re-tick while already capped (live raw == target, orig stays 5000000).
    let caps2 = discover_generic(&env).unwrap();
    assert_eq!(apply_generic_cap_step(&env, &caps2, &input), 2000);
    assert_eq!(fs::read_to_string(&node_path).unwrap().trim(), "2000000");
    assert_eq!(effective_stock_raw(&env, &node_path), Some(5_000_000));

    // Restore on unplug restores ONLY orig raw on the saved path.
    let unplug = GenericGateInput { wired_online: false, target_raw: 2_000_000, stock_raw: 5_000_000, ..input };
    assert_eq!(apply_generic_cap_step(&env, &caps2, &unplug), 0);
    assert_eq!(fs::read_to_string(&node_path).unwrap().trim(), "5000000");
    assert_eq!(fs::read_to_string(&decoy).unwrap().trim(), "8000000");

    // Re-apply and verify dry_run never writes + explicit restore_generic_cap + stop_and_clear.
    assert_eq!(apply_generic_cap_step(&env, &caps2, &input), 2000);
    assert!(restore_generic_cap(&env));
    assert_eq!(fs::read_to_string(&node_path).unwrap().trim(), "5000000");

    assert_eq!(apply_generic_cap_step(&env, &caps2, &input), 2000);
    let mut dry = env.clone();
    dry.dry_run = true;
    assert!(restore_generic_cap(&dry));
    assert_eq!(fs::read_to_string(&node_path).unwrap().trim(), "2000000", "dry_run must not write");
    assert_eq!(apply_generic_cap_step(&dry, &caps2, &GenericGateInput { target_raw: 1_500_000, ..input }), 1500);
    assert_eq!(fs::read_to_string(&node_path).unwrap().trim(), "2000000", "dry_run apply no write");

    let out = crate::webui::cmd_stop_and_clear(&env);
    assert!(out.contains("RESULT=ok"), "{}", out);
    assert_eq!(fs::read_to_string(&node_path).unwrap().trim(), "5000000");
    assert_eq!(fs::read_to_string(&decoy).unwrap().trim(), "8000000");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_generic_webui_conf_reset_and_status_telemetry_phase() {
    use crate::generic::{
        apply_generic_cap_step, discover_generic, GenericGateInput,
    };
    use crate::sys::ModulePids;

    let (base, env) = make_temp_env("gen_webui");
    let batt = setup_generic_ps_tree(&base.join("ps_webui"));
    let mut env = env;
    env.ps_batt_dir = batt.clone();
    fs::remove_dir_all(&env.vot_dir).unwrap();

    // Sentinel hook/voter-adjacent params that must survive generic set_conf/reset_conf.
    fs::write(env.opluschargeboost_param_dir.join("full_hook"), "Y\n").unwrap();
    fs::write(env.opluschargeboost_param_dir.join("ladder_hook"), "2\n").unwrap();
    fs::write(env.opluschargeboost_param_dir.join("svooc_init_cap_ma"), "777\n").unwrap();

    let (rc, out) = dispatch_webui(&env, &["set_conf".into(), "GENERIC_CAP_MA=2000".into()]);
    assert_eq!(rc, 0, "{}", out);
    assert!(out.contains("RESULT=ok\nCODE=ok\nREPLUG_REQUIRED=0\n"), "{}", out);
    assert_eq!(fs::read_to_string(env.opluschargeboost_param_dir.join("full_hook")).unwrap().trim(), "Y");
    assert_eq!(fs::read_to_string(env.opluschargeboost_param_dir.join("svooc_init_cap_ma")).unwrap().trim(), "777");

    // Invalid GENERIC_CAP_MA rejected by WebUI set_conf.
    let (rc_bad, out_bad) = dispatch_webui(&env, &["set_conf".into(), "GENERIC_CAP_MA=100".into()]);
    assert_eq!(rc_bad, 1);
    assert!(out_bad.contains("CODE=invalid_value"), "{}", out_bad);

    // Simulate svc_pid via status_snapshot and verify generic status keys & telemetry.
    let svc_pids = ModulePids { svc_pid: 43210, ctl_pid: 0, wait_pid: 0 };
    let st0 = crate::webui::status_snapshot(&env, svc_pids.clone());
    assert!(st0.contains("PLATFORM_ROUTE=generic-sysfs\n"), "{}", st0);
    assert!(st0.contains("CTL_PHASE=generic_readonly\n"), "{}", st0);
    assert!(st0.contains("GENERIC_MODE=readonly\n"), "{}", st0);
    assert!(st0.contains("GENERIC_NODE=\n"), "{}", st0);

    // Populate cap node and apply cap for generic_cap phase.
    let cap_path = batt.join("input_current_limit");
    fs::write(&cap_path, "5000000\n").unwrap();
    let caps = discover_generic(&env).unwrap();
    let input = GenericGateInput {
        cap_ma: 2000,
        wired_online: true,
        high_temp_hold: false,
        batt_temp01: 320,
        vbat_mv: 4250,
        cell_series: 1,
        soc: 50,
        target_raw: 2_000_000,
        stock_raw: 5_000_000,
    };
    assert_eq!(apply_generic_cap_step(&env, &caps, &input), 2000);
    let st1 = crate::webui::status_snapshot(&env, svc_pids.clone());
    assert!(st1.contains("CTL_PHASE=generic_cap\n"), "{}", st1);
    assert!(st1.contains("HT_HOLD=0\n"), "{}", st1);
    assert!(st1.contains(&format!("GENERIC_NODE={}\n", cap_path.display())), "{}", st1);
    assert!(st1.contains("GENERIC_STOCK_MA=5000\n"), "{}", st1);
    assert!(st1.contains("GENERIC_MAX_MA=2000\n"), "{}", st1);
    assert!(st1.contains("GENERIC_APPLIED_MA=2000\n"), "{}", st1);
    assert!(st1.contains("VBAT_MV=4250\n"), "{}", st1);
    assert!(st1.contains("IBAT_MA=-3000\n"), "{}", st1);
    assert!(st1.contains("UI_SOC=50\n"), "{}", st1);
    assert!(st1.contains("BATT_SOC=50\n"), "{}", st1);
    assert!(st1.contains("BATT_TEMP=320\n"), "{}", st1);
    assert!(st1.contains("SHELL_TEMP=320\n"), "{}", st1);
    assert!(st1.contains("WIRED_ONLINE=1\n"), "{}", st1);
    assert!(st1.contains("CHARGE_TYPE=4\n"), "{}", st1);
    assert!(st1.contains("VBUS_MV=9000\n"), "{}", st1);
    assert!(st1.contains("ADAPTER_POWER=18000\n"), "{}", st1);

    // High temperature drives generic_hold + HT_HOLD=1.
    fs::write(batt.join("temp"), "51500\n").unwrap();
    let st_hot = crate::webui::status_snapshot(&env, svc_pids.clone());
    assert!(st_hot.contains("HT_HOLD=1\n"), "{}", st_hot);
    assert!(st_hot.contains("CTL_PHASE=generic_hold\n"), "{}", st_hot);
    fs::write(batt.join("temp"), "320\n").unwrap();

    // svc_pid == 0 -> stopped.
    let st_stopped = crate::webui::status_snapshot(&env, ModulePids::default());
    assert!(st_stopped.contains("CTL_PHASE=stopped\n"), "{}", st_stopped);

    // reset_conf clears GENERIC_CAP_MA without touching hooks.
    let (rc_reset, out_reset) = dispatch_webui(&env, &["reset_conf".into()]);
    assert_eq!(rc_reset, 0, "{}", out_reset);
    assert!(out_reset.contains("REPLUG_REQUIRED=0"), "{}", out_reset);
    let (cfg_after, _) = load_config_and_policy(&env);
    assert_eq!(cfg_after.generic_cap_ma, 0);
    assert_eq!(fs::read_to_string(env.opluschargeboost_param_dir.join("full_hook")).unwrap().trim(), "Y");
    assert_eq!(fs::read_to_string(env.opluschargeboost_param_dir.join("svooc_init_cap_ma")).unwrap().trim(), "777");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_session_csv_logger_state_and_active_csv() {
    use crate::session_log::{SessionCsvLogger, SessionSample, SESSION_CSV_HEADER};
    use crate::sys::ModulePids;
    use crate::units::CellSeries;

    // 1. Header/init/data/state contract + old CSV prune/compress policy.
    let (base, env) = make_temp_env("sess_csv_unit");
    let tiny_old = env.log_dir.join("opluschargeboost-run-100000001.csv");
    fs::write(&tiny_old, format!("{}1,init,,,,,,,start series=2S\n", SESSION_CSV_HEADER)).unwrap();
    let big_old = env.log_dir.join("opluschargeboost-run-100000002.csv");
    fs::write(&big_old, format!("{}a\nb\nc\n", SESSION_CSV_HEADER)).unwrap();

    let mut logger = SessionCsvLogger::new(&env, CellSeries::S2);
    assert!(!tiny_old.exists(), "2-line old CSV removed");
    assert!(!big_old.exists(), "old CSV renamed to .gz");
    assert!(env.log_dir.join("opluschargeboost-run-100000002.csv.gz").is_file());

    let sample = SessionSample {
        soc: 55,
        vbat_mv: 4250,
        ibat_ma: -2800,
        temp01: 315,
        vbus_mv: 9000,
        chgtype: 14,
        target_ma: 3000,
        note: "a17_direct",
        phase: "engaged",
        engaged: true,
        cv_only: false,
        ceiling_ma: 3000,
        thermal_pred: 0,
        timer_count: 0,
        drop_count: 0,
        proto_replug_mask: 0,
    };
    logger.record(&sample);
    let csv_name = logger.csv_path().file_name().unwrap().to_str().unwrap().to_string();
    assert!(crate::webui::validate_csv_name(&csv_name));

    let txt = fs::read_to_string(logger.csv_path()).unwrap();
    let lines: Vec<&str> = txt.lines().collect();
    assert_eq!(lines[0], SESSION_CSV_HEADER.trim_end());
    assert!(lines[1].ends_with(",init,,,,,,,start series=2S"), "{}", lines[1]);
    assert!(lines[2].ends_with(",55,4250,-2800,315,9000,14,3000,a17_direct"), "{}", lines[2]);

    let st_txt = fs::read_to_string(env.state_file()).unwrap();
    assert!(st_txt.contains("PHASE=engaged\n"), "{}", st_txt);
    assert!(st_txt.contains("ENGAGED=1\n"), "{}", st_txt);
    assert!(st_txt.contains("TARGET_MA=3000\n"), "{}", st_txt);
    assert!(st_txt.contains(&format!("CSV_FILE={}\n", csv_name)), "{}", st_txt);

    logger.finish(None);
    assert!(!env.state_file().exists(), "finish removes state file");

    // 2. ACTIVE_CSV + state keys exposed via cmd_status logic on A17 and Generic with svc_pid simulated.
    let pids = ModulePids { svc_pid: 54321, ctl_pid: 0, wait_pid: 0 };
    // Generic route ACTIVE_CSV.
    let (gbase, mut genv) = make_temp_env("sess_active_gen");
    let gbatt = setup_generic_ps_tree(&gbase.join("ps_sg"));
    genv.ps_batt_dir = gbatt;
    fs::remove_dir_all(&genv.vot_dir).unwrap();
    {
        let mut gl = SessionCsvLogger::new(&genv, CellSeries::S1);
        gl.record(&SessionSample { target_ma: 2500, note: "generic_cap", ..sample });
        let st = crate::webui::status_snapshot(&genv, pids.clone());
        assert!(st.contains(&format!("ACTIVE_CSV={}\n", gl.csv_path().file_name().unwrap().to_str().unwrap())), "{}", st);
        assert!(st.contains("LAST_TARGET_MA=2500\n"), "{}", st);
    }
    assert!(!genv.state_file().exists(), "Drop cleans up owned state file");
    let _ = fs::remove_dir_all(&gbase);

    // A17 route ACTIVE_CSV with exact-KMI fake module.
    let (abase, aenv) = make_temp_env("sess_active_a17");
    fs::write(&aenv.osrelease_file, "5.15.197-android13-8-o-01222-g2edadc49749d\n").unwrap();
    let ko_dir = aenv.mod_dir.join("bin/ko");
    fs::create_dir_all(&ko_dir).unwrap();
    write_test_fake_ko(
        &ko_dir.join("5.15-android13-8-4k.ko"),
        "5.15.180 SMP preempt mod_unload modversions aarch64",
    );
    fs::remove_dir_all(&aenv.vot_dir).unwrap();
    {
        let mut al = SessionCsvLogger::new(&aenv, CellSeries::S2);
        al.record(&sample);
        let st = crate::webui::status_snapshot(&aenv, pids);
        assert!(st.contains("PLATFORM_ROUTE=a17-svooc-cap-only\n"), "{}", st);
        assert!(st.contains(&format!("ACTIVE_CSV={}\n", al.csv_path().file_name().unwrap().to_str().unwrap())), "{}", st);
        assert!(st.contains("TARGET_MA") || st.contains("LAST_TARGET_MA=3000\n"), "{}", st);
    }
    assert!(!aenv.state_file().exists());
    let _ = fs::remove_dir_all(&abase);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_session_csv_rows_parse_via_cmd_csv_read() {
    use crate::session_log::{SessionCsvLogger, SessionSample};
    use crate::units::CellSeries;
    use crate::webui::{cmd_csv_read, is_plain_sample_note};

    for note in ["a17_direct", "a17_hold", "a17_wait", "generic_cap", "generic_readonly", "generic_hold", "generic"] {
        assert!(is_plain_sample_note(note), "{} must be plain sample note", note);
    }
    assert!(!is_plain_sample_note("FAILSAFE"));
    assert!(!is_plain_sample_note("DONE_FULL"));

    let (base, env) = make_temp_env("sess_csv_read");
    let mut logger = SessionCsvLogger::new(&env, CellSeries::S1);
    for (i, note) in ["a17_direct", "a17_hold", "a17_wait", "generic_cap", "generic_readonly", "generic_hold"].iter().enumerate() {
        logger.record(&SessionSample {
            soc: 40 + i as i64,
            vbat_mv: 4300,
            ibat_ma: -2500,
            temp01: 300,
            vbus_mv: 10000,
            chgtype: if note.starts_with("a17") { 5 } else { 14 },
            target_ma: 3000,
            note,
            phase: "engaged",
            engaged: true,
            cv_only: false,
            ceiling_ma: 3000,
            thermal_pred: 0,
            timer_count: 0,
            drop_count: 0,
            proto_replug_mask: 0,
        });
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let csv_name = logger.csv_path().file_name().unwrap().to_str().unwrap().to_string();
    let (rc, out) = cmd_csv_read(&env, &csv_name);
    assert_eq!(rc, 0, "{}", out);
    assert!(out.contains("RESULT=ok\n"), "{}", out);
    assert!(out.contains("ROWS=6\n"), "{}", out);
    assert!(out.contains("BAD_ROWS=0\n"), "{}", out);
    assert!(out.contains("CELL_SERIES=1\n"), "init series=1S parsed: {}", out);
    logger.finish(None);

    // >160 alternating routine notes must not be downsampled as event markers.
    let dense_name = "opluschargeboost-run-1777777777.csv";
    let mut body = String::from("epoch,soc,vbat_mv,ibat_ma,temp01,vbus_mv,chgtype,target_ma,note\n1700000000.0,init,,,,,,,start series=2S\n");
    for i in 0..220u64 {
        let note = if i == 150 { "DONE_FULL" } else if i % 2 == 0 { "a17_direct" } else { "generic_cap" };
        body.push_str(&format!("{}.{:09},50,4300,-2000,300,9000,14,3000,{}\n", 1700000010 + i, 0, note));
    }
    fs::write(env.log_dir.join(dense_name), body).unwrap();
    let (rc2, out2) = cmd_csv_read(&env, dense_name);
    assert_eq!(rc2, 0, "{}", out2);
    assert!(out2.contains("ROWS=220\n"), "{}", out2);
    assert!(out2.contains("BAD_ROWS=0\n"), "{}", out2);
    let emitted = out2.split("---BEGIN---\n").nth(1).unwrap_or("");
    assert!(emitted.lines().count() <= 160, "downsampled to <=160 rows: got {}", emitted.lines().count());
    assert!(emitted.contains("DONE_FULL"), "real event marker kept");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_session_logger_self_heals_and_never_deletes_active_csv_on_a17() {
    use crate::session_log::{SessionCsvLogger, SessionSample};
    use crate::sys::ModulePids;

    let (base, env) = make_temp_env("a17_csv_guard");
    let osrel = "5.15.197-android13-8-o-01222-g2edadc49749d";
    fs::write(&env.osrelease_file, format!("{}\n", osrel)).unwrap();
    let ko_dir = env.mod_dir.join("bin/ko");
    fs::create_dir_all(&ko_dir).unwrap();
    // Build a valid minimal vermagic-bearing ELF64 so platform_preflight selects A17.
    let ko_path = ko_dir.join("5.15-android13-8-4k.ko");
    write_fake_ko(&ko_path, "5.15.180 SMP preempt mod_unload modversions aarch64");
    fs::remove_dir_all(&env.vot_dir).unwrap();
    assert!(matches!(
        crate::device::platform_preflight(&env),
        Ok(crate::device::PlatformRoute::A17DirectSvoocCap { .. })
    ));

    // Write an older tiny 1-data-row session (mtime older than 30s) that prune SHOULD delete.
    let old_path = env.log_dir.join("opluschargeboost-run-1700000000.csv");
    fs::write(&old_path, "epoch,soc,vbat_mv,ibat_ma,temp01,vbus_mv,chgtype,target_ma,note\n1700000000.1,50,4100,1000,330,9000,14,5000,a17_direct\n").unwrap();
    // Make mtime old via touch-like shell command not needed: test protects active even if 1 row!
    let mut logger = SessionCsvLogger::new(&env, crate::units::CellSeries::S1);
    let sample = SessionSample {
        soc: 40, vbat_mv: 3800, ibat_ma: -2500, temp01: 330, vbus_mv: 8800, chgtype: 14,
        target_ma: 5000, note: "a17_direct", phase: "engaged", engaged: true, cv_only: false,
        ceiling_ma: 5000, thermal_pred: 0, timer_count: 0, drop_count: 0, proto_replug_mask: 0,
    };
    logger.record(&sample);
    logger.record(&sample);
    let bn = logger.csv_path().file_name().unwrap().to_str().unwrap().to_string();
    assert!(logger.csv_path().is_file());

    let svc_pids = ModulePids { svc_pid: 424242, ctl_pid: 0, wait_pid: 0 };

    // 1) While A17 service is running (ctl_pid == 0, svc_pid > 0), active CSV is protected:
    let (rc_del, out_del) = crate::webui::cmd_csv_delete_testing(&env, &bn, &crate::webui::resolve_active_csv_of(&env, &svc_pids));
    assert_eq!(rc_del, 1, "active A17 CSV deletion must fail: {}", out_del);
    assert!(out_del.contains("csv_in_use"), "{}", out_del);
    assert!(logger.csv_path().is_file());

    // 2) Even if active CSV currently has just header + init (count_csv_rows <= 1), prune skips it.
    fs::write(logger.csv_path(), crate::session_log::SESSION_CSV_HEADER).unwrap();
    let (rc_pr, out_pr) = crate::webui::cmd_csv_prune_empty_testing(&env, &crate::webui::resolve_active_csv_of(&env, &svc_pids));
    assert_eq!(rc_pr, 0, "{}", out_pr);
    assert!(logger.csv_path().is_file(), "active 1-row CSV must not be pruned: {}", out_pr);

    // 3) Self-healing: simulate external deletion of active CSV on disk; next record recreates it.
    fs::remove_file(logger.csv_path()).unwrap();
    assert!(!logger.csv_path().is_file());
    logger.record(&sample);
    assert!(logger.csv_path().is_file(), "logger must recreate deleted CSV file on disk");
    let content = fs::read_to_string(logger.csv_path()).unwrap();
    assert!(content.starts_with("epoch,soc,vbat_mv"), "recreated CSV must contain header: {}", content);
    assert!(content.contains("start series=1S"), "recreated CSV must contain init row: {}", content);
    assert!(content.contains(",-2500,"), "new sample must be appended: {}", content);

    // 4) status ACTIVE_CSV reflects real file
    let st = crate::webui::status_snapshot(&env, svc_pids);
    assert!(st.contains(&format!("ACTIVE_CSV={}\n", bn)), "{}", st);

    logger.finish(None);
    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_kmi_keys_5_10_and_5_15_android14_parsing_and_routing() {
    use crate::device::KoSelection;

    // KMI key parsing: OKI 5.10 is android12-9; OKI Android 14 5.15 is still android13-8.
    assert_eq!(
        crate::device::parse_kmi_key("5.10.168-android12-9-gabcdef123456-4k").as_deref(),
        Some("5.10-android12-9-4k")
    );
    assert_eq!(
        crate::device::parse_kmi_key("5.10.236-android12-9-o-gabcdef123456").as_deref(),
        Some("5.10-android12-9-4k")
    );
    assert_eq!(
        crate::device::parse_kmi_key("5.15.104-android13-8-g12345678-4k").as_deref(),
        Some("5.15-android13-8-4k")
    );
    assert_eq!(
        crate::device::parse_kmi_key("5.15.120-android14-4-g12345678-4k").as_deref(),
        Some("5.15-android14-4-4k")
    );

    // Neither 5.10 nor 5.15 may ever fall back to a legacy unversioned bin/opluschargeboost.ko.
    let (base, env) = make_temp_env("oki_kmi_route");
    fs::create_dir_all(env.mod_dir.join("bin/ko")).unwrap();
    write_fake_ko(
        &env.mod_dir.join("bin/opluschargeboost.ko"),
        "5.10.168 SMP preempt mod_unload modversions aarch64",
    );
    for osrel in [
        "5.10.168-android12-9-gabcdef123456-4k",
        "5.15.104-android13-8-g12345678-4k",
    ] {
        assert!(
            matches!(
                select_ko_for_kernel(&env.mod_dir, osrel),
                KoSelection::NoneAvailable { .. }
            ),
            "legacy ko must not be selected for {osrel}"
        );
    }

    // When exact 5.10 KMI module is placed in bin/ko, select_ko_for_kernel matches it by KMI key.
    let kmi510 = env.mod_dir.join("bin/ko/5.10-android12-9-4k.ko");
    write_fake_ko(
        &kmi510,
        "5.10.236 SMP preempt mod_unload modversions aarch64",
    );
    match select_ko_for_kernel(&env.mod_dir, "5.10.168-android12-9-gabcdef123456-4k") {
        KoSelection::MatchedKmi { path, kmi } => {
            assert_eq!(path, kmi510);
            assert_eq!(kmi, "5.10-android12-9-4k");
        }
        other => panic!("expected exact 5.10 KMI match, got {other:?}"),
    }

    // OKI Android 14 5.15 kernel reuses the production 5.15-android13-8-4k.ko module.
    write_fake_ko(
        &env.mod_dir.join("bin/ko/5.15-android13-8-4k.ko"),
        "5.15.180 SMP preempt mod_unload modversions aarch64",
    );
    fs::write(&env.osrelease_file, "5.15.104-android13-8-o-01222-gabcdef123456\n").unwrap();
    let a17c = crate::device::a17_direct_candidate(&env);
    assert_eq!(
        a17c,
        Some(env.mod_dir.join("bin/ko/5.15-android13-8-4k.ko")),
        "osrel content={:?} kmi={:?} vermagic={:?}",
        fs::read_to_string(&env.osrelease_file),
        crate::device::parse_kmi_key("5.15.104-android13-8-o-01222-gabcdef123456"),
        crate::device::read_ko_vermagic(&env.mod_dir.join("bin/ko/5.15-android13-8-4k.ko")),
    );

    // 5.10 kernel must NEVER enter the 5.15 A17 direct-hook route.
    fs::write(&env.osrelease_file, "5.10.168-android12-9-o-gabcdef123456\n").unwrap();
    assert_eq!(crate::device::a17_direct_candidate(&env), None);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_sub_batt_temp_parser_and_dual_cell_status_gate() {
    use crate::sys::{parse_oplus_chg_sub_temp, read_sub_batt_temp};

    // Parse sub_temperature from OPLUS /dev/oplus_chg read; reject invalid sentinels.
    assert_eq!(
        parse_oplus_chg_sub_temp("sub_current=120\nsub_voltage=3900\nsub_soc=61\nsub_temperature=336\n"),
        Some(336)
    );
    assert_eq!(parse_oplus_chg_sub_temp("sub_temperature=-2740\n"), None);
    assert_eq!(parse_oplus_chg_sub_temp("sub_temperature=-400\n"), None);
    assert_eq!(parse_oplus_chg_sub_temp("sub_current=1\n"), None);

    let (base, env) = make_temp_env("sub_batt_temp");
    // Default mock hardware (OP13_HW) is a dual-cell 2S device.
    fs::write(&env.oplus_chg_dev, "sub_current=10\nsub_temperature=337\n").unwrap();
    assert_eq!(read_sub_batt_temp(&env), Some(337));

    let (_rc, st) = dispatch_webui(&env, &["status".into()]);
    assert!(st.contains("CELL_SERIES=2\n"), "{}", st);
    assert!(st.contains("SUB_BATT_TEMP=337\n"), "{}", st);

    // 1S single-cell devices must never expose the sub battery temperature.
    let (rc_set1, out1) = dispatch_webui(&env, &["set_conf".into(), "CELL_SERIES=1".into()]);
    assert_eq!(rc_set1, 0, "{}", out1);
    let (_rc1, st1) = dispatch_webui(&env, &["status".into()]);
    assert!(st1.contains("CELL_SERIES=1\n"), "{}", st1);
    assert!(!st1.contains("SUB_BATT_TEMP="), "1S must not expose SUB_BATT_TEMP: {}", st1);

    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_thermal_rewrite_config_keys_validation_and_emit() {
    let cfg = Config::default();
    assert_eq!(cfg.thermal_rewrite_mode, 1);
    assert_eq!(cfg.thermal_batt_spoof, 30);
    assert_eq!(cfg.thermal_core_spoof, 36);
    assert_eq!(cfg.thermal_noncore_spoof, 40);
    assert_eq!(cfg.thermal_real_stop, 44);
    assert_eq!(cfg.thermal_overlay_enable, 1);
    assert_eq!(cfg.thermal_curve_offset, 120);
    assert_eq!(cfg.screen_fast_charge, 1);
    assert_eq!(cfg.cool_down_unlock, 1);
    assert_eq!(cfg.a17_screen_boost, 1);
    let kv = cfg.emit_cfg_kv();
    assert!(kv.contains("CFG_THERMAL_REWRITE_MODE=1\n"));
    assert!(kv.contains("CFG_SCREEN_FAST_CHARGE=1\n"));
    assert!(kv.contains("CFG_COOL_DOWN_UNLOCK=1\n"));
    assert!(kv.contains("CFG_A17_SCREEN_BOOST=1\n"));

    let mut c = Config::default();
    assert!(c.set_var("THERMAL_REWRITE_MODE", "2").is_ok());
    assert_eq!(c.thermal_rewrite_mode, 2);
    assert!(c.set_var("THERMAL_REWRITE_MODE", "3").is_err());
    assert!(c.set_var("THERMAL_OVERLAY_ENABLE", "0").is_ok());
    assert_eq!(c.thermal_overlay_enable, 0);
    assert!(c.set_var("THERMAL_OVERLAY_ENABLE", "2").is_err());
    assert!(c.set_var("SCREEN_FAST_CHARGE", "0").is_ok());
    assert!(c.set_var("COOL_DOWN_UNLOCK", "0").is_ok());
    assert!(c.set_var("A17_SCREEN_BOOST", "0").is_ok());
    assert_eq!(c.a17_screen_boost, 0);
    assert!(c.set_var("A17_SCREEN_BOOST", "2").is_err());
    assert!(c.set_var("THERMAL_BATT_SPOOF", "50").is_ok());
    assert_eq!(c.validate().unwrap_err().code, "invalid_value");
    c.sanitize();
    assert_eq!(c.thermal_batt_spoof, 30);
    c.thermal_rewrite_mode = 9;
    c.thermal_real_stop = 99;
    c.thermal_curve_offset = 999;
    c.sanitize();
    assert_eq!(c.thermal_rewrite_mode, 1);
    assert_eq!(c.thermal_real_stop, 44);
    assert_eq!(c.thermal_curve_offset, 120);
}

#[test]
fn test_thermal_zone_classification_scope_and_temp_norm() {
    use crate::thermal_guard::zones::{class, hot_load, in_scope, temp_norm, Class};

    assert_eq!(class("battery"), Class::Battery);
    assert_eq!(class("batt_therm"), Class::Battery);
    assert_eq!(class("shell_back"), Class::Shell);
    assert_eq!(class("cpu0"), Class::Core);
    assert_eq!(class("soc_therm"), Class::Core);
    assert_eq!(class("xo-therm"), Class::Board);
    assert_eq!(class("vbat"), Class::Other);
    assert_eq!(class("hw-trip0"), Class::Other);
    assert!(hot_load("pa"));
    assert!(hot_load("wifi_therm"));
    assert!(in_scope("battery", "batt"));
    assert!(!in_scope("battery", "core"));
    assert!(in_scope("cpu0", "core"));
    assert!(!in_scope("xo-therm", "noncore"));
    assert!(!in_scope("xo-therm", "core"));
    assert!(!in_scope("shell_back", "noncore"));
    assert!(!in_scope("vbat", "batt"));

    assert_eq!(temp_norm("37200"), Some(37));
    assert_eq!(temp_norm("372"), Some(37));
    assert_eq!(temp_norm("37"), Some(37));
    assert_eq!(temp_norm("37.5"), Some(37));
    assert_eq!(temp_norm("-5"), None);
    assert_eq!(temp_norm("99999"), Some(99));
    assert_eq!(temp_norm("200000"), None);
}

#[test]
fn test_thermal_overlay_transforms_and_excludes_refresh_rate() {
    use crate::thermal_guard::overlay;

    let ht = "<root><HighTemperatureProtectSwitch>true</HighTemperatureProtectSwitch><isOpen>1</isOpen><foo bar=\"true\"/></root>";
    let out = overlay::transform_text("sys_high_temp_protect_1.xml", ht, 120, true).unwrap();
    assert!(out.contains("<HighTemperatureProtectSwitch>false</HighTemperatureProtectSwitch>"));
    assert!(out.contains("<isOpen>0</isOpen>"));
    assert!(out.contains("bar=\"false\""));

    let cc = "<root><gear_config tempGear=\"5\" enable=\"true\"/></root>";
    let out = overlay::transform_text("sys_thermal_control_config.xml", cc, 120, true).unwrap();
    assert!(out.contains("tempGear=\"99\""));
    assert!(out.contains("enable=\"false\""));

    let lg = "<root>\n<isOpen>1</isOpen>\n<Enable>1</Enable>\n<heat_threshold>500</heat_threshold>\n</root>";
    let out = overlay::transform_text("sys_thermal_config.xml", lg, 120, true).unwrap();
    assert!(out.contains("<isOpen>0</isOpen>"));
    assert!(out.contains("<Enable>0</Enable>"));
    assert!(out.contains("<heat_threshold>530</heat_threshold>"));

    let dj = "{\"range\":\"150,450]\",\"high.capacity.threshold\": 100}";
    let out = overlay::transform_text("devices_config.json", dj, 120, true).unwrap();
    assert!(out.contains("100,500]"));
    assert!(out.contains("\"high.capacity.threshold\": 85"));

    let q = "SkinTemperatureNode: xo-therm\n100001 hok 48000 1200\n";
    let out = overlay::transform_text("QEGA_Config.txt", q, 120, true).unwrap();
    assert!(out.contains("SkinTemperatureNode: battery"));

    let curve = "100,3000,4000\n200,3100,4100\n";
    let out = overlay::transform_text("charging_curve.txt", curve, 120, true).unwrap();
    assert_eq!(out, "220,3000,4000\n320,3100,4100\n");

    // Refresh-rate config must NEVER be rewritten.
    let fps = "<root><fps=\"60\"/></root>";
    assert!(overlay::transform_text("thermallevel_to_fps.xml", fps, 120, true).is_none());

    let (base, env) = make_temp_env("thermal_overlay");
    let cfg_dir = env.thermal_cfg_dirs[0].clone();
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(
        cfg_dir.join("sys_high_temp_protect_x.xml"),
        "<root><HighTemperatureProtectSwitch>true</HighTemperatureProtectSwitch></root>",
    )
    .unwrap();
    fs::write(cfg_dir.join("thermallevel_to_fps.xml"), fps).unwrap();
    fs::write(cfg_dir.join("charging_curve.txt"), curve).unwrap();
    overlay::build_overrides(&env, 120, true);
    let odir = overlay::overrides_dir(&env);
    let mut names: Vec<String> = Vec::new();
    fn walk(d: &std::path::Path, names: &mut Vec<String>) {
        if let Ok(rd) = fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, names);
                } else if let Some(n) = p.file_name().and_then(|x| x.to_str()) {
                    names.push(n.to_string());
                }
            }
        }
    }
    walk(&odir, &mut names);
    assert!(names.contains(&"sys_high_temp_protect_x.xml".to_string()));
    assert!(names.contains(&"charging_curve.txt".to_string()));
    assert!(!names.contains(&"thermallevel_to_fps.xml".to_string()));
    let (_hit, total) = overlay::overlay_state(&env);
    assert_eq!(total, 2);
    overlay::cleanup(&env);
    assert!(!odir.exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_charge_accel_screen_fast_charge_fcc_learn_apply_restore() {
    use crate::charge_assist::{self, ChargeAssistRt};

    let (base, env) = make_temp_env("charge_accel_scr");
    fs::create_dir_all(&env.backlight_dir).unwrap();
    fs::write(env.backlight_dir.join("brightness"), "0\n").unwrap();
    let fcc_dir = env.vot_dir.join("WIRED_FCC");
    fs::create_dir_all(&fcc_dir).unwrap();
    fs::write(fcc_dir.join("force_val"), "5000\n").unwrap();
    fs::write(fcc_dir.join("force_active"), "0\n").unwrap();

    let cfg = Config {
        screen_fast_charge: 1,
        ..Config::default()
    };
    let mut rt = ChargeAssistRt::default();
    // Screen off: learn baseline FCC (5000mA).
    charge_assist::tick(&env, &cfg, &mut rt, true);
    assert_eq!(
        read_trimmed(&env.thermal_rewrite_dir.join("fcc.norm")).as_deref(),
        Some("5000")
    );
    assert_eq!(
        read_trimmed(&env.thermal_rewrite_dir.join("fcc.node")).unwrap(),
        fcc_dir.join("force_val").to_string_lossy()
    );
    // Screen on: write FCC vote (force_active=1, force_val=target).
    fs::write(env.backlight_dir.join("brightness"), "100\n").unwrap();
    charge_assist::tick(&env, &cfg, &mut rt, true);
    assert_eq!(read_trimmed(&fcc_dir.join("force_active")).as_deref(), Some("1"));
    assert_eq!(read_trimmed(&fcc_dir.join("force_val")).as_deref(), Some("5000"));
    assert_eq!(
        read_trimmed(&env.thermal_rewrite_dir.join("scr.way")).as_deref(),
        Some("fcc")
    );
    assert_eq!(
        read_trimmed(&env.thermal_rewrite_dir.join("scr.state")).as_deref(),
        Some("fcc")
    );
    // Unplugged/not charging: restore original value and force_active.
    charge_assist::tick(&env, &cfg, &mut rt, false);
    assert_eq!(read_trimmed(&fcc_dir.join("force_active")).as_deref(), Some("0"));
    assert!(!env.thermal_rewrite_dir.join("scr.way").exists());
    assert_eq!(
        read_trimmed(&env.thermal_rewrite_dir.join("scr.state")).as_deref(),
        Some("not_charging")
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_charge_accel_cool_down_unlock_review_and_restore() {
    use crate::charge_assist::{self, ChargeAssistRt};

    let (base, env) = make_temp_env("charge_accel_cool");
    fs::create_dir_all(&env.oplus_chg_batt_dir).unwrap();
    let node = env.oplus_chg_batt_dir.join("cool_down");
    fs::write(&node, "3\n").unwrap();
    // 35.0C, 4000mV, -2000mA => 8W battery power.
    fs::write(
        &env.content_file,
        ",350,340,4000,3990,-2000,50,50,1,14,0,2000,9000,50,1,4450,4000,2000,1,98,3800,4000\n",
    )
    .unwrap();
    let cfg = Config {
        cool_down_unlock: 1,
        ..Config::default()
    };
    let mut rt = ChargeAssistRt::default();
    let t0 = 1_000_000i64;
    charge_assist::tick_at(&env, &cfg, &mut rt, true, t0);
    charge_assist::tick_at(&env, &cfg, &mut rt, true, t0 + 31);
    charge_assist::tick_at(&env, &cfg, &mut rt, true, t0 + 40);
    assert_eq!(read_trimmed(&node).as_deref(), Some("0"));
    assert!(env.thermal_rewrite_dir.join("cool.orig").exists());
    // 25s later power did not improve -> restore cool_down and record backoff.
    charge_assist::tick_at(&env, &cfg, &mut rt, true, t0 + 65);
    assert_eq!(read_trimmed(&node).as_deref(), Some("3"));
    assert!(!env.thermal_rewrite_dir.join("cool.orig").exists());
    assert!(env.thermal_rewrite_dir.join("cool.bad").exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn test_csv_retention_and_per_charge_rotation() {
    use crate::session_log::{
        enforce_csv_retention, next_session_csv_path, SessionCsvLogger, SessionSample,
        SESSION_CSV_HEADER,
    };
    use crate::units::CellSeries;

    let (base, env) = make_temp_env("csv_retention");
    for epoch in [1000i64, 2000, 3000, 4000] {
        let body = format!(
            "{}1,init,,,,,,,start series=1S
1,50,4000,-1000,300,9000,14,1000,a17_direct
",
            SESSION_CSV_HEADER
        );
        fs::write(
            env.log_dir.join(format!("opluschargeboost-run-{}.csv", epoch)),
            body,
        )
        .unwrap();
    }
    let current = env.log_dir.join("opluschargeboost-run-4000.csv");
    enforce_csv_retention(&env.log_dir, &current, 2);
    assert!(current.is_file());
    assert!(env.log_dir.join("opluschargeboost-run-3000.csv").is_file());
    assert!(!env.log_dir.join("opluschargeboost-run-2000.csv").exists());
    assert!(!env.log_dir.join("opluschargeboost-run-1000.csv").exists());

    let next = next_session_csv_path(&env.log_dir);
    assert!(!next.exists(), "new session path must not collide: {}", next.display());

    let sample = SessionSample {
        soc: 50,
        vbat_mv: 4000,
        ibat_ma: -1500,
        temp01: 330,
        vbus_mv: 9000,
        chgtype: 14,
        target_ma: 3000,
        note: "a17_direct",
        phase: "engaged",
        engaged: true,
        cv_only: false,
        ceiling_ma: 3000,
        thermal_pred: 0,
        timer_count: 0,
        drop_count: 0,
        proto_replug_mask: 0,
    };
    let mut logger = SessionCsvLogger::new(&env, CellSeries::S1);
    logger.record_for(&sample, true);
    let first = logger.csv_path().to_path_buf();
    assert!(first.is_file());
    logger.record_for(&sample, false);
    assert!(!env.state_file().exists(), "unplug closes the session state");
    logger.record_for(&sample, true);
    let second = logger.csv_path().to_path_buf();
    assert!(second.is_file());
    assert_ne!(first, second, "a new plug creates a new session file");
    assert!(env.state_file().is_file());
    logger.finish(None);
    assert!(!env.state_file().exists());
    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_charge_accel_master_switch_gates_thermal_and_assist() {
    use crate::charge_assist::{self, ChargeAssistRt};
    use crate::thermal_guard::ThermalGuardCfg;

    let cfg = Config {
        thermal_rewrite_mode: 2,
        thermal_overlay_enable: 1,
        charge_accel_enable: 0,
        ..Config::default()
    };
    let thermal = ThermalGuardCfg::from_config(&cfg);
    assert_eq!(thermal.mode, 0);
    assert!(!thermal.overlay_enable);
    assert!(!thermal.enabled());

    let (base, env) = make_temp_env("master_switch");
    fs::create_dir_all(&env.backlight_dir).unwrap();
    fs::write(env.backlight_dir.join("brightness"), "100
").unwrap();
    let fcc_dir = env.vot_dir.join("WIRED_FCC");
    fs::create_dir_all(&fcc_dir).unwrap();
    fs::write(fcc_dir.join("force_val"), "5000
").unwrap();
    fs::write(fcc_dir.join("force_active"), "0
").unwrap();
    fs::create_dir_all(&env.oplus_chg_batt_dir).unwrap();
    let cool = env.oplus_chg_batt_dir.join("cool_down");
    fs::write(&cool, "3
").unwrap();
    fs::write(
        &env.content_file,
        ",350,340,4000,3990,-2000,50,50,1,14,0,2000,9000,50,1,4450,4000,2000,1,98,3800,4000
",
    )
    .unwrap();
    let mut rt = ChargeAssistRt::default();
    let t0 = 1_000_000i64;
    charge_assist::tick_at(&env, &cfg, &mut rt, true, t0);
    charge_assist::tick_at(&env, &cfg, &mut rt, true, t0 + 40);
    assert_eq!(read_trimmed(&fcc_dir.join("force_active")).as_deref(), Some("0"));
    assert_eq!(read_trimmed(&cool).as_deref(), Some("3"));
    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_screen_fast_charge_skips_bad_fcc_candidate() {
    use crate::charge_assist::{self, ChargeAssistRt};

    let (base, env) = make_temp_env("charge_accel_bad");
    fs::create_dir_all(&env.backlight_dir).unwrap();
    fs::write(env.backlight_dir.join("brightness"), "100\n").unwrap();
    let bad = env.vot_dir.join("WIRED_FCC");
    let good = env.vot_dir.join("FCC");
    fs::create_dir_all(&bad).unwrap();
    fs::create_dir_all(&good).unwrap();
    fs::write(bad.join("force_val"), "5000\n").unwrap();
    fs::write(bad.join("force_active"), "0\n").unwrap();
    fs::write(good.join("force_val"), "5000\n").unwrap();
    fs::write(good.join("force_active"), "0\n").unwrap();
    fs::create_dir_all(&env.thermal_rewrite_dir).unwrap();
    fs::write(
        env.thermal_rewrite_dir.join("scr.bad"),
        format!("{}\n", bad.join("force_val").display()),
    )
    .unwrap();
    let cfg = Config::default();
    let mut rt = ChargeAssistRt::default();
    charge_assist::tick(&env, &cfg, &mut rt, true);
    assert_eq!(
        read_trimmed(&env.thermal_rewrite_dir.join("fcc.node")).unwrap(),
        good.join("force_val").to_string_lossy()
    );
    assert_eq!(read_trimmed(&good.join("force_active")).as_deref(), Some("1"));
    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_screen_fast_charge_bcc_current_fallback_and_restore() {
    use crate::charge_assist::{self, ChargeAssistRt};

    let (base, env) = make_temp_env("charge_accel_bcc");
    fs::create_dir_all(&env.backlight_dir).unwrap();
    fs::write(env.backlight_dir.join("brightness"), "100\n").unwrap();
    fs::create_dir_all(&env.oplus_chg_batt_dir).unwrap();
    let bcc = env.oplus_chg_batt_dir.join("bcc_current");
    fs::write(&bcc, "0\n").unwrap();
    fs::create_dir_all(&env.opluschargeboost_param_dir).unwrap();
    fs::write(env.opluschargeboost_param_dir.join("svooc_ibus_ma"), "6000\n").unwrap();
    let cfg = Config::default();
    let mut rt = ChargeAssistRt::default();
    charge_assist::tick(&env, &cfg, &mut rt, true);
    assert_eq!(read_trimmed(&bcc).as_deref(), Some("6000"));
    assert_eq!(
        read_trimmed(&env.thermal_rewrite_dir.join("scr.way")).as_deref(),
        Some("bcc")
    );
    assert_eq!(
        read_trimmed(&env.thermal_rewrite_dir.join("scr.state")).as_deref(),
        Some("bcc")
    );
    charge_assist::tick(&env, &cfg, &mut rt, false);
    assert_eq!(read_trimmed(&bcc).as_deref(), Some("0"));
    assert!(!env.thermal_rewrite_dir.join("scr.way").exists());
    let _ = fs::remove_dir_all(base);
}

#[test]
fn test_thermal_scope_skips_spoof_when_real_temp_not_above_target() {
    use crate::thermal_guard::zones::{apply_scope, Zone};
    let (base, env) = make_temp_env("thermal_low_temp_skip");
    let zone_path = env.thermal_root.join("thermal_zone999");
    fs::create_dir_all(&zone_path).unwrap();
    fs::write(zone_path.join("type"), "cpu0\n").unwrap();
    fs::write(zone_path.join("temp"), "300\n").unwrap();
    let zones = vec![Zone { path: zone_path.clone(), ty: "cpu0".into() }];
    let n = apply_scope(&env, &zones, "core", 360);
    assert_eq!(n, 0, "real 30C must not be raised to target 36C");
    assert!(!env.thermal_rewrite_dir.join("thermal_zone999.temp").exists());
    let _ = fs::remove_dir_all(base);
}
