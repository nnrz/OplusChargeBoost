import { buildWebuiCommand, shellQuote, type ExecResult } from './bridge';
import type { CsvPoint } from './parsers';

export type PreviewRoute = 'voter' | 'a17' | 'generic';
import type { KvMap } from './parsers';

const CFG_KEYS = [
  'THERMAL_TARGET', 'DERATE_FLOOR_MA', 'NIGHT_THERMAL_ENABLE', 'NIGHT_THERMAL_START', 'NIGHT_THERMAL_END',
  'NIGHT_THERMAL_TARGET', 'SHELL_TEMP_INJECT', 'SHELL_TEMP_INJECT_VAL', 'BYPASS_FORCE_BUCK',
  'ENGAGE_MAX_TEMP', 'ENGAGE_RESUME_TEMP', 'UFCS_ENABLE', 'VOOC_ENABLE', 'PPS_ENABLE', 'SVOOC_CV_ENABLE',
  'FULL_HOOK_ENABLE', 'LADDER_HOOK_ENABLE', 'UFCS_CAP_MAX', 'PPS_CAP_MAX', 'PPS_55W_UNLOCK', 'SVOOC_CAP_MAX',
  'SOC_CV_ONLY', 'VBAT_CV_ONLY', 'SETPOINT', 'PPS_SETPOINT', 'VOLT_MAX', 'WARN_ZONE', 'STOP_ZONE', 'HARD_RED',
  'FAILSAFE', 'FAILSAFE_HOLD_TICKS', 'FAILSAFE_RECOVER_MV', 'FV_TARGET', 'TIMER_RESET_ENABLE',
  'TIMER_RESET_INTERVAL', 'TIMER_RESET_SOC', 'TIMER_RESET_MAX', 'TIMER_RESET_PULSE_MS', 'TIMER_RESET_VBAT_MARGIN',
  'MAX_REENGAGE', 'KP', 'KI', 'KD', 'TERM_CURR', 'TERM_SOC', 'TERM_COUNT', 'FULL_HOOK_MAX_TEMP',
  'LADDER_MV_MARGIN', 'RAMP_COARSE_MA', 'RAMP_COARSE_BELOW_PCT', 'GAUGE_RATE', 'VOTABLE_DIV', 'CELL_SERIES',
  'UV_UNLOCK_ENABLE', 'UV_TARGET_MV', 'UV_NO_SUPER_PS',
  'THERMAL_REWRITE_MODE', 'THERMAL_BATT_SPOOF', 'THERMAL_CORE_SPOOF', 'THERMAL_NONCORE_SPOOF',
  'THERMAL_REAL_STOP', 'THERMAL_OVERLAY_ENABLE', 'THERMAL_CURVE_OFFSET', 'SCREEN_FAST_CHARGE', 'COOL_DOWN_UNLOCK',
  'CSV_RETENTION_COUNT', 'CHARGE_ACCEL_ENABLE', 'A17_SCREEN_BOOST',
];

