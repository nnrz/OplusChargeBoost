import { num, type KvMap } from './parsers';

export const CONFIG_DEFAULTS: Record<string, number> = {
  THERMAL_TARGET: 450, DERATE_FLOOR_MA: 910,
  NIGHT_THERMAL_ENABLE: 0, NIGHT_THERMAL_START: 2300, NIGHT_THERMAL_END: 700, NIGHT_THERMAL_TARGET: 380,
  SHELL_TEMP_INJECT: 1, SHELL_TEMP_INJECT_VAL: 360, BYPASS_FORCE_BUCK: 0,
  ENGAGE_MAX_TEMP: 495, ENGAGE_RESUME_TEMP: 475,
  UFCS_ENABLE: 1, VOOC_ENABLE: 1, PPS_ENABLE: 1, SVOOC_CV_ENABLE: 1,
  FULL_HOOK_ENABLE: 1, LADDER_HOOK_ENABLE: 1,
  UFCS_CAP_MAX: 9100, PPS_CAP_MAX: 5000, SVOOC_CAP_MAX: 9100, PPS_55W_UNLOCK: 0,
  SOC_CV_ONLY: 85, VBAT_CV_ONLY: 4560, MAX_REENGAGE: 3,
  SETPOINT: 4560, PPS_SETPOINT: 4500, VOLT_MAX: 4580, WARN_ZONE: 4500, STOP_ZONE: 4530,
  HARD_RED: 4570, FAILSAFE: 4575, FAILSAFE_HOLD_TICKS: 3, FAILSAFE_RECOVER_MV: 4200, FV_TARGET: 4560,
  TIMER_RESET_ENABLE: 1, TIMER_RESET_INTERVAL: 180, TIMER_RESET_SOC: 80, TIMER_RESET_MAX: 8,
  TIMER_RESET_PULSE_MS: 2000, TIMER_RESET_VBAT_MARGIN: 25,
  KP: 2, KI: 1, KD: 6, TERM_CURR: 1100, TERM_SOC: 100, FULL_HOOK_MAX_TEMP: 495,
  LADDER_MV_MARGIN: 15, RAMP_COARSE_MA: 500, RAMP_COARSE_BELOW_PCT: 100, TERM_COUNT: 3,
  GAUGE_RATE: 1000, VOTABLE_DIV: 1,
  UV_UNLOCK_ENABLE: 0, UV_TARGET_MV: 0, UV_NO_SUPER_PS: 1,
  GENERIC_CAP_MA: 0,
  THERMAL_REWRITE_MODE: 1, THERMAL_BATT_SPOOF: 30, THERMAL_CORE_SPOOF: 36, THERMAL_NONCORE_SPOOF: 40,
  THERMAL_REAL_STOP: 44, THERMAL_OVERLAY_ENABLE: 1, THERMAL_CURVE_OFFSET: 120,
  SCREEN_FAST_CHARGE: 1, COOL_DOWN_UNLOCK: 1,
  CSV_RETENTION_COUNT: 30, CHARGE_ACCEL_ENABLE: 1, A17_SCREEN_BOOST: 1,
};

export const ALL_CONFIG_KEYS = Object.keys(CONFIG_DEFAULTS);

export function configFromStatus(d: KvMap): Record<string, number> {
  const out: Record<string, number> = { ...CONFIG_DEFAULTS };
  for (const k of ALL_CONFIG_KEYS) {
    if (k === 'GENERIC_CAP_MA') {
      const raw = d.CFG_GENERIC_CAP_MA ?? d.GENERIC_CAP_MA;
      out[k] = raw !== undefined && raw !== '' ? num(raw, 0) : 0;
    } else {
      out[k] = num(d['CFG_' + k], CONFIG_DEFAULTS[k]);
    }
  }
  return out;
}

export function computeDirtyPairs(
  draft: Record<string, number>, baseline: Record<string, number>,
): Array<[string, number]> {
  const pairs: Array<[string, number]> = [];
  for (const k of ALL_CONFIG_KEYS) {
    if (draft[k] !== baseline[k] && Number.isInteger(draft[k])) pairs.push([k, draft[k]]);
  }
  return pairs;
}
