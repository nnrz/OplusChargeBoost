import { describe, it, expect, beforeEach } from 'vitest';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import App from '@/App';
import { createMockStatus } from '@/lib/mock';
import { makeExecutor } from './mock-helper';
import { configFromStatus } from '@/lib/config';

async function openTab(label: string) {
  const user = userEvent.setup();
  const tab = await screen.findByRole('tab', { name: label });
  await user.click(tab);
  return user;
}

describe('platform route rendering', () => {
  beforeEach(() => { localStorage.clear(); });

  it('voter shows UFCS/PPS/thermal/UV controls in tuning and votable hooks in overview', async () => {
    render(<App initialStatus={createMockStatus('voter')} initialDiag="RESULT=ok\n" executor={makeExecutor()} pollIntervalMs={0} />);
    expect((await screen.findAllByText('模块接管')).length).toBeGreaterThan(0);
    await openTab('调参');
    expect(screen.getByLabelText('UFCS 协议开关')).toBeTruthy();
    expect(screen.getByLabelText('PPS 协议开关')).toBeTruthy();
    expect(screen.getByText('Mode A1 欠压解容 (关机电压)')).toBeTruthy();
    expect(screen.getByRole('spinbutton', { name: /目标平衡温度/ })).toBeTruthy();
    expect(screen.getByLabelText('解锁危险电压阈值')).toBeTruthy();
    // UFCS switch checked by default
    expect(screen.getByLabelText('UFCS 协议开关').getAttribute('data-state')).toBe('checked');
  });

  it('A17 shows direct cap, counters, default-off full guard, only VOOC/SVOOC_CAP_MAX/temp tuning and no UFCS', async () => {
    const d = createMockStatus('a17');
    render(<App initialStatus={d} initialDiag="RESULT=ok\n" executor={makeExecutor({ ...d })} pollIntervalMs={0} />);
    // Overview A17 specifics
    expect(await screen.findAllByText('SVOOC 直连限流')).toBeTruthy();
    expect(screen.getAllByText('默认关闭（原厂生效）').length).toBeGreaterThan(0);
    expect(screen.getByText('seen 1420')).toBeTruthy();
    expect(screen.getByText('capped 1388')).toBeTruthy();
    expect(screen.getAllByText('SVOOC (直连上限)').length).toBeGreaterThan(0);
    expect(screen.getByText(/直连守护运行中 · 每 2s 校准上限/)).toBeTruthy();
    expect(screen.queryByText('启动缓冲')).toBeNull();
    expect(screen.queryByText(/只读监控模式/)).toBeNull();

    await openTab('调参');
    expect(screen.getByLabelText('VOOC 协议开关')).toBeTruthy();
    expect(screen.getByRole('spinbutton', { name: /SVOOC_CAP_MAX/ })).toBeTruthy();
    expect(screen.getByRole('spinbutton', { name: /ENGAGE_MAX_TEMP/ })).toBeTruthy();
    expect(screen.getByRole('spinbutton', { name: /ENGAGE_RESUME_TEMP/ })).toBeTruthy();
    expect(screen.queryByLabelText(/UFCS/)).toBeNull();
    expect(screen.queryByText(/UFCS/)).toBeNull();
    expect(screen.queryByText(/PPS/)).toBeNull();
    expect(screen.queryByLabelText('VOOC 协议开关')).toHaveAttribute('data-state', 'checked');
  });

  it('A17 phase mapping renders high temp release and full guard states without boot text', async () => {
    const d = { ...createMockStatus('a17'), CTL_PHASE: 'a17_hold', A17_FULL_GUARD: '1', A17_FULL_STAT: '0 20 7 13 1' };
    render(<App initialStatus={d} initialDiag="RESULT=ok\n" executor={makeExecutor(d)} pollIntervalMs={0} />);
    expect(await screen.findAllByText('高温释放 · 交还原厂')).toBeTruthy();
    expect(screen.getAllByText('租约有效').length).toBeGreaterThan(0);
    expect(screen.queryByText('启动缓冲')).toBeNull();
  });

  it('generic-sysfs readonly shows explanation, no UFCS, and cap mode shows cap values + GENERIC_CAP_MA', async () => {
    const ro = { ...createMockStatus('generic'), GENERIC_MODE: 'readonly', GENERIC_NODE: '', CTL_PHASE: 'generic_readonly' };
    const { unmount } = render(<App initialStatus={ro} initialDiag="RESULT=ok\n" executor={makeExecutor(ro)} pollIntervalMs={0} />);
    expect(await screen.findByText('只读监控模式（未发现可安全写入的标准限流节点，不修改任何充电参数）')).toBeTruthy();
    const t = await openTab('调参');
    void t;
    const tabBtn = screen.getByRole('tab', { name: '调参' });
    const panel = document.getElementById(tabBtn.getAttribute('aria-controls') || '') || screen.getByRole('tabpanel');
    expect(within(panel).getByRole('spinbutton', { name: /GENERIC_CAP_MA/ })).toBeTruthy();
    expect(within(panel).queryByLabelText(/UFCS/)).toBeNull();
    expect(within(panel).queryByText(/UFCS/)).toBeNull();
    unmount();

    const cap = { ...createMockStatus('generic'), GENERIC_MODE: 'cap', GENERIC_STOCK_MA: '5000', GENERIC_APPLIED_MA: '3800', GENERIC_NODE: '/sys/class/power_supply/usb/input_current_limit' };
    render(<App initialStatus={cap} initialDiag="RESULT=ok\n" executor={makeExecutor(cap)} pollIntervalMs={0} />);
    expect(await screen.findByText('3800 mA')).toBeTruthy();
    expect(screen.getByText('/sys/class/power_supply/usb/input_current_limit')).toBeTruthy();
    expect(screen.queryByText('启动缓冲')).toBeNull();
  });

  it('shows main and sub battery temperatures only on dual-cell (2S) devices', async () => {
    const dual = createMockStatus('voter');
    const { unmount } = render(<App initialStatus={dual} initialDiag="RESULT=ok\n" executor={makeExecutor(dual)} pollIntervalMs={0} />);
    expect(await screen.findByText('主电池温度')).toBeTruthy();
    expect(screen.getByText('副电池温度')).toBeTruthy();
    expect(screen.getByText('33.6 °C')).toBeTruthy();
    unmount();

    const single = { ...createMockStatus('voter'), CELL_SERIES: '1' };
    render(<App initialStatus={single} initialDiag="RESULT=ok\n" executor={makeExecutor(single)} pollIntervalMs={0} />);
    expect(await screen.findByText('电池温度')).toBeTruthy();
    expect(screen.queryByText('主电池温度')).toBeNull();
    expect(screen.queryByText('副电池温度')).toBeNull();
  });

  it('non-KSU browser preview renders mock data and non-dismissible preview warning', async () => {
    delete (window as unknown as Record<string, unknown>).ksu;
    render(<App pollIntervalMs={0} />);
    expect(await screen.findByText('当前处于浏览器预览模式')).toBeTruthy();
    await waitFor(() => expect(screen.queryByRole('button', { name: /Dismiss: 当前处于浏览器预览模式/ })).toBeNull());
    await waitFor(() => expect(screen.getAllByText('模块接管').length).toBeGreaterThan(0));
  });
});