const CFG_DEFAULTS: Record<string, string> = {
  THERMAL_TARGET: '450', DERATE_FLOOR_MA: '910', NIGHT_THERMAL_ENABLE: '0', NIGHT_THERMAL_START: '2300',
  NIGHT_THERMAL_END: '700', NIGHT_THERMAL_TARGET: '380', SHELL_TEMP_INJECT: '1', SHELL_TEMP_INJECT_VAL: '360',
  BYPASS_FORCE_BUCK: '0', ENGAGE_MAX_TEMP: '495', ENGAGE_RESUME_TEMP: '475', UFCS_ENABLE: '1', VOOC_ENABLE: '1',
  PPS_ENABLE: '1', SVOOC_CV_ENABLE: '1', FULL_HOOK_ENABLE: '1', LADDER_HOOK_ENABLE: '1', UFCS_CAP_MAX: '9100',
  PPS_CAP_MAX: '5000', PPS_55W_UNLOCK: '0', SVOOC_CAP_MAX: '9100', SOC_CV_ONLY: '85', VBAT_CV_ONLY: '4560',
  SETPOINT: '4560', PPS_SETPOINT: '4500', VOLT_MAX: '4580', WARN_ZONE: '4500', STOP_ZONE: '4530', HARD_RED: '4570',
  FAILSAFE: '4575', FAILSAFE_HOLD_TICKS: '3', FAILSAFE_RECOVER_MV: '4200', FV_TARGET: '4560', TIMER_RESET_ENABLE: '1',
  TIMER_RESET_INTERVAL: '180', TIMER_RESET_SOC: '80', TIMER_RESET_MAX: '8', TIMER_RESET_PULSE_MS: '2000',
  TIMER_RESET_VBAT_MARGIN: '25', MAX_REENGAGE: '3', KP: '2', KI: '1', KD: '6', TERM_CURR: '1100', TERM_SOC: '100',
  TERM_COUNT: '3', FULL_HOOK_MAX_TEMP: '495', LADDER_MV_MARGIN: '15', RAMP_COARSE_MA: '500',
  RAMP_COARSE_BELOW_PCT: '100', GAUGE_RATE: '1000', VOTABLE_DIV: '1', CELL_SERIES: '2',
  UV_UNLOCK_ENABLE: '0', UV_TARGET_MV: '0', UV_NO_SUPER_PS: '1',
  THERMAL_REWRITE_MODE: '1', THERMAL_BATT_SPOOF: '30', THERMAL_CORE_SPOOF: '36', THERMAL_NONCORE_SPOOF: '40',
  THERMAL_REAL_STOP: '44', THERMAL_OVERLAY_ENABLE: '1', THERMAL_CURVE_OFFSET: '120',
  SCREEN_FAST_CHARGE: '1', COOL_DOWN_UNLOCK: '1',
  CSV_RETENTION_COUNT: '30', CHARGE_ACCEL_ENABLE: '1', A17_SCREEN_BOOST: '0',
};

