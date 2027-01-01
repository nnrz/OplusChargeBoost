export type KvMap = Record<string, string>;
export const CSV_NAME_RE = /^opluschargeboost-run-[0-9]{1,20}\.csv(\.gz)?$/;

export interface ParsedDiag { kv: KvMap; csvLines: string[]; favLines: string[]; effLines: string[]; logText: string; body: string; }

export function num(v: unknown, fallback = 0): number {
  if (v === '' || v === null || v === undefined) return fallback;
  const n = Number(v);
  return Number.isFinite(n) ? n : fallback;
}

export function parseKV(text: string): KvMap {
  const out: KvMap = {};
  const str = String(text || '');
  const lines = str.split(/\r?\n/);
  let inBody = false;
  const bodyLines: string[] = [];
  for (const line of lines) {
    if (!inBody && line.trim() === '---BEGIN---') { inBody = true; continue; }
    if (inBody) { bodyLines.push(line); continue; }
    const eq = line.indexOf('=');
    if (eq <= 0) continue;
    const k = line.slice(0, eq).trim();
    if (!/^[A-Z][A-Z0-9_]*$/.test(k)) continue;
    out[k] = line.slice(eq + 1).trim();
  }
  if (inBody) out._BODY = bodyLines.join('\n');
  return out;
}

export function parseDiag(raw: string): ParsedDiag {
  const text = String(raw || '');
  const lines = text.split(/\r?\n/);
  const bodyIdx = lines.findIndex((l) => l.trim() === '---BEGIN---');
  const headLines = bodyIdx >= 0 ? lines.slice(0, bodyIdx) : lines;
  const bodyLines = bodyIdx >= 0 ? lines.slice(bodyIdx + 1) : [];
  const kv: KvMap = {};
  const csvLines: string[] = [], favLines: string[] = [], effLines: string[] = [];
  for (const line of headLines) {
    if (line.startsWith('CSV=')) csvLines.push(line);
    else if (line.startsWith('FAV=')) favLines.push(line);
    else if (line.startsWith('EFF=')) effLines.push(line);
    const eq = line.indexOf('=');
    if (eq > 0) { const k = line.slice(0, eq).trim(); if (/^[A-Z][A-Z0-9_]*$/.test(k)) kv[k] = line.slice(eq + 1).trim(); }
  }
  return { kv, csvLines, favLines, effLines, logText: bodyLines.join('\n'), body: bodyLines.join('\n') };
}

export function isCmdOk(res: { code: number } | null | undefined, kv: KvMap): boolean {
  return !!res && res.code === 0 && kv.RESULT === 'ok';
}

export function isValidCsvName(name: unknown): name is string {
  return typeof name === 'string' && CSV_NAME_RE.test(name);
}

export interface CsvEntry { name: string; rows: number; }

export function parseCsvListLines(input: string | string[]): { all: CsvEntry[]; rowsOf: Map<string, number> } {
  const lines = Array.isArray(input) ? input : String(input || '').split(/\r?\n/);
  const all: CsvEntry[] = [];
  const rowsOf = new Map<string, number>();
  for (const line of lines) {
    if (!line.startsWith('CSV=')) continue;
    const parts = line.slice(4).split('|');
    const name = parts[0]?.trim();
    const rows = Math.max(0, Math.round(num(parts[1], 0)));
    if (!isValidCsvName(name)) continue;
    all.push({ name, rows });
    rowsOf.set(name, rows);
  }
  return { all, rowsOf };
}

export function csvEpoch(name: string): number {
  const m = /^opluschargeboost-run-(\d{1,20})/.exec(name);
  return m ? Number(m[1]) : 0;
}

export function parseCsvListEntries(csvLines: string[], filterEmptyCsv = true, activeCsv = '') {
  const { all } = parseCsvListLines(csvLines);
  const sorted = [...all].sort((a, b) => csvEpoch(b.name) - csvEpoch(a.name));
  // The currently recording session is NEVER treated as a disposable empty session.
  const empty = sorted.filter((x) => x.rows <= 1 && x.name !== activeCsv);
  const filtered = filterEmptyCsv ? sorted.filter((x) => x.rows > 1 || x.name === activeCsv) : sorted;
  // Always pin the live recording session first so the user sees charging in real time.
  const activeEntry = activeCsv ? all.find((x) => x.name === activeCsv) : undefined;
  const visible = activeEntry
    ? [activeEntry, ...filtered.filter((x) => x.name !== activeCsv)]
    : filtered;
  return { all: sorted, visible, empty };
}