describe('thermal rewrite UI', () => {
  beforeEach(() => { localStorage.clear(); });

  it('overview shows thermal rewrite and charge acceleration monitoring', async () => {
    const st = createMockStatus('a17');
    render(<App initialStatus={st} initialTab="overview" executor={makeExecutor(st)} pollIntervalMs={0} />);
    expect(await screen.findByText('温控改写与充电加速')).toBeTruthy();
    expect(screen.getByText('batt,core')).toBeTruthy();
    expect(screen.getByText('亮屏快充：')).toBeTruthy();
    expect(screen.getByText('降流解锁：')).toBeTruthy();
  });

  it('tuning offers thermal rewrite mode selector and acceleration switches', async () => {
    const st = createMockStatus('a17');
    render(<App initialStatus={st} initialTab="tuning" executor={makeExecutor(st)} pollIntervalMs={0} />);
    expect(await screen.findByText('温控改写加速')).toBeTruthy();
    expect(screen.getAllByText('关闭').length).toBeGreaterThan(0);
    expect(screen.getAllByText('仅充电').length).toBeGreaterThan(0);
    expect(screen.getAllByText('始终开启').length).toBeGreaterThan(0);
    expect(screen.getByText('亮屏快充 (SCREEN_FAST_CHARGE)')).toBeTruthy();
    expect(screen.getByText('降流解锁 (COOL_DOWN_UNLOCK)')).toBeTruthy();
    expect(screen.getByText('充电加速总开关 (CHARGE_ACCEL_ENABLE)')).toBeTruthy();
    expect(screen.getByText('A17 亮屏 AP 电流覆盖（实验） (A17_SCREEN_BOOST)')).toBeTruthy();
  });



  it('clears dirty state when a switch is toggled back to baseline', async () => {
    const st = createMockStatus('voter');
    render(<App initialStatus={st} initialTab="tuning" executor={makeExecutor(st)} pollIntervalMs={0} />);
    const ufcs = await screen.findByLabelText('UFCS 协议开关');
    expect(ufcs).toHaveAttribute('data-state', 'checked');
    const user = userEvent.setup();
    await user.click(ufcs);
    expect(await screen.findByText('有 1 项未保存更改')).toBeTruthy();
    await user.click(ufcs);
    await waitFor(() => expect(screen.queryByText(/未保存更改/)).toBeNull());
  });

  it('sidebar opens the detailed page with before/after temperatures', async () => {
    const st = createMockStatus('a17');
    render(<App initialStatus={st} initialTab="overview" executor={makeExecutor(st)} pollIntervalMs={0} />);
    expect(await screen.findByRole('tab', { name: '主页' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByRole('tab', { name: '概览' })).toBeNull();
    await openTab('详细信息');
    expect(await screen.findByText('温控伪装前后对比')).toBeTruthy();
    expect(screen.getByText('伪装前 · 真实电池温度')).toBeTruthy();
    expect(screen.getByText('伪装后 · 目标温度')).toBeTruthy();
    expect(screen.getAllByText('34.0 °C').length).toBeGreaterThan(0);
    expect(screen.getAllByText('30 °C').length).toBeGreaterThan(0);
    expect(screen.getByText('温差')).toBeTruthy();
    expect(screen.getByText('-4.0 °C')).toBeTruthy();
    expect(screen.getByText('充电加速详情')).toBeTruthy();
    expect(screen.getByText('系统与运行信息')).toBeTruthy();
  });

  it('parses thermal rewrite config keys from status', () => {
    const cfg = configFromStatus({
      CFG_THERMAL_REWRITE_MODE: '2',
      CFG_THERMAL_BATT_SPOOF: '32',
      CFG_THERMAL_REAL_STOP: '46',
      CFG_SCREEN_FAST_CHARGE: '0',
      CFG_COOL_DOWN_UNLOCK: '1',
      CFG_CSV_RETENTION_COUNT: '12',
      CFG_CHARGE_ACCEL_ENABLE: '0',
      CFG_A17_SCREEN_BOOST: '1',
    });
    expect(cfg.THERMAL_REWRITE_MODE).toBe(2);
    expect(cfg.THERMAL_BATT_SPOOF).toBe(32);
    expect(cfg.THERMAL_REAL_STOP).toBe(46);
    expect(cfg.SCREEN_FAST_CHARGE).toBe(0);
    expect(cfg.COOL_DOWN_UNLOCK).toBe(1);
    expect(cfg.CSV_RETENTION_COUNT).toBe(12);
    expect(cfg.CHARGE_ACCEL_ENABLE).toBe(0);
    expect(cfg.A17_SCREEN_BOOST).toBe(1);
  });
});
