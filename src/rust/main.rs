// SPDX-License-Identifier: GPL-2.0-only
// opluschargeboost — Oplus-family multi-device constant-voltage charging controller (Rust).
// Architecture inspired by mingzun09/op13-cvchg (GPL-2.0-only).

mod adv_info;
mod bundle;
mod charge_accel;
mod config;
mod control;
mod device;
mod generic;
mod netlink;
mod power;
mod session_log;
mod service;
mod sys;
mod thermal_rewrite;
mod units;
mod uv_unlock;
mod vot;
mod webui;

use std::process::ExitCode;

use crate::config::{check_conf_file, conf_write_default_for_policy, load_config_and_policy};
use crate::control::run_controller;
use crate::device::{platform_preflight, run_recon, voter_discovery_report, DevicePolicy, PlatformRoute};
use crate::netlink::wait_for_charger;
use crate::service::{run_post_fs_data, run_service, run_service_daemon, run_uninstall};
use crate::sys::{SysEnv, MODULE_VERSION};
use crate::webui::dispatch_webui;

fn usage_text() -> String {
    format!(
        "opluschargeboost {} — Oplus-family multi-device constant-voltage charging controller\n\
         Usage:\n  \
           opluschargeboost run              Run constant-voltage & thermal controller\n  \
           opluschargeboost wait [0|1]       Zero-polling netlink USB plug listener (default 1)\n  \
           opluschargeboost service          Boot daemon (multi-KMI insmod + wait + run + failsafe guard)\n  \
           opluschargeboost service-daemon   Spawn detached background service daemon (reparented)\n  \
           opluschargeboost post-fs-data     Early boot stale state cleanup\n  \
           opluschargeboost uninstall        Stop service, restore nodes/hooks, rmmod\n  \
           opluschargeboost recon            Read-only hardware, topology, FV & GKI CRC reconnaissance\n  \
           opluschargeboost bundle [csv]     Export sanitized diagnostic .zip bundle to EXPORT_DIR\n  \
           opluschargeboost check-platform   Verify Oplus voter, A17 direct-cap, or generic power_supply route (install gate)\n  \
           opluschargeboost init-conf        Generate device-calibrated default opluschargeboost.conf\n  \
           opluschargeboost check-conf       Read-only safety check of opluschargeboost.conf against active device policy\n  \
           opluschargeboost webui <cmd> ...  WebUI backend CLI (status/nodes/diag/set_conf/...)\n  \
           opluschargeboost --version        Print version\n  \
           opluschargeboost --help           Show this help\n",
        MODULE_VERSION
    )
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let sub = args.get(1).map(|s| s.as_str()).unwrap_or("");
    let env = SysEnv::from_env();

    let rc = match sub {
        "run" => run_controller(env),
        "wait" => {
            let target = args.get(2).map(|s| s.as_str()) != Some("0");
            wait_for_charger(&env.usb_online_file, target)
        }
        "service" => run_service(env),
        "service-daemon" => run_service_daemon(env),
        "post-fs-data" => run_post_fs_data(env),
        "uninstall" => run_uninstall(env),
        "recon" => {
            print!("{}", run_recon(&env));
            0
        }
        "bundle" => {
            let mut bargs = vec!["export".to_string(), "bundle".to_string()];
            bargs.extend_from_slice(&args[2..]);
            let (code, output) = dispatch_webui(&env, &bargs);
            print!("{}", output);
            code
        }
        "check-platform" => match platform_preflight(&env) {
            Ok(route) => {
                let policy = DevicePolicy::resolve(&env, 0);
                match route {
                    PlatformRoute::Voter => {
                        println!(
                            "platform ok: model={} series={} profile={} ufcs_cap={}mA pps_cap={}mA route=voter mode={} backend={} voter={}",
                            policy.model,
                            policy.cell_series.as_str(),
                            policy.profile_label,
                            policy.ufcs_cap_max.0,
                            policy.pps_cap_max.0,
                            env.voter.mode_str(),
                            env.voter.selected.as_ref().map_or("none", |root| root.backend.as_str()),
                            env.vot_dir.display()
                        );
                        println!("platform gate ok: route=voter read-only=false; discovery is stat-only");
                    }
                    PlatformRoute::A17DirectSvoocCap { module } => {
                        println!(
                            "platform ok: model={} series={} profile={} route=a17-svooc-cap-only module={} mode={} backend=unavailable voter={}",
                            policy.model,
                            policy.cell_series.as_str(),
                            policy.profile_label,
                            module.display(),
                            env.voter.mode_str(),
                            env.vot_dir.display()
                        );
                        println!("platform gate ok: route=a17-svooc-cap-only; no feedback controller; service verifies a17_stat before control");
                    }
                    PlatformRoute::GenericSysfs => {
                        let (cfg, _) = load_config_and_policy(&env);
                        let gs = crate::generic::generic_status_snapshot(&env, true, cfg.generic_cap_ma);
                        println!(
                            "platform ok: model={} series={} profile={} route=generic-sysfs mode={} node={} voter={}",
                            policy.model,
                            policy.cell_series.as_str(),
                            policy.profile_label,
                            gs.mode,
                            if gs.node.is_empty() { "none" } else { &gs.node },
                            env.voter.mode_str(),
                        );
                        println!("platform gate ok: route=generic-sysfs (power_supply telemetry, lower-only current cap, no opluschargeboost.ko)");
                    }
                }
                0
            }
            Err(msg) => {
                eprintln!("{}", msg);
                eprintln!("voter_discovery:\n{}", voter_discovery_report(&env));
                1
            }
        },
        "init-conf" => {
            let policy = DevicePolicy::resolve(&env, 0);
            if conf_write_default_for_policy(&env, &policy, false) {
                println!(
                    "init-conf ok: model={} series={} profile={} fv={}mV",
                    policy.model,
                    policy.cell_series.as_str(),
                    policy.profile_label,
                    policy.fv_default.0
                );
                0
            } else {
                eprintln!("init-conf failed: cannot write {}", env.conf_path.display());
                1
            }
        }
        "check-conf" => {
            let (code, output) = check_conf_file(&env);
            print!("{}", output);
            code
        }
        "webui" => {
            let (code, output) = dispatch_webui(&env, &args[2..]);
            print!("{}", output);
            code
        }
        "--version" | "-V" | "version" => {
            println!("opluschargeboost {} (Rust / Oplus multi-device)", MODULE_VERSION);
            0
        }
        "--help" | "-h" | "help" => {
            print!("{}", usage_text());
            0
        }
        _ => {
            eprint!("{}", usage_text());
            2
        }
    };

    ExitCode::from((rc & 0xff) as u8)
}

#[cfg(test)]
mod tests;
