import { describe, it, expect } from 'vitest';
import {
  parseKV, parseDiag, parseCsvPoints, friendlyNote, parseCsvListEntries,
  computeSessionStats, fmtDuration, validateConfBeforeSave, getPolicy, getUvInfo,
  formatCmdError, filterLogLines, VOTER_PHASE_MAP,
} from '@/lib/parsers';
import { shellQuote, isSafeDir, buildWebuiCommand, setConfCommand, resolveModuleDir } from '@/lib/bridge';

describe('parseKV and shell quoting', () => {
  it('parses head KV and body after ---BEGIN---', () => {
    const kv = parseKV('RESULT=ok\nCTL_PHASE=engaged\nNOTE=a=b=c\nnot a kv\n---BEGIN---\nline1\nline2=3\n');
    expect(kv.RESULT).toBe('ok');
    expect(kv.CTL_PHASE).toBe('engaged');
    expect(kv.NOTE).toBe('a=b=c');
    expect(kv._BODY).toContain('line1\nline2=3');
  });

  it('parseDiag keeps repeated CSV/FAV/EFF lines', () => {
    const d = parseDiag('RESULT=ok\nFAV=PPS_CURR|1|8000\nFAV=USB_CURR|0|0\nCSV=opluschargeboost-run-1000000010.csv|3\nCSV=opluschargeboost-run-1000000002.csv|1\nEFF=PPS_CURR|7900\n---BEGIN---\nlog tail');
    expect(d.csvLines).toHaveLength(2);
    expect(d.favLines).toHaveLength(2);
    expect(d.effLines).toHaveLength(1);
    expect(d.logText).toBe('log tail');
  });

  it('quotes shell arguments safely and validates module dir', () => {
    expect(shellQuote("a'b")).toBe("'a'\\''b'");
    expect(isSafeDir('/data/adb/modules/opluschargeboost')).toBe(true);
    expect(isSafeDir('/data/../etc')).toBe(false);
    expect(isSafeDir('relative/path')).toBe(false);
    expect(isSafeDir('/bad space')).toBe(false);
    const dir = resolveModuleDir({ moduleInfo: () => ({ moduleDir: '/data/adb/modules/custom_cv' }) });
    expect(dir).toBe('/data/adb/modules/custom_cv');
    const evil = resolveModuleDir({ moduleInfo: () => ({ path: '/data/../../system' }) });
    expect(evil).toBe('/data/adb/modules/opluschargeboost');
    expect(buildWebuiCommand(['status'], dir)).toBe('MODDIR=' + dir + ' ' + dir + '/bin/opluschargeboost webui status');
    expect(setConfCommand([['SVOOC_CAP_MAX', 9000]], dir)).toBe('MODDIR=' + dir + ' ' + dir + '/bin/opluschargeboost webui set_conf \'SVOOC_CAP_MAX=9000\'');
    expect(() => setConfCommand([['BAD;RM', 1]], dir)).toThrow();
  });
});