export interface CsvPoint {
  ts: number; soc: number; vbat: number; ibat: number; temp: number; vbus: number;
  chgtype: string; target: number; note: string; power: number;
}

export function parseCsvPoints(rows: string[], cellSeries: number, fallbackSeries = 2): CsvPoint[] {
  const series = cellSeries === 1 || cellSeries === 2 ? cellSeries : (fallbackSeries === 1 ? 1 : 2);
  const out: CsvPoint[] = [];
  for (const row of rows) {
    if (!row || row.startsWith('init,')) continue;
    const c = row.split(',');
    const s0 = (c[0] || '').trim(), s1 = (c[1] || '').trim(), s2 = (c[2] || '').trim();
    if (!/^[0-9]+(\.[0-9]+)?$/.test(s0) || !/^[0-9]+$/.test(s1) || !/^[0-9]+$/.test(s2)) continue;
    if (Number(s2) <= 0) continue;
    const vb = num(c[2], 0);
    const ib = Math.abs(num(c[3], 0));
    out.push({
      ts: num(c[0], 0), soc: num(c[1], 0), vbat: vb, ibat: ib,
      temp: num(c[4], 0) / 10, vbus: num(c[5], 0), chgtype: String(c[6] || '').trim(),
      target: num(c[7], 0), note: c.length > 8 ? c.slice(8).join(',').trim() : '',
      power: (series * vb * ib) / 1000000,
    });
  }
  return out;
}

const NOTE_MAP: Record<string, string> = {
  stock: '原厂供电续录', stock_tail: '原厂收尾续录',
  a17_direct: 'SVOOC 直连限流', a17_hold: '高温释放 · 交还原厂', a17_wait: '直连钩子等待中',
  generic_cap: '通用限流接管', generic_hold: '通用限流高温释放', generic_readonly: '通用只读监控',
  ENGAGE: '开始接管', REENGAGE: '重新接管', 'RE-ENGAGE': '重新接管',
  CV_ONLY: '进入恒压区', TIMER_START: '开始 Timer Reset', TIMER_DONE: 'Timer Reset 完成',
  HIGH_TEMP_RELEASE: '高温退回原厂', HIGH_TEMP_HOLD: '高温保持', HIGH_TEMP_RESUME: '高温恢复',
  LOW_TEMP_RELEASE: '低温退回原厂', BUS_DROP: '掉 5V 释放', FAILSAFE: 'FAILSAFE 过压锁存',
  PPS_MOS_WD: 'PPS 看门狗释放',
  HARD_RED: '硬红线降流', EMERG: '急降保护', TERMINATE: '满充终止',
  FAILSAFE_BREAKER: '过压熔断交还原厂',
};

