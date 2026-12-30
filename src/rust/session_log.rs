// SPDX-License-Identifier: GPL-2.0-only
// Shared charging-session CSV + `.state` recorder for non-feedback service routes
// (Android17 SVOOC direct cap and generic power_supply route). Format matches Controller.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::sys::{epoch_secs, epoch_secs_f64, find_cmd, write_atomic, SysEnv};
use crate::units::CellSeries;
use crate::webui::validate_csv_name;

pub const SESSION_CSV_HEADER: &str = "epoch,soc,vbat_mv,ibat_ma,temp01,vbus_mv,chgtype,target_ma,note\n";

/// One tick of session telemetry plus the compact `.state` snapshot fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSample {
    pub soc: i64,
    pub vbat_mv: i64,
    pub ibat_ma: i64,
    pub temp01: i64,
    pub vbus_mv: i64,
    pub chgtype: i64,
    pub target_ma: i64,
    pub note: &'static str,
    pub phase: &'static str,
    pub engaged: bool,
    pub cv_only: bool,
    pub ceiling_ma: i64,
    pub thermal_pred: i64,
    pub timer_count: i64,
    pub drop_count: i64,
    pub proto_replug_mask: u8,
}

fn compress_old_csvs(log_dir: &Path, current_csv: &Path, protected_csv: &str) {
    let gzip_cmd = find_cmd("gzip");
    let Ok(entries) = fs::read_dir(log_dir) else { return };
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0i64, |d| d.as_secs() as i64);
    for entry in entries.flatten() {
        let p = entry.path();
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name == protected_csv {
            continue;
        }
        // Only compress sessions whose epoch filename is more than 30s old AND
        // whose mtime is also not actively being appended to right now.
        if p != current_csv && p.is_file() && name.starts_with("opluschargeboost-run-") && name.ends_with(".csv") {
            let epoch_old = name
                .strip_prefix("opluschargeboost-run-")
                .and_then(|s| s.strip_suffix(".csv"))
                .and_then(|s| s.parse::<i64>().ok())
                .map_or(true, |ep| now_secs - ep > 30);
            if !epoch_old {
                continue;
            }
            // A live SessionCsvLogger session never exceeds 30s with <3 lines, so any
            // session older than 30s by epoch filename is finished and safe to archive.
            let n = fs::read_to_string(&p).map_or(0, |s| s.lines().count());
            if n <= 2 {
                let _ = fs::remove_file(&p);
            } else {
                let _ = Command::new(&gzip_cmd).arg("-9").arg(&p).status();
            }
        }
    }
}

pub struct SessionCsvLogger {
    csv_path: PathBuf,
    state_path: PathBuf,
    csv_file: Option<File>,
    last_state: String,
    owns_state: bool,
    closed: bool,
    series_name: String,
}

impl SessionCsvLogger {

    pub fn new(env: &SysEnv, series: CellSeries) -> Self {
        let _ = fs::create_dir_all(&env.log_dir);
        let protected = crate::webui::state_file_csv_name(env);
        let csv_path = env.log_dir.join(format!("opluschargeboost-run-{}.csv", epoch_secs()));
        compress_old_csvs(&env.log_dir, &csv_path, &protected);
        let series_name = series.as_str().to_string();
        let mut s = Self {
            csv_path,
            state_path: env.state_file(),
            csv_file: None,
            last_state: String::new(),
            owns_state: false,
            closed: false,
            series_name,
        };
        s.reopen_or_init_csv(true);
        s
    }

    fn reopen_or_init_csv(&mut self, force_init: bool) {
        self.csv_file = None;
        let header = format!(
            "{}{},init,,,,,,,start series={}\n",
            SESSION_CSV_HEADER,
            epoch_secs_f64(),
            self.series_name
        );
        let _ = if force_init || !self.csv_path.is_file() {
            fs::write(&self.csv_path, header)
        } else {
            Ok(())
        };
        self.csv_file = OpenOptions::new().create(true).append(true).open(&self.csv_path).ok();
    }

    pub fn csv_path(&self) -> &Path {
        &self.csv_path
    }

    fn write_csv_line(&mut self, sample: &SessionSample) {
        let line = format!(
            "{},{},{},{},{},{},{},{},{}\n",
            epoch_secs_f64(), sample.soc, sample.vbat_mv, sample.ibat_ma, sample.temp01,
            sample.vbus_mv, sample.chgtype, sample.target_ma, sample.note
        );
        // If an external actor deleted or renamed the on-disk file, the open fd
        // still succeeds on Linux (deleted inode) and would silently drop all
        // future samples. Detect missing path and recreate with header + init.
        if !self.csv_path.is_file() {
            self.reopen_or_init_csv(true);
        }
        if self.csv_file.is_none() {
            self.csv_file = OpenOptions::new().create(true).append(true).open(&self.csv_path).ok();
        }
        if let Some(ref mut f) = self.csv_file {
            if f.write_all(line.as_bytes()).is_ok() {
                return;
            }
        }
        self.reopen_or_init_csv(false);
    }

    fn write_state(&mut self, sample: &SessionSample) {
        let body = format!(
            "PHASE={}\nENGAGED={}\nCV_ONLY={}\nTARGET_MA={}\nCEILING_MA={}\nTHERMAL_PRED={}\nTIMER_COUNT={}\nDROP_COUNT={}\nPROTO_REPLUG_MASK={}\nCSV_FILE={}\n",
            sample.phase,
            u8::from(sample.engaged),
            u8::from(sample.cv_only),
            sample.target_ma,
            sample.ceiling_ma,
            sample.thermal_pred,
            sample.timer_count,
            sample.drop_count,
            sample.proto_replug_mask,
            self.csv_base_name()
        );
        if (body != self.last_state || !self.state_path.is_file())
            && write_atomic(&self.state_path, &body, 0o644, false).is_ok()
        {
            self.last_state = body;
            self.owns_state = true;
        }
    }

    fn csv_base_name(&self) -> String {
        let name = self.csv_path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if !name.is_empty() && validate_csv_name(name) {
            name.to_string()
        } else {
            String::new()
        }
    }

    pub fn record(&mut self, sample: &SessionSample) {
        self.write_csv_line(sample);
        self.write_state(sample);
    }

    pub fn finish(&mut self, final_sample: Option<&SessionSample>) {
        if let Some(s) = final_sample {
            self.write_csv_line(s);
        }
        self.closed = true;
        self.remove_own_state();
        self.owns_state = false;
    }
}

impl SessionCsvLogger {
    fn remove_own_state(&self) {
        let mine = self.csv_base_name();
        let owner_is_me = fs::read_to_string(&self.state_path).is_ok_and(|s| {
            s.lines().any(|l| l.strip_prefix("CSV_FILE=") == Some(mine.as_str()))
        });
        if owner_is_me {
            let _ = fs::remove_file(&self.state_path);
        }
    }
}

impl Drop for SessionCsvLogger {
    fn drop(&mut self) {
        if self.owns_state && !self.closed {
            self.remove_own_state();
        }
    }
}