export function createMockStatus(route: PreviewRoute = 'voter'): KvMap {
  const d: KvMap = { RESULT: 'ok' };
  for (const k of CFG_KEYS) d['CFG_' + k] = CFG_DEFAULTS[k];
  const base: KvMap = {
    MOD_VERSION: 'v1.0.3', DEVICE_MODEL: 'PJZ110', DEVICE_PRODUCT: 'OP5943L1', CELL_SERIES: '2',
    SVC_PID: '2184', ZW_PID: '2210', CW_PID: '2214', MOD_DISABLED: '0',
    CTL_PHASE: route === 'a17' ? 'a17_direct' : route === 'generic' ? 'generic_cap' : 'engaged',
    ACTIVE_CSV: 'opluschargeboost-run-1767000000.csv', HOOK_LOADED: '1', FULL_HOOK: '1', LADDER_HOOK: '1',
    WARM_HOOK: '0', PDO_HOOK: '1', SVOOC_FULL_HOOK: '0', SVOOC_WARM_HOOK: '0',
    PUC_STAT: '120 118 1 0 0 0 0 ok', FULL_STAT: '45 12 1', WARM_STAT: '1 1 0 0 0 0 0 0 30 5 2',
    PDO_STAT: '1 0 1 1 1 0 88 2 1', SVOOC_STAT: '1 1 0 120 3 0 10 4 0 0 0 0 0', TFG_STAT: '1 315 220',
    PPS_UNLOCK_STAT: '1 1 0 5000 5000 5500 1 3',
    VBAT_MV: '4410', IBAT_MA: '-7800', PACK_MW: '68000', UI_SOC: '62', BATT_SOC: '61',
    BATT_TEMP: '342', SUB_BATT_TEMP: '336', SHELL_TEMP: '331', WIRED_ONLINE: '1', CHARGE_TYPE: route === 'a17' ? '14' : '15',
    THERMAL_REWRITE_MODE: '1', THERMAL_SPOOF_ACTIVE: '1', THERMAL_SPOOF_SCOPES: 'batt,core', THERMAL_SPOOF_TARGET_BATT: '30',
    THERMAL_SPOOF_REAL_BATT: '34', THERMAL_SPOOF_BATT_ON: '1', THERMAL_REAL_STOP: '44', THERMAL_WALL_LATCHED: '0',
    THERMAL_OVERLAY_STATE: 'active', THERMAL_OVERLAY_COUNT: '3', THERMAL_OVERLAY_MOUNTED: '3',
    SCREEN_ON: '1', SCREEN_FAST_CHARGE: '1', SCREEN_FC_WAY: route === 'a17' ? 'fcc' : '', SCREEN_FC_STATE: route === 'a17' ? 'fcc' : '', SCREEN_FC_TARGET_MA: '5000',
    COOL_DOWN_UNLOCK: '1', COOL_DOWN: '3', COOL_DOWN_APPLIED: '0',
    VBUS_MV: '17800', BATT_RM: '3900', BATT_FCC: '6100', BATT_REAL_FCC: '6280', BATT_SOH: '96', BATT_CYCLE: '312',
    DEEP_DISCHG_COUNTS: '4', ADAPTER_POWER: '95000', DYN_CAP: '9000', DYN_CEILING: '10500', LAST_TARGET_MA: '8600',
    TIMER_COUNT: '2', EFF_THERMAL_TARGET: '450', THERMAL_PRED: '448', HT_HOLD: '0', PLC_BYPASS: '0', PLC_STATUS: '0',
    POLICY_FV_DEFAULT: '4560', POLICY_PPS_CLAMP_MV: '4480', POLICY_PPS_VALIDATE_MAX_MV: '4490',
    POLICY_UFCS_CAP_MAX: '9100', POLICY_UFCS_MAX_W: '100', POLICY_SVOOC_MAX_W: '100', POLICY_SVOOC_CAP_MAX: '12700',
    POLICY_WARM_TARGET: '495', POLICY_OVER_HIGH: '510', POLICY_ENGAGE_MAX_TEMP: '495',
    POLICY_PPS_55W_UNLOCKABLE: '1', POLICY_PPS_CP_MAX_MA: '12000', POLICY_PPS_IBAT_TARGET_MA: '9000',
    CAPS_UFCS: '1', CAPS_UFCS_PR: '0', CAPS_PPS: '1', CAPS_VOOC_CURR: '1', CAPS_AP_VOOCPHY: '1',
    CAPS_ADSP_VOOC_ASSIST: '0', CAPS_UFCS_DISABLE: '1', CAPS_VOOC_DISABLE: '1', CAPS_PPS_DISABLE: '1',
    CAPS_SHELL_INJECT: '1', CAPS_PLC_BUCK: '1', SHELL_INJECT_NODE_OK: '1', SHELL_INJECT_ACTIVE: '0', SHELL_INJECT_GATE_TEMP: '370',
    UV_SUPPORTED: '1', UV_CONFLICT: 'none', UV_MIN_MV: '2800', UV_MAX_MV: '3200', UV_DEFAULT_TARGET_MV: '2950',
    UV_ACTIVE: '0', UV_TARGET_EFF_MV: '2950', UV_EFF_SHUTDOWN_MV: '3400', UV_VBAT_UV_MV: '3400',
    UV_ORIG_VBAT0_MV: '3050', UV_FRESH_V0_MV: '3050', UV_FRESH_V1_MV: '2950', UV_POLICY_APPLIED: '0', UV_POLICY_WARN: '',
    PLATFORM_ROUTE: route === 'voter' ? 'voter' : route === 'a17' ? 'a17-svooc-cap-only' : 'generic-sysfs',
    SVOOC_IBUS_MA: route === 'a17' ? '8800' : '0', A17_DIRECT_READY: route === 'a17' ? '1' : '0',
    A17_STAT: '1 1420 1388', A17_FULL_GUARD: '0', A17_FULL_STAT: '0 12 3 9 0',
    GENERIC_MODE: route === 'generic' ? 'cap' : 'readonly', GENERIC_NODE: route === 'generic' ? '/sys/class/power_supply/usb/input_current_limit' : '',
    GENERIC_STOCK_MA: '5000', GENERIC_MAX_MA: '20000', GENERIC_APPLIED_MA: '4000', CFG_GENERIC_CAP_MA: '4000',
  };
  return Object.assign(d, base);
}

