import { describe, it, expect, afterEach } from 'vitest';
import { render, screen, cleanup } from '@testing-library/react';
import App from '@/App';
import { createMockStatus } from '@/lib/mock';

describe('WebUI device model identifier from underlying status', () => {
  afterEach(() => { cleanup(); });

  it('renders DEVICE_MODEL and DEVICE_PRODUCT passed from backend dynamically (no hardcoded model)', async () => {
    const base = createMockStatus('voter');
    const { unmount } = render(<App initialStatus={{ ...base, DEVICE_MODEL: 'MODEL_AAA', DEVICE_PRODUCT: 'CODE_AAA', PLATFORM_ROUTE: 'voter' }} pollIntervalMs={60000} />);
    expect((await screen.findAllByTestId('device-model-value'))[0].textContent).toBe('MODEL_AAA');
    expect((await screen.findAllByTestId('device-product-value'))[0].textContent).toBe('CODE_AAA');
    expect((await screen.findAllByTestId('topbar-device-model'))[0].textContent).toContain('MODEL_AAA');
    unmount();

    render(<App initialStatus={{ ...createMockStatus('a17'), DEVICE_MODEL: 'MODEL_BBB', DEVICE_PRODUCT: 'CODE_BBB', PLATFORM_ROUTE: 'a17-svooc-cap-only' }} pollIntervalMs={60000} />);
    expect((await screen.findAllByTestId('device-model-value'))[0].textContent).toBe('MODEL_BBB');
    expect((await screen.findAllByTestId('device-product-value'))[0].textContent).toBe('CODE_BBB');
    expect((await screen.findAllByTestId('topbar-device-model'))[0].textContent).toContain('MODEL_BBB');
  });

  it('falls back gracefully when underlying model fields are UNKNOWN or missing', async () => {
    render(<App initialStatus={{ ...createMockStatus('generic'), DEVICE_MODEL: 'UNKNOWN', DEVICE_PRODUCT: 'UNKNOWN', PLATFORM_ROUTE: 'generic-sysfs' }} pollIntervalMs={60000} />);
    expect((await screen.findAllByTestId('topbar-device-model'))[0].textContent).toContain('未知机型');
    expect((await screen.findAllByTestId('device-model-value'))[0].textContent).toBe('—');
  });
});
