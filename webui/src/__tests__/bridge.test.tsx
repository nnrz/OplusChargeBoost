import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import {
  execAsync, enqueueMutation, getPendingMutationCount, resetBridgeForTests, buildWebuiCommand,
} from '@/lib/bridge';
import App from '@/App';
import { createMockStatus } from '@/lib/mock';

describe('KernelSU bridge exec and mutex queue', () => {
  beforeEach(() => { resetBridgeForTests(); });
  afterEach(() => { delete (window as unknown as Record<string, unknown>).ksu; resetBridgeForTests(); });

  it('uses ksu.exec(cmd, "{}", cbName) with object callback and cleans global callback', async () => {
    let seenCmd = '';
    let seenCb = '';
    (window as unknown as Record<string, unknown>).ksu = {
      moduleInfo: () => ({ moduleDir: '/data/adb/modules/opluschargeboost' }),
      exec: (cmd: string, opts: string, cbName: string) => {
        seenCmd = cmd; seenCb = cbName;
        expect(opts).toBe('{}');
        setTimeout(() => (window as unknown as Record<string, (v?: unknown, b?: unknown, c?: unknown) => void>)[cbName]!({ errno: 0, stdout: 'RESULT=ok\nCTL_PHASE=engaged\n', stderr: '' }), 5);
        return undefined;
      },
    };
    const cmd = buildWebuiCommand(['status']);
    const res = await execAsync(cmd, 2000);
    expect(res).toEqual({ code: 0, out: 'RESULT=ok\nCTL_PHASE=engaged\n', err: '' });
    expect(seenCmd).toContain('webui status');
    expect(seenCb in (window as unknown as Record<string, unknown>)).toBe(false);
  });

  it('supports positional callback args and Promise-returning ksu.exec', async () => {
    (window as unknown as Record<string, unknown>).ksu = {
      exec: (_cmd: string, _opts: string, cbName: string) => {
        setTimeout(() => (window as unknown as Record<string, (v?: unknown, b?: unknown, c?: unknown) => void>)[cbName]!(0, 'P0', 'E0'), 5);
      },
    };
    const r1 = await execAsync('x', 2000);
    expect(r1).toEqual({ code: 0, out: 'P0', err: 'E0' });

    (window as unknown as Record<string, unknown>).ksu = {
      exec: () => Promise.resolve({ errno: 0, stdout: 'ASYNC_OK', stderr: '' }),
    };
    const r2 = await execAsync('y', 2000);
    expect(r2.out).toBe('ASYNC_OK');
  });

  it('serializes mutations through enqueueMutation without overlap', async () => {
    const order: string[] = [];
    let releaseFirst!: () => void;
    const firstGate = new Promise<void>((r) => { releaseFirst = r; });
    const p1 = enqueueMutation(async () => { order.push('start1'); await firstGate; order.push('end1'); return 1; });
    const p2 = enqueueMutation(async () => { order.push('start2'); return 2; });
    await Promise.resolve();
    expect(order).toEqual(['start1']);
    expect(getPendingMutationCount()).toBe(2);
    releaseFirst();
    expect(await p1).toBe(1);
    expect(await p2).toBe(2);
    expect(order).toEqual(['start1', 'end1', 'start2']);
    expect(getPendingMutationCount()).toBe(0);
  });


  it('falls back to ksu.spawn event emitter when exec is unavailable and cleans callback', async () => {
    (window as unknown as Record<string, unknown>).ksu = {
      spawn: (_cmd: string, _a: string, _b: string, cbName: string) => {
        const cb = (window as unknown as Record<string, unknown>)[cbName] as { stdout: { emit: (e: string, d: string) => void }; emit: (e: string, c: number) => void };
        setTimeout(() => { cb.stdout.emit('data', 'SPAWN_OUT'); cb.emit('exit', 0); }, 5);
      },
    };
    const res = await execAsync('spawn-cmd', 2000);
    expect(res).toEqual({ code: 0, out: 'SPAWN_OUT', err: '' });
    expect(Object.keys(window).some((k) => k.startsWith('__opluschargeboost_sp_'))).toBe(false);
  });

  it('times out exec cleanly and removes global callback key', async () => {
    (window as unknown as Record<string, unknown>).ksu = { exec: () => undefined };
    const res = await execAsync('hang', 25);
    expect(res.code).toBe(-2);
    expect(res.err).toBe('timeout');
    expect(Object.keys(window).some((k) => k.startsWith('__opluschargeboost_cb_'))).toBe(false);
  });

  it('preserves dirty switch edits across 2.5s status refresh and saves via serialized set_conf', async () => {
    const server: Record<string, string> = { ...createMockStatus('voter'), REPLUG_REQUIRED: '0' };
    const calls: string[] = [];
    const exec = async (cmd: string) => {
      calls.push(cmd);
      if (cmd.endsWith(' webui status')) {
        return { code: 0, out: Object.entries({ ...server, RESULT: 'ok' }).map(([k, v]) => k + '=' + v).join('\n') + '\n', err: '' };
      }
      if (cmd.includes(' webui set_conf')) {
        // apply to server like real backend
        for (const m of cmd.matchAll(/'([A-Z0-9_]+)=(-?\d+)'/g)) server['CFG_' + m[1]] = m[2];
        return { code: 0, out: 'RESULT=ok\nCODE=ok\nREPLUG_REQUIRED=0\n', err: '' };
      }
      if (cmd.includes(' webui diag')) return { code: 0, out: 'RESULT=ok\n---BEGIN---\n', err: '' };
      return { code: 0, out: 'RESULT=ok\n', err: '' };
    };
    render(<App initialStatus={{ ...server }} executor={exec} pollIntervalMs={400} />);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('tab', { name: '调参' }));
    const ufcs = screen.getByLabelText('UFCS 协议开关');
    expect(ufcs).toHaveAttribute('data-state', 'checked');
    await user.click(ufcs);
    expect(ufcs).toHaveAttribute('data-state', 'unchecked');
    expect(await screen.findByText('有 1 项未保存更改')).toBeTruthy();

    // Change a clean field on server while polling runs; dirty UFCS must NOT be clobbered.
    server.CFG_PPS_ENABLE = '0';
    await waitFor(() => expect(screen.getByLabelText('PPS 协议开关')).toHaveAttribute('data-state', 'unchecked'), { timeout: 3000 });
    expect(screen.getByLabelText('UFCS 协议开关')).toHaveAttribute('data-state', 'unchecked');
    expect(screen.getByText('有 1 项未保存更改')).toBeTruthy();

    await user.click(screen.getByRole('button', { name: '保存配置' }));
    await waitFor(() => expect(calls.some((c) => c.includes("webui set_conf 'UFCS_ENABLE=0'"))).toBe(true));
    expect(await screen.findByText('配置已保存，约 2 秒内生效')).toBeTruthy();
    expect(screen.queryByText(/未保存更改/)).toBeNull();

  }, 20000);
});