describe('csv parser and formatters', () => {
  it('parses voter, A17 and stock_tail rows with sign and temp conventions', () => {
    const rows = [
      '1767000000,50,4400,-8000,325,18000,14,9000,a17_direct',
      '1767000010,51,4410,-8200,330,18100,14,9100,a17_hold',
      '1767000020,52,4420,-500,305,5000,4,0,stock_tail',
      'bad,row,0',
    ];
    const pts = parseCsvPoints(rows, 2, 2);
    expect(pts).toHaveLength(3);
    expect(pts[0].ibat).toBe(8000); // magnitude of negative charging current
    expect(pts[0].temp).toBe(32.5);
    expect(pts[0].power).toBeCloseTo(2 * 4.4 * 8, 5);
    expect(pts[0].note).toBe('a17_direct');
    expect(pts[2].note).toBe('stock_tail');
    expect(friendlyNote('stock_tail')).toBe('原厂收尾续录');
    expect(friendlyNote('a17_direct')).toBe('SVOOC 直连限流');
    expect(friendlyNote('a17_hold')).toBe('高温释放 · 交还原厂');
    expect(friendlyNote('generic_cap')).toBe('通用限流接管');
    expect(friendlyNote('PPS_MOS_WD')).toBe('PPS 看门狗释放');
    expect(friendlyNote('adj=1 err=0')).toBe('升流调节');
    expect(friendlyNote('adj=-1 err=0')).toBe('降流调节');
    expect(friendlyNote('adj=0 err=0')).toBe('维持稳定');
    expect(VOTER_PHASE_MAP.cv_only.text).toBe('恒压调节');
  });

  it('skips integration across >60s gaps and computes stats', () => {
    const pts = parseCsvPoints([
      '1767000000,50,4000,-2000,300,5000,15,5000,ENGAGE',
      '1767000010,50,4000,-2000,300,5000,15,5000,',
      '1767000200,50,4000,-2000,300,5000,15,5000,',
    ], 2);
    const st = computeSessionStats(pts, { DURATION_S: '200', ROWS: '3' }, 'opluschargeboost-run-1767000000.csv');
    expect(st.durationSec).toBe(200);
    expect(st.energyWh).toBeCloseTo((16 * 10) / 3600, 6); // only first 10s interval integrated
    expect(st.notes).toContain('开始接管');
    expect(fmtDuration(3665)).toBe('1h 01m');
    expect(fmtDuration(75)).toBe('1m 15s');
  });

  it('parses and filters CSV list entries and auto-orders newest', () => {
    const lines = ['CSV=opluschargeboost-run-100.csv|1', 'CSV=opluschargeboost-run-300.csv|20', 'CSV=opluschargeboost-run-200.csv|15', 'CSV=evil.csv|9'];
    const filtered = parseCsvListEntries(lines, true);
    expect(filtered.visible.map((x) => x.name)).toEqual(['opluschargeboost-run-300.csv', 'opluschargeboost-run-200.csv']);
    expect(filtered.empty).toHaveLength(1);
    expect(parseCsvListEntries(lines, false).visible).toHaveLength(3);
  });
});

