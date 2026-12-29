// SPDX-License-Identifier: GPL-2.0-only
// WebUI backend CLI (100% protocol-compatible replacement for legacy bin/webui.sh).
// Split by domain: status snapshots (`status`), CSV analytics/lifecycle (`csv`),
// config/hook mutations (`conf`), and diagnostics/service ops (`ops`).

mod conf;
mod csv;
mod ops;
mod status;

use crate::sys::SysEnv;
use crate::device::platform_preflight;

pub use conf::{cmd_reset_conf, cmd_set_conf, cmd_set_hook};
pub use csv::{cmd_csv_delete, cmd_csv_prune_empty, cmd_csv_read, validate_csv_name};
pub(crate) use csv::{count_csv_rows, list_csv_files_sorted, load_csv_row_cache};
pub use ops::{
    cmd_clear_forces, cmd_diag, cmd_export, cmd_logs, cmd_nodes, cmd_restart_service,
    cmd_stop_and_clear,
};
pub use status::cmd_status;
pub(crate) use csv::state_file_csv_name;
#[cfg(test)]
pub(crate) use csv::resolve_active_csv_of;
#[cfg(test)]
pub(crate) use csv::{cmd_csv_delete_inner as cmd_csv_delete_testing, cmd_csv_prune_empty_inner as cmd_csv_prune_empty_testing};
#[cfg(test)]
pub(crate) use csv::is_plain_sample_note;
#[cfg(test)]
pub(crate) use status::{classify_idle_phase, read_ht_active_fast, status_snapshot};

pub(super) fn err_out(code: &str, detail: Option<&str>) -> String {
    let mut s = format!("RESULT=err\nCODE={}\nERR={}\n", code, code);
    if let Some(d) = detail {
        s.push_str("DETAIL=");
        s.push_str(d);
        s.push('\n');
    }
    s
}

/// Hardware-mutating WebUI paths must pass the same runtime platform gate as
/// installer and service startup, even when they clear nodes directly.
fn ensure_platform_mut(env: &SysEnv) -> Result<(), (i32, String)> {
    platform_preflight(env).map(|_| ()).map_err(|reason| {
        (1, err_out("unsupported_platform", Some(&reason)))
    })
}

pub fn dispatch_webui(env: &SysEnv, args: &[String]) -> (i32, String) {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("");
    let rest = if args.len() > 1 { &args[1..] } else { &[] };
    match sub {
        "status" => (0, cmd_status(env)),
        "nodes" => (0, cmd_nodes(env)),
        "adv_info" => {
            let refresh = rest.first().map(|s| s.as_str()) == Some("refresh");
            (0, crate::adv_info::cmd_adv_info(env, refresh))
        }
        "diag" => (0, cmd_diag(env)),
        "set_conf" => match ensure_platform_mut(env) {
            Ok(()) => cmd_set_conf(env, rest),
            Err(err) => err,
        },
        "reset_conf" => match ensure_platform_mut(env) {
            Ok(()) => cmd_reset_conf(env),
            Err(err) => err,
        },
        "stop_and_clear" => match ensure_platform_mut(env) {
            Ok(()) => (0, cmd_stop_and_clear(env)),
            Err(err) => err,
        },
        "clear_forces" => match ensure_platform_mut(env) {
            Ok(()) => cmd_clear_forces(env),
            Err(err) => err,
        },
        "restart_service" => match ensure_platform_mut(env) {
            Ok(()) => cmd_restart_service(env),
            Err(err) => err,
        },
        "set_hook" => match ensure_platform_mut(env) {
            Ok(()) => cmd_set_hook(
                env,
                rest.first().map(|s| s.as_str()).unwrap_or(""),
                rest.get(1).map(|s| s.as_str()).unwrap_or(""),
            ),
            Err(err) => err,
        },
        "logs" => (0, cmd_logs(env, rest.first().map(|s| s.as_str()))),
        "csv_read" => cmd_csv_read(env, rest.first().map(|s| s.as_str()).unwrap_or("")),
        "csv_delete" => cmd_csv_delete(env, rest.first().map(|s| s.as_str()).unwrap_or("")),
        "csv_prune_empty" => cmd_csv_prune_empty(env),
        "export" => cmd_export(
            env,
            rest.first().map(|s| s.as_str()).unwrap_or(""),
            if rest.len() > 1 { &rest[1..] } else { &[] },
        ),
        _ => (1, err_out("unknown_cmd", Some(sub))),
    }
}
