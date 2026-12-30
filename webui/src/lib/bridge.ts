export interface ExecResult { code: number; out: string; err: string; }
export const DEFAULT_MODULE_DIR = '/data/adb/modules/opluschargeboost';
export const OP_TIMEOUT_MS = 25000;

type KsuLike = {
  exec?: (...args: unknown[]) => unknown;
  spawn?: (...args: unknown[]) => unknown;
  moduleInfo?: () => unknown;
};

export function isSafeDir(dir: unknown): dir is string {
  return typeof dir === 'string' && dir.length > 0 && dir.length <= 200 &&
    dir.charAt(0) === '/' && dir.indexOf('..') < 0 && /^\/[A-Za-z0-9_./-]+$/.test(dir);
}

export function resolveModuleDir(ksuArg?: KsuLike | null): string {
  const root = typeof window !== 'undefined' ? (window as unknown as Record<string, unknown>) : {};
  const ksu = ksuArg !== undefined ? ksuArg : (root.ksu as KsuLike | undefined);
  let dir = '';
  try {
    if (ksu && typeof ksu.moduleInfo === 'function') {
      const info = ksu.moduleInfo();
      if (info && typeof info === 'object') {
        const rec = info as Record<string, unknown>;
        dir = String(rec.moduleDir || rec.dir || rec.path || '');
      } else if (typeof info === 'string') {
        const m = /"moduleDir"\s*:\s*"([^"]+)"/.exec(info);
        dir = m ? m[1] : info;
      }
    }
  } catch { dir = ''; }
  return isSafeDir(dir) ? dir : DEFAULT_MODULE_DIR;
}

export function shellQuote(value: string): string {
  return "'" + String(value).replace(/'/g, "'\\''") + "'";
}

export function buildWebuiCommand(subArgs: string[], moduleDir?: string): string {
  const dir = moduleDir && isSafeDir(moduleDir) ? moduleDir : resolveModuleDir();
  return 'MODDIR=' + dir + ' ' + dir + '/bin/opluschargeboost webui ' + subArgs.join(' ');
}

export function buildBinCommand(subArgs: string[], moduleDir?: string): string {
  const dir = moduleDir && isSafeDir(moduleDir) ? moduleDir : resolveModuleDir();
  return 'MODDIR=' + dir + ' ' + dir + '/bin/opluschargeboost ' + subArgs.join(' ');
}

export function setConfCommand(pairs: Array<[string, number]>, moduleDir?: string): string {
  const args = pairs.map(([k, v]) => {
    if (!/^[A-Z][A-Z0-9_]*$/.test(k)) throw new Error('invalid config key: ' + k);
    if (!Number.isInteger(v)) throw new Error('non-integer config value for ' + k);
    return shellQuote(k + '=' + String(v));
  });
  return buildWebuiCommand(['set_conf', ...args], moduleDir);
}

export function hasKsuBridge(): boolean {
  if (typeof window === 'undefined') return false;
  const ksu = (window as unknown as Record<string, unknown>).ksu as KsuLike | undefined;
  return !!(ksu && (typeof ksu.exec === 'function' || typeof ksu.spawn === 'function'));
}

let cbSeq = 0;
function toCode(v: unknown): number {
  if (v === null || v === undefined || v === '') return -1;
  const n = Number(v);
  return Number.isFinite(n) ? n : -1;
}
function execViaSpawn(ksu: KsuLike, root: Record<string, unknown>, cmd: string, timeoutMs: number): Promise<ExecResult> {
  return new Promise<ExecResult>((resolve) => {
    const name = '__opluschargeboost_sp_' + (++cbSeq) + '_' + Date.now();
    let done = false;
    const outLines: string[] = [];
    const errLines: string[] = [];
    const finish = (code: unknown, out?: unknown, err?: unknown) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      try { delete root[name]; } catch { root[name] = undefined; }
      const numCode = (code === null || code === undefined || code === '') ? -1 : toCode(code);
      resolve({
        code: numCode,
        out: out !== undefined ? String(out ?? '') : outLines.join('\n'),
        err: err !== undefined ? String(err ?? '') : errLines.join('\n'),
      });
    };
    const timer = setTimeout(() => finish(-2, outLines.join('\n'), 'timeout'), timeoutMs);
    root[name] = {
      stdout: { emit: (ev: string, data: unknown) => { if (ev === 'data' && data != null) outLines.push(String(data)); } },
      stderr: { emit: (ev: string, data: unknown) => { if (ev === 'data' && data != null) errLines.push(String(data)); } },
      emit: (ev: string, arg: unknown) => {
        if (ev === 'exit') finish(arg, outLines.join('\n'), errLines.join('\n'));
        else if (ev === 'error') finish(-1, undefined, String(arg || 'spawn_error'));
      },
    };
    // NOTE: KernelSU spawn is asynchronous and returns a pid (number). Never treat
    // the return value of spawn as a command exit result; only the emitter callback
    // emits exit/error. This also avoids ksu.exec blocking the WebView main thread.
    try {
      ksu.spawn!(cmd, '[]', '{}', name);
    } catch (e) {
      finish(-1, '', String((e as Error)?.message || e));
    }
  });
}

