import { Card } from '@/components/arc/card/card';
import { MetricCard } from '@/components/arc/metric-card/metric-card';
import { Gauge } from '@/components/arc/gauge/gauge';
import { Badge } from '@/components/arc/badge/badge';
import { StatusDot } from '@/components/arc/status-dot/status-dot';
import { Alert } from '@/components/arc/alert/alert';
import { Button } from '@/components/arc/button/button';
import { DraftSwitch } from '@/components/ui/controls';
import DeviceIdentityCard from '@/components/DeviceIdentityCard';
import { useApp } from '@/app-context';
import {
  num, PROTO_MAP, VOTER_PHASE_MAP, a17PhaseInfo, genericPhaseInfo,
  parseA17Stat, parseA17FullStat,
} from '@/lib/parsers';

function grid(items: Array<{ label: string; value: string; sub?: string }>) {
  return (
    <div className="metricGrid">
      {items.map((it) => (
        <div className="miniMetric" key={it.label}>
          <span className="miniLabel">{it.label}</span>
          <strong className="miniValue">{it.value}</strong>
          {it.sub && <span className="miniSub">{it.sub}</span>}
        </div>
      ))}
    </div>
  );
}

function ThermalSummary() {
  const { status: d, route, navigate, draft } = useApp();
  const mode = d.THERMAL_REWRITE_MODE ?? '1';
  const masterOn = draft.CHARGE_ACCEL_ENABLE !== 0;
  const modeText = !masterOn ? '总开关关闭' : mode === '2' ? '始终开启' : mode === '0' ? '关闭' : '仅充电';
  const realC = d.THERMAL_SPOOF_REAL_BATT
    ? num(d.THERMAL_SPOOF_REAL_BATT, 0)
    : (d.BATT_TEMP ? num(d.BATT_TEMP, 0) / 10 : null);
  const realText = realC === null ? '—' : realC.toFixed(1) + ' °C';
  const targetText = num(d.THERMAL_SPOOF_TARGET_BATT, 0) > 0 ? num(d.THERMAL_SPOOF_TARGET_BATT, 0).toFixed(0) + ' °C' : '—';
  const fcState = d.SCREEN_FC_STATE || '';
  const fcLabel = route !== 'a17' ? '不适用'
    : fcState === 'master_off' ? '总开关关闭'
    : fcState === 'disabled' ? '已关闭'
    : fcState === 'not_charging' ? '未充电'
    : fcState === 'screen_off' ? '屏幕未亮'
    : fcState === 'waiting' ? '等待 FCC 节点'
    : fcState === 'failed' ? '写入失败'
    : fcState === 'kernel' || d.SCREEN_FC_WAY === 'kernel' ? '内核参数'
    : fcState === 'fcc' || d.SCREEN_FC_WAY === 'fcc' ? 'FCC 回写'
    : fcState === 'bcc' || d.SCREEN_FC_WAY === 'bcc' ? 'bcc_current 回写'
    : '未接管';
  return (
    <Card
      title="温控改写与充电加速"
      description="主页只展示关键摘要；伪装前后温度、覆盖层、亮屏快充与降流解锁详情请进入详细信息页。"
      action={<Badge tone={!masterOn ? 'neutral' : d.THERMAL_WALL_LATCHED === '1' ? 'warning' : 'success'} dot pill>{modeText}</Badge>}
    >
      <DraftSwitch
        field="CHARGE_ACCEL_ENABLE"
        label="充电加速总开关 (CHARGE_ACCEL_ENABLE)"
        description="关闭后立即停用温控改写、厂商配置覆盖、亮屏快充与降流解锁并恢复原厂策略；开启后按各分项开关生效"
        badge={draft.CHARGE_ACCEL_ENABLE === 1 ? '已开启' : '已关闭'}
        badgeTone={draft.CHARGE_ACCEL_ENABLE === 1 ? 'success' : 'neutral'}
      />
      <div className="homeThermalCompare">
        <div className="homeTempBlock">
          <span className="miniLabel">伪装前（真实）</span>
          <strong className="homeTempValue">{realText}</strong>
        </div>
        <div className="homeTempArrow" aria-hidden="true">→</div>
        <div className="homeTempBlock">
          <span className="miniLabel">伪装后（目标）</span>
          <strong className="homeTempValue">{targetText}</strong>
        </div>
      </div>
      <div className="statPills">
        <span>作用域：<Badge size="sm" tone={d.THERMAL_SPOOF_SCOPES ? 'success' : 'neutral'}>{d.THERMAL_SPOOF_SCOPES || '未生效'}</Badge></span>
        <span className="monoChip">安全墙 {d.THERMAL_WALL_LATCHED === '1' ? '已触发' : '正常'}</span>
        <span className="monoChip">覆盖层 {d.THERMAL_OVERLAY_MOUNTED || '0'}/{d.THERMAL_OVERLAY_COUNT || '0'}</span>
      </div>
      <div className="statPills">
        <span>亮屏快充：<Badge size="sm" tone={d.SCREEN_FC_WAY ? 'success' : 'neutral'}>{fcLabel}</Badge></span>
        <span>降流解锁：<Badge size="sm" tone={d.COOL_DOWN_APPLIED === '1' ? 'success' : 'neutral'}>{d.COOL_DOWN_APPLIED === '1' ? '已写入 cool_down=0' : '未触发'}</Badge></span>
      </div>
      <div className="btnWrap">
        <Button size="sm" variant="secondary" onClick={() => navigate('details')}>查看详细信息</Button>
      </div>
    </Card>
  );
}

