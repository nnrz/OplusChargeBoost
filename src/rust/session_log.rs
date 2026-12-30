// SPDX-License-Identifier: GPL-2.0-only
// Per-charge CSV session recorder for non-feedback service routes
// (Android17 SVOOC direct cap and generic power_supply route). Format matches Controller.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::sys::{epoch_secs, epoch_secs_f64, find_cmd, write_atomic, SysEnv};
use crate::units::CellSeries;
use crate::webui::validate_csv_name;

pub const SESSION_CSV_HEADER: &str = "epoch,soc,vbat_mv,ibat_ma,temp01,vbus_mv,chgtype,target_ma,note\n";

/// One tick of session telemetry plus the compact state snapshot fields.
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

fn csv_stem_epoch(name: &str) -> Option<i64> {
    let rest = name.strip_prefix("opluschargeboost-run-")?;
    let stem = rest
        .strip_suffix(".csv.gz")
        .or_else(|| rest.strip_suffix(".csv"))?;
    stem.parse::<i64>().ok()
}

/// Return a fresh timestamped CSV path. Existing sessions are never overwritten,
/// even when two charging sessions start within the same second.
pub fn next_session_csv_path(log_dir: &Path) -> PathBuf {
    let now = epoch_secs() as i64;
    let mut newest = now.saturating_sub(1);
    if let Ok(entries) = fs::read_dir(log_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if validate_csv_name(&name) {
                if let Some(epoch) = csv_stem_epoch(&name) {
                    newest = newest.max(epoch);
                }
            }
        }
    }
    let epoch = if newest >= now { newest.saturating_add(1) } else { now };
    log_dir.join(format!("opluschargeboost-run-{}.csv", epoch))
}

pub fn compress_old_csvs(log_dir: &Path, current_csv: &Path, protected_csv: &str) {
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
            let epoch_old = csv_stem_epoch(name)
                .map_or(true, |ep| now_secs - ep > 30);
            if !epoch_old {
                continue;
            }
            let n = fs::read_to_string(&p).map_or(0, |s| s.lines().count());
            if n <= 2 {
                let _ = fs::remove_file(&p);
            } else {
                let _ = Command::new(&gzip_cmd).arg("-9").arg(&p).status();
            }
        }
    }
}

/// Keep the newest N per-charge CSV files (plain or gzip). The active file is
/// never removed. A retention of 0 disables automatic cleanup.
pub fn enforce_csv_retention(log_dir: &Path, current_csv: &Path, keep: i64) {
    if keep <= 0 {
        return;
    }
    let current_name = current_csv
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    let Ok(entries) = fs::read_dir(log_dir) else { return };
    let mut others: Vec<(i64, String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
            continue;
        };
        if !validate_csv_name(&name) || name == current_name {
            continue;
        }
        let epoch = csv_stem_epoch(&name).unwrap_or(0);
        others.push((epoch, name, path));
    }
    others.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let keep_others = if current_csv.is_file() {
        keep.saturating_sub(1) as usize
    } else {
        keep as usize
    };
    for (index, (_, _, path)) in others.into_iter().enumerate() {
        if index >= keep_others {
            let _ = fs::remove_file(path);
        }
    }
}

pub struct SessionCsvLogger {
    log_dir: PathBuf,
    protected_csv: String,
    retention: i64,
    csv_path: Option<PathBuf>,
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
        compress_old_csvs(&env.log_dir, Path::new(""), &protected);
        let retention = crate::config::load_config_and_policy(env).0.csv_retention_count;
        Self {
            log_dir: env.log_dir.clone(),
            protected_csv: protected,
            retention,
            csv_path: None,
            state_path: env.state_file(),
            csv_file: None,
            last_state: String::new(),
            owns_state: false,
            closed: false,
            series_name: series.as_str().to_string(),
        }
    }

    pub fn retention_count(&self) -> i64 {
        self.retention
    }

    #[cfg(test)]
    pub fn csv_path(&self) -> &Path {
        self.csv_path.as_deref().unwrap_or_else(|| Path::new(""))
    }

    fn ensure_session(&mut self) {
        if self.csv_path.is_some() {
            return;
        }
        let path = next_session_csv_path(&self.log_dir);
        let header = format!(
            "{}{},init,,,,,,,start series={}\n",
            SESSION_CSV_HEADER,
            epoch_secs_f64(),
            self.series_name
        );
        let _ = fs::write(&path, header);
        self.csv_file = OpenOptions::new().create(true).append(true).open(&path).ok();
        self.csv_path = Some(path.clone());
        self.closed = false;
        compress_old_csvs(&self.log_dir, &path, &self.protected_csv);
        enforce_csv_retention(&self.log_dir, &path, self.retention);
    }

    fn reopen_or_init_csv(&mut self, force_init: bool) {
        let Some(path) = self.csv_path.clone() else {
            self.ensure_session();
            return;
        };
        self.csv_file = None;
        let header = format!(
            "{}{},init,,,,,,,start series={}\n",
            SESSION_CSV_HEADER,
            epoch_secs_f64(),
            self.series_name
        );
        let _ = if force_init || !path.is_file() {
            fs::write(&path, header)
        } else {
            Ok(())
        };
        self.csv_file = OpenOptions::new().create(true).append(true).open(&path).ok();
    }

    fn write_csv_line(&mut self, sample: &SessionSample) {
        if self.csv_path.is_none() {
            self.ensure_session();
        }
        let Some(path) = self.csv_path.clone() else {
            return;
        };
        let line = format!(
            "{},{},{},{},{},{},{},{},{}\n",
            epoch_secs_f64(), sample.soc, sample.vbat_mv, sample.ibat_ma, sample.temp01,
            sample.vbus_mv, sample.chgtype, sample.target_ma, sample.note
        );
        // If an external actor deleted or renamed the on-disk file, the open fd
        // still succeeds on Linux (deleted inode) and would silently drop all
        // future samples. Detect missing path and recreate with header + init.
        if !path.is_file() {
            self.reopen_or_init_csv(true);
        }
        if self.csv_file.is_none() {
            self.csv_file = OpenOptions::new().create(true).append(true).open(&path).ok();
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
        let name = self
            .csv_path
            .as_deref()
            .and_then(|path| path.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if !name.is_empty() && validate_csv_name(name) {
            name.to_string()
        } else {
            String::new()
        }
    }

    /// Record a sample into the active session, creating a file on demand.
    #[cfg(test)]
    pub fn record(&mut self, sample: &SessionSample) {
        self.ensure_session();
        self.write_csv_line(sample);
        self.write_state(sample);
    }

    /// Record a sample for a charging-state transition. A new file starts on
    /// plug-in; the final sample is written and the session closes on unplug.
    pub fn record_for(&mut self, sample: &SessionSample, charging: bool) {
        if charging {
            self.ensure_session();
            self.write_csv_line(sample);
            self.write_state(sample);
        } else if self.csv_path.is_some() {
            self.write_csv_line(sample);
            self.write_state(sample);
            self.finish_active();
        }
    }

    fn finish_active(&mut self) {
        self.remove_own_state();
        self.owns_state = false;
        self.csv_file = None;
        self.csv_path = None;
        self.last_state.clear();
        self.closed = true;
    }

    pub fn finish(&mut self, final_sample: Option<&SessionSample>) {
        if let Some(sample) = final_sample {
            if self.csv_path.is_some() {
                self.write_csv_line(sample);
                self.write_state(sample);
            }
        }
        self.finish_active();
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
