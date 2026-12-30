import type { ExecResult } from '@/lib/bridge';
import { createMockStatus } from '@/lib/mock';
import type { KvMap } from '@/lib/parsers';

export function makeExecutor(statusOverride?: Partial<KvMap>, diagRaw?: string, csvBody?: string, capture?: string[]) {
  const status: KvMap = Object.assign({}, createMockStatus('voter'), statusOverride) as KvMap;
  return async (cmd: string): Promise<ExecResult> => {
    capture?.push(cmd);
    if (cmd.endsWith(' webui status')) {
      return { code: 0, out: Object.entries({ ...status, RESULT: 'ok' }).map(([k, v]) => k + '=' + v).join('\n') + '\n', err: '' };
    }
    if (cmd.includes(' webui diag')) {
      return { code: 0, out: diagRaw ?? defaultDiag(), err: '' };
    }
    if (cmd.includes(' webui csv_read')) {
      return { code: 0, out: csvBody ?? defaultCsvRead(), err: '' };
    }
    if (cmd.includes(' webui adv_info')) return { code: 0, out: 'RESULT=ok\nONLINE=1\nADAPTER=PPS\n---BEGIN---\nadapter ok\n', err: '' };
    if (cmd.includes(' webui nodes')) return { code: 0, out: 'RESULT=ok\nFAV=PPS_CURR|1|8000\nEFF=PPS_CURR|8000\n', err: '' };
    if (cmd.includes(' webui logs')) return { code: 0, out: 'RESULT=ok\n---BEGIN---\n[log] ENGAGE ok\n[log] WARN test\n', err: '' };
    if (cmd.includes(' webui set_conf')) return { code: 0, out: 'RESULT=ok\nCODE=ok\nREPLUG_REQUIRED=0\n', err: '' };
    if (cmd.includes(' webui csv_prune_empty')) return { code: 0, out: 'RESULT=ok\nDELETED=1\nSKIPPED=0\n', err: '' };
    if (cmd.includes(' webui csv_delete')) return { code: 0, out: 'RESULT=ok\n', err: '' };
    if (cmd.includes(' webui export')) return { code: 0, out: 'RESULT=ok\nPATH=/sdcard/Download/opluschargeboost/out.zip\n', err: '' };
    return { code: 0, out: 'RESULT=ok\n', err: '' };
  };
}

export function defaultDiag(): string {
  return [
    'RESULT=ok', 'FAV=PPS_CURR|1|8600', 'EFF=PPS_CURR|8500',
    'CSV=opluschargeboost-run-1767000000.csv|3', 'CSV=opluschargeboost-run-1766990000.csv|1',
    '---BEGIN---', '[12:00:00] ENGAGE start', '[12:01:00] THERMAL_ANCHOR ok',
  ].join('\n');
}

export function defaultCsvRead(): string {
  return [
    'RESULT=ok', 'FILE=opluschargeboost-run-1767000000.csv', 'CELL_SERIES=2', 'ROWS=3', 'DURATION_S=20',
    'PEAK_W=76.8', 'PEAK_MA=8800', 'PEAK_T=33.1', 'PROTO=15',
    '---BEGIN---',
    '1767000000,50,4400,-8000,320,18000,15,9000,ENGAGE',
    '1767000010,51,4420,-8600,328,18000,15,9100,',
    '1767000020,52,4430,-8400,331,18000,15,9100,stock_tail',
  ].join('\n');
}