describe('config cross-key validation', () => {
  const baseVals = {
    UFCS_ENABLE: 1, VOOC_ENABLE: 1, PPS_ENABLE: 1,
    NIGHT_THERMAL_ENABLE: 0, NIGHT_THERMAL_START: 2300, NIGHT_THERMAL_END: 700,
    UV_UNLOCK_ENABLE: 0, UV_TARGET_MV: 2950,
    ENGAGE_MAX_TEMP: 495, ENGAGE_RESUME_TEMP: 475,
    WARN_ZONE: 4500, STOP_ZONE: 4530, SETPOINT: 4560, PPS_SETPOINT: 4480,
    VOLT_MAX: 4580, HARD_RED: 4570, FAILSAFE: 4575, FV_TARGET: 4560, FAILSAFE_RECOVER_MV: 4200,
    LADDER_HOOK_ENABLE: 1, SVOOC_CAP_MAX: 9100, GENERIC_CAP_MA: 4000,
  };
  it('accepts sane voter values and rejects cross-key violations', () => {
    const pol = getPolicy({});
    expect(validateConfBeforeSave(baseVals, pol, { route: 'voter' })).toBeNull();
    expect(validateConfBeforeSave({ ...baseVals, UFCS_ENABLE: 0, VOOC_ENABLE: 0, PPS_ENABLE: 0 }, pol, { route: 'voter' })).toMatch(/至少保留/);
    expect(validateConfBeforeSave({ ...baseVals, ENGAGE_RESUME_TEMP: 495 }, pol, { route: 'voter' })).toMatch(/RESUME_TEMP/);
    expect(validateConfBeforeSave({ ...baseVals, STOP_ZONE: 4570 }, pol, { route: 'voter' })).toMatch(/STOP_ZONE/);
    expect(validateConfBeforeSave({ ...baseVals, LADDER_HOOK_ENABLE: 0, PPS_SETPOINT: 4550 }, pol, { route: 'voter' })).toMatch(/PPS_SETPOINT/);
  });
  it('validates night window and UV range/conflict', () => {
    const pol = getPolicy({});
    expect(validateConfBeforeSave({ ...baseVals, NIGHT_THERMAL_START: 2300, NIGHT_THERMAL_END: 2300 }, pol, { touchedNightWin: true })).toMatch(/夜间/);
    const uv = getUvInfo({ UV_SUPPORTED: '1', UV_MIN_MV: '2800', UV_MAX_MV: '3000', UV_CONFLICT: 'none' });
    expect(validateConfBeforeSave({ ...baseVals, UV_UNLOCK_ENABLE: 1, UV_TARGET_MV: 2750 }, pol, { touchedUv: true, uv })).toMatch(/安全范围/);
    const uvConf = getUvInfo({ UV_SUPPORTED: '1', UV_CONFLICT: 'uv2800', UV_MIN_MV: '2800', UV_MAX_MV: '3000' });
    expect(validateConfBeforeSave({ ...baseVals, UV_UNLOCK_ENABLE: 1 }, pol, { touchedUv: true, uv: uvConf })).toMatch(/uv2800/);
  });
  it('validates generic and a17 specific bounds', () => {
    const pol = getPolicy({});
    expect(validateConfBeforeSave({ ...baseVals, GENERIC_CAP_MA: 0 }, pol, { route: 'generic' })).toBeNull();
    expect(validateConfBeforeSave({ ...baseVals, GENERIC_CAP_MA: 100 }, pol, { route: 'generic' })).toMatch(/GENERIC/);
    expect(validateConfBeforeSave({ ...baseVals, SVOOC_CAP_MAX: 13000 }, pol, { route: 'a17' })).toMatch(/SVOOC_CAP_MAX/);
  });
  it('uses dynamic device temperature ceilings and formats backend errors', () => {
    const pol = getPolicy({ POLICY_ENGAGE_MAX_TEMP: '495' });
    expect(validateConfBeforeSave({ ...baseVals, THERMAL_TARGET: 500 }, pol, { route: 'voter' })).toMatch(/目标平衡温度/);
    expect(validateConfBeforeSave({ ...baseVals, NIGHT_THERMAL_TARGET: 500 }, pol, { route: 'voter' })).toMatch(/夜间目标温度/);
    expect(validateConfBeforeSave({ ...baseVals, FULL_HOOK_MAX_TEMP: 500 }, pol, { route: 'voter' })).toMatch(/满充拦截温度/);
    expect(formatCmdError({ code: 1, err: 'invalid_temp_bounds' }, { CODE: 'invalid_temp_bounds', POLICY_ENGAGE_MAX_TEMP: '495' }, '失败')).toContain('49.5°C');
    expect(formatCmdError({ code: 1 }, { CODE: 'invalid_value', DETAIL: 'FULL_HOOK_MAX_TEMP', POLICY_ENGAGE_MAX_TEMP: '495' }, '失败')).toContain('49.5°C');
    expect(formatCmdError({ code: 1 }, { CODE: 'pps_sp_needs_ladder', POLICY_PPS_VALIDATE_MAX_MV: '4490' }, '失败')).toContain('4490mV');
  });
});

describe('log filters include new protection events', () => {
  it('keeps CP_HEADROOM/HW_TRIP/PPS_MOS_WD in events and warnings', () => {
    const log = [
      '[1] CP_HEADROOM ceiling=4200',
      '[2] HW_TRIP cut',
      '[3] PPS_MOS_WD release',
      '[4] random unrelated line',
    ].join('\n');
    const events = filterLogLines(log, 'events');
    expect(events).toHaveLength(3);
    const warn = filterLogLines(log, 'warn');
    expect(warn).toHaveLength(3);
    expect(warn.join('\n')).not.toContain('random unrelated');
  });
});

describe('active session protection in list parser', () => {
  it('pins ACTIVE_CSV first and never hides it as empty', () => {
    const lines = ['CSV=opluschargeboost-run-200.csv|2', 'CSV=opluschargeboost-run-201.csv|1'];
    const res = parseCsvListEntries(lines, true, 'opluschargeboost-run-201.csv');
    expect(res.visible[0].name).toBe('opluschargeboost-run-201.csv');
    expect(res.visible.length).toBe(2);
    expect(res.empty.map((e) => e.name)).toEqual([]);
  });
  it('excludes inactive 1-row sessions when filter is on', () => {
    const lines = ['CSV=opluschargeboost-run-201.csv|1', 'CSV=opluschargeboost-run-202.csv|0'];
    const res = parseCsvListEntries(lines, true, 'opluschargeboost-run-201.csv');
    expect(res.visible.map((x) => x.name)).toEqual(['opluschargeboost-run-201.csv']);
    expect(res.empty.length).toBe(1);
  });
});