export default function OverviewView() {
  const { status: d, route } = useApp();
  const powerW = Math.abs(num(d.PACK_MW, 0)) / 1000;
  const ibatRaw = num(d.IBAT_MA, 0);
  const vbatV = num(d.VBAT_MV, 0) / 1000;
  const battT = (num(d.BATT_TEMP, 0) / 10).toFixed(1);
  const shellT = (num(d.SHELL_TEMP, 0) / 10).toFixed(1);
  const dualCell = d.CELL_SERIES === '2';
  const subBattT = d.SUB_BATT_TEMP ? (num(d.SUB_BATT_TEMP, 0) / 10).toFixed(1) + ' °C' : '—';
  const adpW = (num(d.ADAPTER_POWER, 0) / 1000).toFixed(1);
  const uiSoc = num(d.UI_SOC, num(d.BATT_SOC, 0));
  const ct = String(d.CHARGE_TYPE || '');
  const protoBase = PROTO_MAP[ct] || ('协议 ' + (ct || '—'));
  const protoLabel = route === 'a17'
    ? ((ct === '5' || ct === '14') && d.CFG_VOOC_ENABLE !== '0' && d.CFG_SVOOC_CV_ENABLE !== '0' ? 'SVOOC (直连上限)' : protoBase)
    : protoBase;

  const phase = route === 'a17' ? a17PhaseInfo(d.CTL_PHASE || '')
    : route === 'generic' ? genericPhaseInfo(d.CTL_PHASE || '')
    : (VOTER_PHASE_MAP[d.CTL_PHASE || ''] || { text: d.CTL_PHASE || '加载中', tone: 'neutral' as const });
  const phaseTone = phase.tone;

  return (
    <div className="stack homePage">
      <DeviceIdentityCard />

      <Card title="充电概览" action={<Badge tone={phaseTone} dot pill>{phase.text}</Badge>}>
        <div className="phaseBanner">
          <div>
            <div className="phaseBig">{phase.text}</div>
            <div className="mutedText">当前协议：<Badge size="sm" tone="info" pill>{protoLabel}</Badge> {d.WIRED_ONLINE === '1' ? '· 充电器已连接' : '· 未插入充电器'}</div>
          </div>
          <StatusDot status={phaseTone === 'success' ? 'online' : phaseTone === 'warning' ? 'busy' : 'offline'} tone={phaseTone === 'danger' ? 'danger' : phaseTone === 'warning' ? 'warning' : 'success'} label={phase.text} />
        </div>
        <div className="heroMetricsRow">
          <div className="heroMetricHalf"><MetricCard label="实时充电功率" value={Number(powerW.toFixed(1))} suffix=" W" context={protoLabel} /></div>
          <div className="heroGauge"><Gauge value={uiSoc} min={0} max={100} label="UI 电量" detail={'BATT_SOC ' + (d.BATT_SOC || '—') + '%'} /></div>
        </div>
      </Card>

      {route === 'a17' && (() => {
        const st = parseA17Stat(d.A17_STAT);
        const fg = parseA17FullStat(d.A17_FULL_STAT);
        const guard = d.A17_FULL_GUARD || '0';
        const guardState = guard === '0' ? '默认关闭（原厂生效）'
          : (!fg.valid || fg.ok !== 0 ? '不可用' : fg.armed === 1 ? '租约有效' : '租约未激活');
        const hookReady = d.A17_DIRECT_READY === '1' && st.ok;
        const svcPid = num(d.SVC_PID, 0);
        return (
          <Card title="A17 直连摘要" action={<Badge tone={hookReady ? 'success' : 'warning'} pill>{hookReady ? '已就绪' : '未就绪'}</Badge>}>
            {!hookReady && <Alert tone="warning" title="直连钩子未就绪">钩子未处于可用状态，直连上限可能未生效。</Alert>}
            {grid([
              { label: 'SVOOC 直连上限', value: num(d.SVOOC_IBUS_MA, 0) + ' mA', sub: 'svooc_ibus_ma' },
              { label: '低电流满充保护', value: guardState, sub: 'A17_FULL_GUARD=' + guard },
              { label: 'A17_STAT seen', value: 'seen ' + st.seen, sub: 'A17_STAT' },
              { label: 'A17_STAT capped', value: 'capped ' + st.capped, sub: 'A17_STAT' },
            ])}
            <p className="serviceLine">{svcPid > 0 ? '直连守护运行中 · 每 2s 校准上限 (PID ' + svcPid + ')' : '直连守护未运行'}</p>
          </Card>
        );
      })()}

      {route === 'generic' && (() => {
        const mode = d.GENERIC_MODE || 'readonly';
        return (
          <Card title="通用充电摘要" action={<Badge tone={mode === 'readonly' ? 'info' : 'success'} pill>{mode === 'readonly' ? '只读监控' : '限流模式'}</Badge>}>
            {mode === 'readonly' ? (
              <Alert tone="info" title="只读监控模式">只读监控模式（未发现可安全写入的标准限流节点，不修改任何充电参数）</Alert>
            ) : (
              <div className="stackSmall">
                {grid([
                  { label: '原厂上限', value: (d.GENERIC_STOCK_MA || '0') + ' mA', sub: 'GENERIC_STOCK_MA' },
                  { label: '当前生效限流', value: (d.GENERIC_APPLIED_MA || '0') + ' mA', sub: num(d.GENERIC_APPLIED_MA, 0) === 0 ? '未施加' : '已写入' },
                  { label: '限流节点', value: d.GENERIC_NODE || '未配置', sub: 'GENERIC_NODE' },
                ])}
              </div>
            )}
          </Card>
        );
      })()}

      <Card title="关键遥测" action={<Badge tone="neutral" pill>{protoLabel}</Badge>}>
        {grid([
          { label: 'VBAT 电压', value: vbatV.toFixed(3) + ' V', sub: (d.VBAT_MV || '—') + ' mV' },
          { label: 'IBAT 电流', value: (Math.abs(ibatRaw) / 1000).toFixed(2) + ' A', sub: ibatRaw < 0 ? '充电中' : '放电/静置' },
          { label: '适配器功率', value: adpW + ' W', sub: 'ADAPTER_POWER' },
          ...(dualCell ? [
            { label: '主电池温度', value: battT + ' °C', sub: 'BATT_TEMP' },
            { label: '副电池温度', value: subBattT, sub: 'SUB_BATT_TEMP' },
          ] : [
            { label: '电池温度', value: battT + ' °C', sub: 'BATT_TEMP' },
          ]),
          { label: '壳体温度', value: shellT + ' °C', sub: 'SHELL_TEMP' },
          { label: '屏幕状态', value: d.SCREEN_ON === '1' ? '亮屏' : '息屏', sub: 'SCREEN_ON=' + (d.SCREEN_ON || '—') },
        ])}
      </Card>

      <ThermalSummary />
    </div>
  );
}