function makeRows(startEpoch: number, series: number, count: number, noteTag: string): { rows: string[]; points: CsvPoint[] } {
  const rows: string[] = [];
  for (let i = 0; i < count; i++) {
    const ts = startEpoch + i * 12;
    const soc = Math.min(100, 40 + Math.floor(i * 0.7));
    const vbat = 4320 + Math.floor(i * 1.2);
    const ibat = -8500 + (i % 7) * 120;
    const t01 = 330 + Math.floor(i / 6);
    const note = i === 0 ? noteTag : (i === count - 1 ? 'stock_tail' : '');
    rows.push([ts, soc, vbat, ibat, t01, 17800, 15, 9100, note].join(','));
  }
  void series;
  return { rows, points: [] };
}

export class MockBackend {
  status: KvMap;
  private extraDeleted = new Set<string>();
  constructor(route: PreviewRoute = 'voter', initial?: KvMap) {
    this.status = initial ? { ...initial } : createMockStatus(route);
    const epoch = 1767000000;
    void epoch;
  }

  private csvSessions(): Array<{ name: string; rows: number }> {
    const all = [
      { name: 'opluschargeboost-run-1767000000.csv', rows: 45 },
      { name: 'opluschargeboost-run-1766996400.csv', rows: 32 },
      { name: 'opluschargeboost-run-1766992800.csv', rows: 1 },
    ];
    return all.filter((x) => !this.extraDeleted.has(x.name));
  }

  private csvText(name: string): string {
    const epoch = Number(/opluschargeboost-run-(\d+)/.exec(name)?.[1] || 1767000000);
    const tag = this.status.PLATFORM_ROUTE === 'a17-svooc-cap-only' ? 'a17_direct' : 'ENGAGE';
    return 'ts,soc,vbat,ibat,temp,vbus,chgtype,target,note\ninit,0,0,0,0,0,0,0,series=' + (this.status.CELL_SERIES || '2') + '\n' +
      makeRows(epoch, Number(this.status.CELL_SERIES || 2), 45, tag).rows.join('\n') + '\n';
  }

  private nodesBody(): string {
    return 'FAV=PPS_CURR|1|8600\nFAV=USB_CURR|0|0\nFAV=VOOC_CURR|1|9000\nEFF=PPS_CURR|8600\nEFF=USB_CURR|500\nEFF=VOOC_CURR|9000\n';
  }

