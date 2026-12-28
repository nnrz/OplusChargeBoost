import { Card } from '@/components/arc/card/card';
import { Badge } from '@/components/arc/badge/badge';
import { useApp } from '@/app-context';

function cleanOrDash(v: string | undefined): string {
  const t = String(v ?? '').trim();
  return t && t !== 'UNKNOWN' ? t : '—';
}

export function modelDisplayText(v: string | undefined): string {
  const t = String(v ?? '').trim();
  return t && t !== 'UNKNOWN' ? t : '未知机型';
}

export default function DeviceIdentityCard() {
  const { status: d, route } = useApp();
  const routeText = route === 'voter' ? '闭环调压 (oplus-votable)' : route === 'a17' ? 'SVOOC 直连限流' : '通用标准 Sysfs';
  return (
    <Card title="当前设备（底层读取）" action={<Badge tone="info" pill>{modelDisplayText(d.DEVICE_MODEL)}</Badge>}>
      <div className="kvList" data-testid="device-identity-card">
        <div className="kvLine"><span>机型型号 (ro.product.model)</span><strong data-testid="device-model-value">{cleanOrDash(d.DEVICE_MODEL)}</strong></div>
        <div className="kvLine"><span>设备代号 (ro.product.device)</span><strong data-testid="device-product-value">{cleanOrDash(d.DEVICE_PRODUCT)}</strong></div>
        <div className="kvLine"><span>充电控制路线</span><strong>{routeText}</strong></div>
        <div className="kvLine"><span>SoC / 内核 KMI</span><strong>{cleanOrDash(d.SOC_VENDOR)} · {cleanOrDash(d.KMI_KEY)}</strong></div>
      </div>
    </Card>
  );
}
