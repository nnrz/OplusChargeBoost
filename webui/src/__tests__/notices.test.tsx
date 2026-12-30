import { describe, it, expect, beforeEach } from 'vitest';
import { render, screen, fireEvent, cleanup } from '@testing-library/react';
import { useState } from 'react';
import { Alert } from '@/components/arc/alert/alert';
import { DismissibleNotice, RestoreNoticesButton, NoticeProvider, noticeFingerprint } from '@/components/notices';

function Harness({ body = '固定提示内容', showInfo = true }: { body?: string; showInfo?: boolean }) {
  const [nonce, setNonce] = useState(0);
  return (
    <NoticeProvider>
      <div data-testid="nonce">{nonce}</div>
      {showInfo && <DismissibleNotice key={nonce} id="tip-power" title="调参提示" body={body} />}
      <Alert tone="warning" title="高温警告">危险状态不可关闭</Alert>
      <Alert tone="danger" title="严重故障">服务已停止</Alert>
      <RestoreNoticesButton />
      <button onClick={() => setNonce((n) => n + 1)}>重挂载</button>
    </NoticeProvider>
  );
}

describe('dismissible info notices', () => {
  beforeEach(() => { localStorage.clear(); cleanup(); });

  it('dismisses info alert via Arc close button and persists across remount', () => {
    const { unmount } = render(<Harness />);
    expect(screen.getByText('调参提示')).toBeTruthy();
    expect(localStorage.length).toBe(0);
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss: 调参提示' }));
    expect(screen.queryByText('调参提示')).toBeNull();
    unmount();
    render(<Harness />);
    expect(screen.queryByText('调参提示')).toBeNull();
    // fingerprint key persisted in localStorage
    const fp = noticeFingerprint('tip-power', '调参提示', '固定提示内容');
    expect(localStorage.getItem('opluschargeboost_notice_tip-power_' + fp)).toBe('1');
  });

  it('warnings and danger alerts never render a dismiss button', () => {
    render(<Harness />);
    expect(screen.queryByRole('button', { name: /Dismiss: 高温警告/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /Dismiss: 严重故障/ })).toBeNull();
    expect(screen.getByText('危险状态不可关闭')).toBeTruthy();
    expect(screen.getByText('服务已停止')).toBeTruthy();
  });

  it('reappears when content fingerprint changes, and restore button brings hidden notices back', () => {
    const { unmount } = render(<Harness body="第一版说明" />);
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss: 调参提示' }));
    expect(screen.queryByText('第一版说明')).toBeNull();
    expect(screen.getByRole('button', { name: /恢复已隐藏提示/ })).toBeTruthy();
    unmount();
    // Changed body -> different fingerprint -> visible again
    render(<Harness body="第二版说明已更新" />);
    expect(screen.getByText('第二版说明已更新')).toBeTruthy();
    expect(screen.queryByText('第一版说明')).toBeNull();
  });

  it('恢复已隐藏提示 clears persisted dismissals and restores notices', () => {
    render(<Harness />);
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss: 调参提示' }));
    expect(screen.queryByText('调参提示')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: /恢复已隐藏提示/ }));
    expect(screen.getByText('调参提示')).toBeTruthy();
    expect(localStorage.length).toBe(0);
  });
});