  async run(cmd: string): Promise<ExecResult> {
    const marker = ' webui ';
    const idx = cmd.indexOf(marker);
    if (idx < 0) {
      if (cmd.includes(' recon')) return { code: 0, out: 'RESULT=ok\nRECON=done\n', err: '' };
      return { code: 0, out: 'RESULT=ok\n', err: '' };
    }
    const tail = cmd.slice(idx + marker.length);
    const tokens = tail.match(/'(?:[^']|'\\'')*'|\S+/g)?.map((s) => s.replace(/^'|'$/g, '').replace(/'\\''/g, "'")) || [];
    const sub = tokens[0] || '';
    if (sub === 'status') return { code: 0, out: kvToText(this.status) + 'RESULT=ok\n', err: '' };
    if (sub === 'nodes') return { code: 0, out: 'RESULT=ok\n' + this.nodesBody(), err: '' };
    if (sub === 'adv_info') return { code: 0, out: 'RESULT=ok\nONLINE=1\nADAPTER=UFCS 11V\nADAPTER_POWER_MW=95000\nLIVE_ADAPTER_POWER_MW=91000\n---BEGIN---\nAdapter: UFCS 11V (preview)\n', err: '' };
    if (sub === 'logs') return { code: 0, out: 'RESULT=ok\nLOG_PATH=/data/adb/modules/opluschargeboost/opluschargeboost.log\n---BEGIN---\n[12:00:01] ENGAGE preview\n[12:01:00] THERMAL_ANCHOR ok\n[12:02:00] SVOOC_TR_VERIFY sample\n', err: '' };
    if (sub === 'diag') {
      const csvPart = this.csvSessions().map((s) => 'CSV=' + s.name + '|' + s.rows).join('\n');
      const logs = '[12:00:01] ENGAGE preview session\n[12:01:00] THERMAL_ANCHOR 450\n[12:02:00] WARN sample bus check\n';
      return { code: 0, out: 'RESULT=ok\n' + this.nodesBody() + (csvPart ? csvPart + '\n' : '') + '---BEGIN---\n' + logs, err: '' };
    }
    if (sub === 'csv_read') {
      const name = tokens[1] || '';
      const entry = this.csvSessions().find((s) => s.name === name);
      if (!entry) return { code: 1, out: 'RESULT=error\nCODE=not_found\n', err: '' };
      const raw = this.csvText(name).split('\n').filter((l) => l && !l.startsWith('ts,') && !l.startsWith('init,'));
      return { code: 0, out: 'RESULT=ok\nFILE=' + name + '\nCELL_SERIES=' + (this.status.CELL_SERIES || '2') + '\nROWS=' + entry.rows + '\nDURATION_S=528\nPEAK_W=82.4\nPEAK_MA=8800\nPEAK_T=36.2\nPROTO=15\n---BEGIN---\n' + raw.join('\n') + '\n', err: '' };
    }
    if (sub === 'csv_prune_empty') {
      let deleted = 0;
      for (const s of this.csvSessions()) if (s.rows <= 1 && s.name !== this.status.ACTIVE_CSV) { this.extraDeleted.add(s.name); deleted++; }
      return { code: 0, out: 'RESULT=ok\nDELETED=' + deleted + '\nSKIPPED=0\n', err: '' };
    }
    if (sub === 'csv_delete') {
      const name = tokens[1] || '';
      if (name === this.status.ACTIVE_CSV) return { code: 1, out: 'RESULT=error\nCODE=csv_in_use\n', err: '' };
      this.extraDeleted.add(name);
      return { code: 0, out: 'RESULT=ok\n', err: '' };
    }
    if (sub === 'set_conf') {
      for (const pair of tokens.slice(1)) {
        const eq = pair.indexOf('=');
        if (eq > 0) {
          const k = pair.slice(0, eq), v = pair.slice(eq + 1);
          if (k === 'UV_FORCE') continue;
          if (/^-?\d+$/.test(v)) this.status['CFG_' + k] = v;
        }
      }
      return { code: 0, out: 'RESULT=ok\nCODE=ok\nREPLUG_REQUIRED=0\n', err: '' };
    }
    if (sub === 'export') {
      return { code: 0, out: 'RESULT=ok\nCODE=ok\nPATH=/sdcard/Download/opluschargeboost/mock-export\nBYTES=12345\n', err: '' };
    }
    return { code: 0, out: 'RESULT=ok\nCODE=ok\n', err: '' };
  }
}

function kvToText(kv: KvMap): string {
  return Object.entries(kv).map(([k, v]) => k + '=' + v).join('\n') + '\n';
}

export function createMockExecutor(backend = new MockBackend()) {
  return (cmd: string) => backend.run(cmd);
}

export function buildMockCmd(sub: string, moduleDir = '/data/adb/modules/opluschargeboost'): string {
  return buildWebuiCommand([shellQuote(sub)], moduleDir);
}
