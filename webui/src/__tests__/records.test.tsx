import { describe, it, expect, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import App from '@/App';
import { createMockStatus } from '@/lib/mock';
import { makeExecutor, defaultCsvRead } from './mock-helper';

describe('CSV session records view', () => {
  beforeEach(() => { localStorage.clear(); });


  it('shows configurable per-charge CSV retention count', async () => {
    const st = createMockStatus('voter');
    render(<App initialStatus={st} initialTab="records" executor={makeExecutor({}, undefined, defaultCsvRead())} pollIntervalMs={0} />);
    expect(await screen.findByText('记录保留策略')).toBeTruthy();
    expect(screen.getByRole('spinbutton', { name: /保留记录数量/ })).toBeTruthy();
  });

  it('renders csv_read points, stats, friendly notes and legend toggles', async () => {
    const st = createMockStatus('voter');
    render(<App initialStatus={st} initialTab="records" executor={makeExecutor({}, undefined, defaultCsvRead())} pollIntervalMs={0} />);
    // Auto selects ACTIVE_CSV and loads points
    expect(await screen.findByText('76.8 W')).toBeTruthy();
    expect(screen.getAllByText('33.1 °C').length).toBeGreaterThan(0);
    expect(screen.getByText('原厂收尾续录')).toBeTruthy();
    expect(screen.getByText('开始接管')).toBeTruthy();
    // LineChart rendered with accessible slider role
    expect(screen.getByRole('slider')).toBeTruthy();
    // Legend toggle chips
    const powerBtn = screen.getByRole('button', { name: /功率\(W\)/ });
    const currentBtn = screen.getByRole('button', { name: /电流\(mA\)/ });
    expect(powerBtn).toHaveAttribute('aria-pressed', 'true');
    expect(currentBtn).toHaveAttribute('aria-pressed', 'false');
    fireEvent.click(currentBtn);
    expect(currentBtn).toHaveAttribute('aria-pressed', 'true');
  });

  it('shows EmptyState when no sessions exist', async () => {
    render(<App initialStatus={createMockStatus('voter')} initialTab="records" executor={makeExecutor({}, 'RESULT=ok\nFAV=PPS_CURR|1|8000\n---BEGIN---\nlog\n')} pollIntervalMs={0} />);
    expect(await screen.findByText('暂无充电会话记录')).toBeTruthy();
    expect(screen.getByText('暂无可见会话')).toBeTruthy();
  });

  it('filters 1-row sessions by default and reveals them when toggle is switched off', async () => {
    const diag = 'RESULT=ok\nCSV=opluschargeboost-run-1767001000.csv|1\n---BEGIN---\nlog\n';
    render(<App initialStatus={createMockStatus('voter')} initialTab="records" executor={makeExecutor({}, diag, defaultCsvRead())} pollIntervalMs={0} />);
    expect(await screen.findByText('暂无充电会话记录')).toBeTruthy();
    expect(screen.queryByRole('option', { name: /1767001000/ })).toBeNull();
    const user = userEvent.setup();
    await user.click(screen.getByRole('switch', { name: '过滤空会话' }));
    await waitFor(() => expect(screen.getByRole('option', { name: /1767001000/ })).toBeTruthy());
  });

  it('export and delete flow runs commands and confirms via Dialog', async () => {
    const calls: string[] = [];
    render(<App initialStatus={createMockStatus('voter')} initialTab="records" executor={makeExecutor({}, 'RESULT=ok\nCSV=opluschargeboost-run-1767000000.csv|3\nCSV=opluschargeboost-run-1766999000.csv|5\n---BEGIN---\nlog\n', defaultCsvRead(), calls)} pollIntervalMs={0} />);
    expect(await screen.findByText('76.8 W')).toBeTruthy();
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: '导出 CSV' }));
    await waitFor(() => expect(calls.some((c) => c.includes("webui export csv 'opluschargeboost-run-1767000000.csv'"))).toBe(true));
    expect(await screen.findByText(/CSV 已导出到 Download/)).toBeTruthy();

    // Active session must be protected from deletion
    const liveDelete = screen.getByRole('button', { name: '删除会话' }) as HTMLButtonElement;
    expect(liveDelete.disabled).toBe(true);

    // Switch to a historical session and delete it via confirmation dialog
    const select = screen.getByRole('combobox', { name: '选择充电会话' }) as HTMLSelectElement;
    const opts = Array.from(select.options).map((o) => o.value).filter((v) => v && v !== 'opluschargeboost-run-1767000000.csv');
    expect(opts.length).toBeGreaterThan(0);
    await user.selectOptions(select, opts[0]);
    const histDelete = screen.getByRole('button', { name: '删除会话' }) as HTMLButtonElement;
    await waitFor(() => expect(histDelete.disabled).toBe(false));
    await user.click(histDelete);
    expect(await screen.findByText(new RegExp('确认永久删除 ' + opts[0]))).toBeTruthy();
    await user.click(screen.getByRole('button', { name: '确认删除' }));
    await waitFor(() => expect(calls.some((c) => c.includes("webui csv_delete '" + opts[0] + "'"))).toBe(true));
  });
});