export function friendlyNote(note: string): string {
  const raw = String(note || '').trim();
  if (!raw) return '';
  if (NOTE_MAP[raw]) return NOTE_MAP[raw];
  for (const k of Object.keys(NOTE_MAP)) {
    if (raw.startsWith(k) && (raw.length === k.length || /[\s:(]/.test(raw.charAt(k.length)))) return NOTE_MAP[k];
  }
  const mAdsp = /^adsp_assist\s+ceil=(\d+)/.exec(raw);
  if (mAdsp) return 'ADSP 温控上限 ' + mAdsp[1] + ' mA';
  const mAdj = /adj=(-?\d+)/.exec(raw);
  const mErr = /err=(-?\d+)/.exec(raw);
  if (mAdj) {
    const aNum = Number(mAdj[1]);
    if (aNum === 1) return '升流调节';
    if (aNum === -1) return '降流调节';
    if (aNum === 0) return '维持稳定';
    return '每拍调整 ' + (aNum > 0 ? '+' : '') + aNum + '%';
  }
  if (mErr) return '电压误差 ' + mErr[1] + ' mV';
  return raw;
}

export interface SessionStats {
  startEpoch: number; startClock: string; durationSec: number; durationLabel: string;
  count: number; peakW: number; peakMa: number; peakTemp: number;
  energyWh: number; capacityAh: number; notes: string[];
}

export function computeSessionStats(points: CsvPoint[], kv: KvMap, filename: string): SessionStats {
  let peakW = 0, peakMa = 0, peakTemp = -Infinity;
  let wh = 0, ah = 0;
  for (let i = 0; i < points.length; i++) {
    const p = points[i];
    if (p.power > peakW) peakW = p.power;
    if (p.ibat > peakMa) peakMa = p.ibat;
    if (p.temp > peakTemp) peakTemp = p.temp;
    if (i > 0) {
      const prev = points[i - 1];
      const dt = p.ts - prev.ts;
      if (dt > 0 && dt <= 60) {
        wh += ((p.power + prev.power) * 0.5) * dt / 3600;
        ah += ((p.ibat + prev.ibat) * 0.5) * dt / 3_600_000;
      }
    }
  }
  const span = points.length > 1 ? Math.max(0, points[points.length - 1].ts - points[0].ts) : 0;
  const dur = kv.DURATION_S !== undefined ? num(kv.DURATION_S, span) : span;
  const fileEpoch = csvEpoch(filename);
  const startEpoch = fileEpoch || (points[0]?.ts ?? 0);
  const notes: string[] = [];
  for (const p of points) { const n = friendlyNote(p.note); if (n && !notes.includes(n)) notes.push(n); }
  return {
    startEpoch, startClock: fmtClock(startEpoch, true), durationSec: dur, durationLabel: fmtDuration(dur),
    count: kv.ROWS !== undefined ? num(kv.ROWS, points.length) : points.length,
    peakW: Math.max(peakW, num(kv.PEAK_W, 0)), peakMa: Math.max(peakMa, num(kv.PEAK_MA, 0)),
    peakTemp: Math.max(Number.isFinite(peakTemp) ? peakTemp : 0, num(kv.PEAK_T, 0)),
    energyWh: wh, capacityAh: ah, notes,
  };
}

export function fmtDuration(sec: number): string {
  const s = Math.max(0, Math.round(Number(sec) || 0));
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60;
  const pad = (n: number) => (n < 10 ? '0' : '') + n;
  if (h > 0) return h + 'h ' + pad(m) + 'm';
  if (m > 0) return m + 'm ' + pad(r) + 's';
  return r + 's';
}

export function fmtClock(tsSec: number, withDate = false): string {
  const t = Number(tsSec);
  if (!Number.isFinite(t) || t <= 0) return '—';
  if (t < 1000000000) return fmtDuration(Math.round(t));
  const d = new Date(t * 1000);
  if (Number.isNaN(d.getTime())) return '—';
  const pad = (n: number) => (n < 10 ? '0' : '') + n;
  const hm = pad(d.getHours()) + ':' + pad(d.getMinutes()) + ':' + pad(d.getSeconds());
  return withDate ? pad(d.getMonth() + 1) + '-' + pad(d.getDate()) + ' ' + hm : hm;
}

export const PROTO_MAP: Record<string, string> = {
  '0': '未接入', '1': 'USB SDP', '2': 'USB CDP', '4': 'DCP 5V', '5': 'VOOC/SVOOC',
  '6': 'PD (不接管)', '8': 'PPS', '13': 'VOOC', '14': 'SVOOC', '15': 'UFCS',
};

export type PhaseTone = 'success' | 'warning' | 'danger' | 'neutral' | 'info';
export const VOTER_PHASE_MAP: Record<string, { text: string; tone: PhaseTone }> = {
  engaged: { text: '模块接管', tone: 'success' }, cv_only: { text: '恒压调节', tone: 'info' },
  adsp_assist: { text: 'ADSP 温控解限', tone: 'success' }, terminated: { text: '满充待拔线', tone: 'success' },
  done_full: { text: '满充待拔线', tone: 'success' }, waiting_plug: { text: '等待插电', tone: 'neutral' },
  boot_delay: { text: '启动缓冲', tone: 'warning' }, hard_red: { text: '红线降流', tone: 'warning' },
  emerg: { text: '急降保护', tone: 'danger' }, bus_drop: { text: '掉 5V 释放', tone: 'warning' },
  drop_latched: { text: '掉 5V 熔断', tone: 'danger' }, high_temp: { text: '高温交还原厂', tone: 'warning' },
  low_temp: { text: '低温交还原厂', tone: 'warning' }, bypass: { text: '系统旁路供电', tone: 'info' },
  unsupported: { text: '原厂供电 (未接管)', tone: 'neutral' }, no_cap: { text: '功率未识别 (未接管)', tone: 'neutral' },
  failsafe: { text: 'FAILSAFE 锁存', tone: 'danger' }, failsafe_latched: { text: '过压熔断 (原厂)', tone: 'danger' },
  stopped: { text: '服务已停用', tone: 'danger' }, waiting_hv: { text: '5V 原厂涓流 (未升压)', tone: 'neutral' },
  idle: { text: '待机', tone: 'neutral' },
};

export function a17PhaseInfo(phase: string): { text: string; tone: PhaseTone } {
  switch (phase) {
    case 'a17_direct': return { text: 'SVOOC 直连限流', tone: 'success' };
    case 'a17_hold': return { text: '高温释放 · 交还原厂', tone: 'warning' };
    case 'a17_wait': return { text: '直连钩子等待中', tone: 'warning' };
    case 'stopped': return { text: '服务已停用', tone: 'danger' };
    default: return { text: phase || '状态未知', tone: 'neutral' };
  }
}

export function genericPhaseInfo(phase: string): { text: string; tone: PhaseTone } {
  switch (phase) {
    case 'generic_cap': return { text: '通用限流生效中', tone: 'success' };
    case 'generic_hold': return { text: '高温释放 · 交还原厂', tone: 'warning' };
    case 'generic_readonly': return { text: '只读监控中', tone: 'info' };
    case 'stopped': return { text: '服务已停用', tone: 'danger' };
    default: return { text: phase || '状态未知', tone: 'neutral' };
  }
}

export function parseA17Stat(raw: string | undefined) {
  const parts = String(raw || '').trim().split(/\s+/);
  const valid = parts.length >= 3 && parts.slice(0, 3).every((p) => /^\d+$/.test(p));
  if (!valid) return { valid: false, ok: false, seen: 0, capped: 0 };
  return { valid: true, ok: parts[0] === '1', seen: Number(parts[1]), capped: Number(parts[2]) };
}

export function parseA17FullStat(raw: string | undefined) {
  const parts = String(raw || '').trim().split(/\s+/);
  const valid = parts.length === 5 && parts.every((p) => /^-?\d+$/.test(p));
  if (!valid) return { valid: false, ok: -1, seen: 0, suppressed: 0, passed: 0, armed: 0 };
  return { valid: true, ok: Number(parts[0]), seen: Number(parts[1]), suppressed: Number(parts[2]), passed: Number(parts[3]), armed: Number(parts[4]) };
}

export interface PolicyInfo { fvDefault: number; ppsClamp: number; ppsValMax: number; capMax: number; engageMaxTemp: number; }
export function getPolicy(d: KvMap): PolicyInfo {
  const fvDefault = num(d.POLICY_FV_DEFAULT, 4560);
  const ppsClamp = num(d.POLICY_PPS_CLAMP_MV, 4480);
  const ppsValMax = num(d.POLICY_PPS_VALIDATE_MAX_MV, Math.min(ppsClamp + 10, 4550));
  const capMax = num(d.POLICY_UFCS_CAP_MAX, 9100);
  const engageMaxTemp = num(d.POLICY_ENGAGE_MAX_TEMP, 495);
  return { fvDefault, ppsClamp, ppsValMax, capMax, engageMaxTemp };
}

export function getUvInfo(d: KvMap) {
  const conflict = String(d.UV_CONFLICT || 'none').trim() || 'none';
  const supported = d.UV_SUPPORTED === '1' && conflict === 'none';
  const minMv = num(d.UV_MIN_MV, 0), maxMv = num(d.UV_MAX_MV, 0);
  return {
    supported, conflict, minMv, maxMv,
    active: supported && d.UV_ACTIVE === '1',
    defaultTarget: num(d.UV_DEFAULT_TARGET_MV, 0), targetEff: num(d.UV_TARGET_EFF_MV, 0),
    effShutdown: num(d.UV_EFF_SHUTDOWN_MV, 0), origVbat0: num(d.UV_ORIG_VBAT0_MV, 0),
    freshV0: num(d.UV_FRESH_V0_MV, 0), vbatUv: num(d.UV_VBAT_UV_MV, 0),
    policyApplied: d.UV_POLICY_APPLIED === '1', policyWarn: String(d.UV_POLICY_WARN || '').trim(),
    cfgEnable: d.CFG_UV_UNLOCK_ENABLE === '1', cfgTarget: Math.round(num(d.CFG_UV_TARGET_MV, 0)),
    cfgNoSuperPs: d.CFG_UV_NO_SUPER_PS !== '0',
    reason: String(d.UV_UNSUPPORTED_REASON || 'no_ddrc_table').trim(),
  };
}

export function describeUvStatus(d: KvMap): { pill: string; desc: string; tone: 'success' | 'warning' | 'info' | 'neutral' } {
  const uv = getUvInfo(d);
  if (uv.conflict !== 'none') return { pill: '与 ' + uv.conflict + ' 冲突停用', desc: '检测到独立解容模块 ' + uv.conflict + ' 已启用，当前功能已自动停用避免冲突', tone: 'warning' };
  if (!uv.supported) return { pill: uv.reason === 'no_votable' ? '缺少控制节点' : '非硅碳不支持', desc: uv.reason === 'no_votable' ? '当前系统缺少关机电压控制节点，不支持此功能' : '当前机型未检测到硅碳电池欠压表，出于安全已禁止启用', tone: 'neutral' };
  const orig = uv.origVbat0 > 0 ? '原厂 ' + uv.origVbat0 + 'mV' : '出厂基准 ' + uv.freshV0 + 'mV';
  if (uv.active) return { pill: '已生效 ' + (uv.effShutdown || uv.targetEff || uv.defaultTarget) + 'mV', desc: '已下调软件欠压关机门槛 · ' + orig, tone: 'success' };
  if (uv.cfgEnable) return { pill: '待服务同步', desc: '已设为 ' + (uv.targetEff || uv.defaultTarget) + 'mV，将在服务同步后生效 · ' + orig, tone: 'info' };
  return { pill: '原厂默认', desc: '下调软件欠压关机门槛 · 安全范围 ' + uv.minMv + '–' + uv.maxMv + 'mV · ' + orig, tone: 'neutral' };
}

const ERR_MAP: Record<string, string> = {
  opluschargeboost_not_loaded: 'opluschargeboost 内核模块未加载', invalid_temp_bounds: '高温退回阈值无效',
  invalid_value: '参数超出安全校验范围，请检查输入', fv_lt_setpoint: 'FV 节点上限 FV_TARGET 不能小于恒压目标 SETPOINT',
  pps_sp_needs_ladder: '关闭阶梯钩子前，请先将 PPS_SETPOINT 降至安全上限以下', write_failed: '写入配置或节点失败',
  lock_busy: '配置文件正被占用，请稍后重试', not_found: '目标文件不存在', invalid_filename: '无效的记录文件名',
  csv_in_use: '当前记录正在写入中，请先停止充电接管后再删除', delete_failed: '删除记录文件失败',
  mkdir_failed: '创建 Download 导出目录失败', copy_failed: '导出复制失败', no_ksu: '未检测到 KernelSU WebUI 环境',
  unknown_key: '未知配置键名', invalid_arg: '命令参数无效', unknown_cmd: '未知后端命令',
  service_start_failed: '启动控制服务失败，请查看运行日志', all_protocols_disabled: '至少保留一种快充协议，不能同时关闭',
  use_set_conf: '请通过配置开关修改内核钩子，禁止直接启用内核节点', controller_running: '充电中请先停止接管',
};

export function formatCmdError(res: { code: number; err?: string } | null, kv: KvMap, fallbackMsg: string): string {
  const code = (kv && (kv.CODE || kv.ERR)) || (res?.err && res.code !== 0 ? res.err : '') || '';
  let base = ERR_MAP[code] || (fallbackMsg + (code ? ': ' + code : '') + (res && res.code !== 0 ? ' (exit=' + res.code + ')' : ''));
  const pol = getPolicy(kv);
  if (code === 'invalid_temp_bounds') {
    base = '高温退回阈值无效：需满足 30°C ≤ 恢复 < 退回 ≤ ' + (pol.engageMaxTemp / 10).toFixed(1) + '°C';
  }
  if (code === 'invalid_value' && kv && kv.DETAIL === 'FULL_HOOK_MAX_TEMP') {
    base = '满充拦截温度需在 30.0 – ' + (pol.engageMaxTemp / 10).toFixed(1) + '°C 范围内';
  }
  if (code === 'pps_sp_needs_ladder') {
    base = '关闭阶梯钩子前，请先将 PPS_SETPOINT 降至 ≤' + pol.ppsValMax + 'mV';
  }
  if (code === 'timeout' || (res && res.code === -2)) base = '命令执行超时，请稍后重试';
  if (kv.DETAIL) base += ' (' + kv.DETAIL + ')';
  return base;
}

export function formatHhmm(v: unknown, fallback = 2300): string {
  let n = Math.round(num(v, fallback));
  if (!Number.isFinite(n) || n < 0 || n > 2359 || (n % 100) >= 60) n = fallback;
  const hh = Math.floor(n / 100), mm = n % 100;
  const pad = (x: number) => (x < 10 ? '0' : '') + x;
  return pad(hh) + ':' + pad(mm);
}
export function parseHhmmToInt(str: string, fallback: number): number {
  const m = /^(\d{1,2}):(\d{2})$/.exec(String(str || '').trim());
  if (!m) return fallback;
  const h = Number(m[1]), mi = Number(m[2]);
  if (h > 23 || mi > 59) return fallback;
  return h * 100 + mi;
}

export function validateConfBeforeSave(
  vals: Record<string, number>, pol: PolicyInfo,
  opts: { touchedNightWin?: boolean; touchedUv?: boolean; uv?: ReturnType<typeof getUvInfo>; route?: 'voter' | 'a17' | 'generic' } = {},
): string | null {
  const route = opts.route || 'voter';
  if (vals.NIGHT_THERMAL_START === vals.NIGHT_THERMAL_END && (vals.NIGHT_THERMAL_ENABLE === 1 || opts.touchedNightWin)) {
    return '夜间温控开始时间与结束时间不能相同';
  }
  if (opts.touchedUv && opts.uv) {
    if (vals.UV_UNLOCK_ENABLE === 1) {
      if (opts.uv.conflict && opts.uv.conflict !== 'none') return '检测到独立解容模块 (' + opts.uv.conflict + ') 已启用，当前功能已自动停用';
      if (!opts.uv.supported) return '当前设备不支持 Mode A1 解容或缺少节点';
    }
    if (opts.uv.supported && vals.UV_TARGET_MV > 0 && (vals.UV_TARGET_MV < opts.uv.minMv || vals.UV_TARGET_MV > opts.uv.maxMv)) {
      return '目标关机电压需在本机安全范围 ' + opts.uv.minMv + '–' + opts.uv.maxMv + 'mV 内';
    }
  }
  if (route === 'voter' && vals.UFCS_ENABLE === 0 && vals.VOOC_ENABLE === 0 && vals.PPS_ENABLE === 0) {
    return '至少保留一种快充协议，不能同时关闭 UFCS / VOOC / PPS';
  }
  if (vals.ENGAGE_RESUME_TEMP >= vals.ENGAGE_MAX_TEMP) return '恢复阈值 RESUME_TEMP 必须小于退回阈值 MAX_TEMP';
  if (vals.ENGAGE_RESUME_TEMP < 300 || vals.ENGAGE_MAX_TEMP > pol.engageMaxTemp) return '温度阈值超出安全范围 (需 30.0°C ≤ 恢复 < 退回 ≤ ' + (pol.engageMaxTemp / 10).toFixed(1) + '°C)';
  if (vals.THERMAL_TARGET !== undefined && vals.THERMAL_TARGET > pol.engageMaxTemp) {
    return '目标平衡温度不能大于当前机型上限 ' + (pol.engageMaxTemp / 10).toFixed(1) + '°C';
  }
  if (vals.NIGHT_THERMAL_TARGET !== undefined && vals.NIGHT_THERMAL_TARGET > pol.engageMaxTemp) {
    return '夜间目标温度不能大于当前机型上限 ' + (pol.engageMaxTemp / 10).toFixed(1) + '°C';
  }
  if (vals.FULL_HOOK_MAX_TEMP !== undefined && vals.FULL_HOOK_MAX_TEMP > pol.engageMaxTemp) {
    return '满充拦截温度不能大于当前机型上限 ' + (pol.engageMaxTemp / 10).toFixed(1) + '°C';
  }
  if (route === 'generic') {
    const cap = vals.GENERIC_CAP_MA;
    if (!(cap === 0 || (cap >= 300 && cap <= 20000))) return 'GENERIC_CAP_MA 通用限流上限需为 0 (关闭) 或 300–20000 mA';
    return null;
  }
  if (route === 'a17') {
    if (vals.SVOOC_CAP_MAX < 500 || vals.SVOOC_CAP_MAX > 12700) return 'SVOOC_CAP_MAX 需在 500–12700 mA 之间';
    return null;
  }
  if (vals.WARN_ZONE >= vals.STOP_ZONE) return '慢升区 WARN_ZONE 必须小于停升区 STOP_ZONE';
  if (vals.STOP_ZONE >= vals.SETPOINT) return '停升区 STOP_ZONE 必须小于目标 SETPOINT';
  if (vals.SETPOINT >= vals.HARD_RED) return '目标 SETPOINT 必须小于硬红线 HARD_RED';
  if (vals.HARD_RED >= vals.FAILSAFE) return '硬红线 HARD_RED 必须小于锁存线 FAILSAFE';
  if (vals.VOLT_MAX < vals.SETPOINT) return '急降阈值 VOLT_MAX 不能小于目标 SETPOINT';
  if (vals.FV_TARGET < vals.SETPOINT) return 'FV 节点上限 FV_TARGET 不能小于目标 SETPOINT';
  if (vals.FAILSAFE_RECOVER_MV > vals.WARN_ZONE) return '解锁电压 FAILSAFE_RECOVER_MV 不能大于慢升区 WARN_ZONE';
  if (vals.LADDER_HOOK_ENABLE === 0 && vals.PPS_SETPOINT > pol.ppsValMax) return '阶梯钩子关闭时 PPS_SETPOINT 不能大于 ' + pol.ppsValMax + 'mV';
  return null;
}

export function filterLogLines(rawLogs: string, filter: 'all' | 'events' | 'warn', search = ''): string[] {
  const lines = String(rawLogs || '').split(/\r?\n/).filter(Boolean);
  const q = search.trim().toLowerCase();
  return lines.filter((l) => {
    if (filter === 'events' && !/ENGAGE|RE-ENGAGE|CAP |HIGH_TEMP_RELEASE|HIGH_TEMP_HOLD|HIGH_TEMP_BOOT_HOLD|HIGH_TEMP_RESUME|LOW_TEMP_RELEASE|LOW_TEMP_HOLD|LOW_TEMP_RESUME|HIGH_R_MODE|KERNEL_SAFETY|TFG_PROTECT|CP_HEADROOM|HW_TRIP|PPS_MOS_WD|ADSP_VOOC_ASSIST|TIMER_RESET|TR_VERIFY|TR_LATCH|PPS_FLOOR_RELIEF|PPS_UNLOCK_55W|TERMINATE|DONE_FULL_RESUME|WARM_HOOK|FULL_HOOK|LADDER_HOOK|LADDER_MV|PDO_HOOK|SVOOC_FULL_HOOK|SVOOC_WARM_HOOK|PLC_BYPASS|PLC_RESUME|SHELL_INJECT|BYPASS_FORCE_BUCK|BUS_DROP|DROP_RESET|DROP_DECAY|FAILSAFE|HARD_RED|EMERG|PROTO_SWITCH|PROTO_LOST|UFCS_ENABLE|VOOC_ENABLE|PPS_ENABLE|ALL_PROTOCOLS_DISABLED|NIGHT_THERMAL|THERMAL_ANCHOR|THERMAL_RECOVER|ADV_CAPTURE|STOP_AND_CLEAR|CONTROLLER_PANIC|A17_|GENERIC_|start /i.test(l)) return false;
    if (filter === 'warn' && !/FAILSAFE|HARD_RED|EMERG|CP_HEADROOM|HW_TRIP|PPS_MOS_WD|BUS_DROP|DROP_GATE|drop limit|HIGH_TEMP_RELEASE|HIGH_TEMP_HOLD|HIGH_TEMP_BOOT_HOLD|LOW_TEMP_RELEASE|LOW_TEMP_HOLD|HIGH_R_MODE|IR_DROP_HOLD|KERNEL_SAFETY|TFG_PROTECT|ADSP_VOOC_ASSIST_RELEASE|LADDER_HOOK_DEAD|PPS_UNLOCK_55W_CANARY|ALL_PROTOCOLS_DISABLED|STOP_AND_CLEAR|CONTROLLER_PANIC|PANIC|FAIL|ERROR|MISSING|REPLUG|RELEASE_ALL|CLEANUP|PROTO_LOST|TR_LATCH|SVOOC_TR_LATCH|TIMER_RESET_GRACE_EXPIRED|A17_|GENERIC_/i.test(l)) return false;
    if (q && !l.toLowerCase().includes(q)) return false;
    return true;
  });
}