export function execAsync(cmd: string, timeoutMs = OP_TIMEOUT_MS): Promise<ExecResult> {
  const root = window as unknown as Record<string, unknown>;
  const ksu = root.ksu as KsuLike | undefined;
  if (!ksu || (typeof ksu.spawn !== 'function' && typeof ksu.exec !== 'function')) {
    return Promise.resolve({ code: -1, out: '', err: 'no_ksu' });
  }
  if (typeof ksu.spawn === 'function') return execViaSpawn(ksu, root, cmd, timeoutMs);

  return new Promise<ExecResult>((resolve) => {
    const name = '__opluschargeboost_cb_' + (++cbSeq) + '_' + Date.now();
    let done = false;
    const finish = (code: unknown, out?: unknown, err?: unknown) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      try { delete root[name]; } catch { root[name] = undefined; }
      resolve({ code: code === undefined ? 0 : toCode(code), out: out == null ? '' : String(out), err: err == null ? '' : String(err) });
    };
    const timer = setTimeout(() => finish(-2, '', 'timeout'), timeoutMs);
    root[name] = (a: unknown, b?: unknown, c?: unknown) => {
      if (a && typeof a === 'object') { const o = a as Record<string, unknown>; finish(o.errno ?? o.code ?? 0, o.stdout, o.stderr); return; }
      finish(a, b, c);
    };
    const handlePromise = (ret: unknown): boolean => {
      if (ret && typeof (ret as Promise<unknown>).then === 'function') {
        (ret as Promise<unknown>).then(
          (r) => { if (r && typeof r === 'object') finish((r as Record<string, unknown>).errno ?? 0, (r as Record<string, unknown>).stdout, (r as Record<string, unknown>).stderr); else finish(0, r, ''); },
          (e) => finish(-1, '', String(e)),
        );
        return true;
      }
      return false;
    };
    try {
      const ret3 = ksu.exec!(cmd, '{}', name);
      if (!handlePromise(ret3) && ret3 !== undefined) finish(0, ret3, '');
    } catch {
      try {
        const ret2 = ksu.exec!(cmd, name);
        if (!handlePromise(ret2) && ret2 !== undefined) finish(0, ret2, '');
      } catch {
        try {
          const out = ksu.exec!(cmd);
          if (!handlePromise(out)) finish(0, out, '');
        } catch (e3) {
          finish(-1, '', String((e3 as Error)?.message || e3));
        }
      }
    }
  });
}
let mutationTail: Promise<unknown> = Promise.resolve();
let pendingMutations = 0;

export function enqueueMutation<T>(fn: () => Promise<T>): Promise<T> {
  pendingMutations++;
  const run = mutationTail.then(fn, fn);
  mutationTail = run.then(() => { pendingMutations = Math.max(0, pendingMutations - 1); }, () => { pendingMutations = Math.max(0, pendingMutations - 1); });
  return run;
}

export function getPendingMutationCount(): number { return pendingMutations; }

export function resetBridgeForTests(): void {
  mutationTail = Promise.resolve();
  pendingMutations = 0;
}