describe('spawn priority', () => {
  afterEach(() => { delete (window as unknown as Record<string, unknown>).ksu; });
  it('prefers async ksu.spawn over exec and ignores numeric pid return value', async () => {
    let execCalled = false;
    let spawnArgs: unknown[] = [];
    (window as unknown as Record<string, unknown>).ksu = {
      exec: () => { execCalled = true; return 'SHOULD_NOT_RUN'; },
      spawn: (...args: unknown[]) => {
        spawnArgs = args;
        const cbName = String(args[3]);
        const cb = (window as unknown as Record<string, unknown>)[cbName] as { stdout: { emit: (e: string, d: string) => void }; emit: (e: string, c: number) => void };
        setTimeout(() => { cb.stdout.emit('data', 'LINE1'); cb.stdout.emit('data', 'LINE2'); cb.emit('exit', 0); }, 10);
        return 12345;
      },
    };
    const res = await execAsync('MODDIR=/data/adb/modules/opluschargeboost /data/adb/modules/opluschargeboost/bin/opluschargeboost webui status', 2000);
    expect(execCalled).toBe(false);
    expect(spawnArgs[0]).toContain('webui status');
    expect(spawnArgs[1]).toBe('[]');
    expect(res).toEqual({ code: 0, out: 'LINE1\nLINE2', err: '' });
  });
});
