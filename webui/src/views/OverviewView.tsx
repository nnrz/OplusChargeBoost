import { Card } from '@/components/arc/card/card';
import { MetricCard } from '@/components/arc/metric-card/metric-card';
import { Gauge } from '@/components/arc/gauge/gauge';
import { Badge } from '@/components/arc/badge/badge';
import { StatusDot } from '@/components/arc/status-dot/status-dot';
import { Alert } from '@/components/arc/alert/alert';
import DeviceIdentityCard from '@/components/DeviceIdentityCard';
import { useApp } from '@/app-context';
import {
  num, PROTO_MAP, VOTER_PHASE_MAP, a17PhaseInfo, genericPhaseInfo,
  parseA17Stat, parseA17FullStat, describeUvStatus, type KvMap,
} from '@/lib/parsers';

function grid3(items: Array<{ label: string; value: string; sub?: string; tone?: 'neutral' | 'success' | 'info' | 'warning' | 'danger' }>) {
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


function ThermalAccelCard({ d }: { d: KvMap }) {
  const mode = d.THERMAL_REWRITE_MODE ?? '1';
  const modeText = mode === '2' ? '始终开启' : mode === '0' ? '关闭' : '仅充电';
  const realT = d.THERMAL_SPOOF_REAL_BATT ? (num(d.THERMAL_SPOOF_REAL_BATT, 0) / 10).toFixed(1) + ' °C' : '—';
  const targetT = num(d.THERMAL_SPOOF_TARGET_BATT, 0).toFixed(0) + ' °C';
  const overlay = d.THERMAL_OVERLAY_STATE || 'none';
  const scopes = d.THERMAL_SPOOF_SCOPES || '';
  return (
    <Card title="温控改写与充电加速" action={<Badge tone={mode === '0' ? 'neutral' : d.THERMAL_WALL_LATCHED === '1' ? 'warning' : 'success'} dot pill>{modeText}</Badge>}>
      {grid3([
        { label: '温控改写模式', value: modeText, sub: 'THERMAL_REWRITE_MODE=' + mode },
        { label: '生效作用域', value: scopes || '未生效', sub: d.THERMAL_SPOOF_ACTIVE === '1' ? '伪装已挂载' : '无伪装' },
        { label: '真实电池温度', value: realT, sub: '安全墙 ' + num(d.THERMAL_REAL_STOP, 44) + ' °C' },
        { label: '电池伪装目标', value: targetT, sub: d.THERMAL_SPOOF_BATT_ON === '1' ? '已伪装' : '未伪装' },
        { label: '温控配置覆盖层', value: overlay, sub: (d.THERMAL_OVERLAY_MOUNTED || '0') + ' / ' + (d.THERMAL_OVERLAY_COUNT || '0') + ' 个文件' },
        { label: '安全墙锁存', value: d.THERMAL_WALL_LATCHED === '1' ? '已触发' : '正常', sub: '真实温度超限时撤销伪装' },
      ])}
      <div className="statPills">
        <span>亮屏快充：<Badge size="sm" tone={d.SCREEN_FC_WAY ? 'success' : 'neutral'}>{d.SCREEN_FC_WAY || '未接管'}</Badge>{d.SCREEN_FC_TARGET_MA ? <span className="monoChip">目标 {d.SCREEN_FC_TARGET_MA} mA</span> : null}</span>
        <span>降流解锁：<Badge size="sm" tone={d.COOL_DOWN_APPLIED === '1' ? 'success' : 'neutral'}>{d.COOL_DOWN_APPLIED === '1' ? '已写入 cool_down=0' : '未触发'}</Badge><span className="monoChip">cool_down={d.COOL_DOWN || '—'}</span></span>
        <span className="monoChip">SCREEN_ON={d.SCREEN_ON || '—'}</span>
      </div>
    </Card>
  );
}

function OverviewContent() {
  const { status: d, route } = useApp();
  const powerW = Math.abs(num(d.PACK_MW, 0)) / 1000;
  const ibatRaw = num(d.IBAT_MA, 0);
  const vbatV = num(d.VBAT_MV, 0) / 1000;
  const battT = (num(d.BATT_TEMP, 0) / 10).toFixed(1);
  const shellT = (num(d.SHELL_TEMP, 0) / 10).toFixed(1);
  const dualCell = d.CELL_SERIES === '2';
  const subBattT = d.SUB_BATT_TEMP ? (num(d.SUB_BATT_TEMP, 0) / 10).toFixed(1) : '';
  const subBattText = subBattT ? subBattT + ' °C' : '—';
  const adpW = (num(d.ADAPTER_POWER, 0) / 1000).toFixed(1);
  const uiSoc = num(d.UI_SOC, num(d.BATT_SOC, 0));

  if (route === 'a17') {
    const ph = a17PhaseInfo(d.CTL_PHASE || '');
    const ibus = num(d.SVOOC_IBUS_MA, 0);
    const st = parseA17Stat(d.A17_STAT);
    const hookReady = d.A17_DIRECT_READY === '1' && st.ok;
    const svcPid = num(d.SVC_PID, 0);
    const fg = parseA17FullStat(d.A17_FULL_STAT);
    const guard = d.A17_FULL_GUARD || '0';
    let guardState = '默认关闭（原厂生效）';
    if (guard === '0') guardState = '默认关闭（原厂生效）';
    else if (!fg.valid || fg.ok !== 0) guardState = '不可用';
    else if (fg.armed === 1) guardState = '租约有效';
    else guardState = '租约未激活';
    const ct = String(d.CHARGE_TYPE || '');
    const protoChip = (ct === '5' || ct === '14') && d.CFG_VOOC_ENABLE !== '0' && d.CFG_SVOOC_CV_ENABLE !== '0'
      ? 'SVOOC (直连上限)' : (PROTO_MAP[ct] || '协议 ' + ct);

    return (
      <div className="stack">
        <Card title="运行状态" action={<Badge tone={ph.tone} dot pill>{ph.text}</Badge>}>
          <div className="phaseBanner">
            <div>
              <div className="phaseBig">{ph.text}</div>
              <div className="mutedText">协议状态：<Badge size="sm" tone={protoChip.indexOf('SVOOC') >= 0 ? 'success' : 'neutral'} pill>{protoChip}</Badge></div>
            </div>
            <StatusDot status={ph.tone === 'success' ? 'online' : ph.tone === 'warning' ? 'busy' : 'offline'} tone={ph.tone === 'danger' ? 'danger' : ph.tone === 'warning' ? 'warning' : 'success'} label={ph.text} />
          </div>
          {!hookReady && <Alert tone="warning" title="直连钩子未就绪">钩子未处于可用状态，直连上限可能未生效。</Alert>}
          <div className="metricGrid heroMetrics">
            <MetricCard label="SVOOC 直连上限" value={ibus >= 300 ? ibus : 0} suffix={ibus >= 300 ? ' mA' : ''} context={ibus < 300 ? '未施加封顶' : '当前 IBUS 上限'} />
            <MetricCard label="电池包功率" value={Number(powerW.toFixed(1))} suffix=" W" context="PACK_MW 实时功率" />
          </div>
          <div className="statPills">
            <span>钩子状态：<Badge tone={hookReady ? 'success' : 'warning'} size="sm">{hookReady ? '已就绪 (A17_STAT ok)' : '未就绪'}</Badge></span>
            <span className="monoChip">seen {st.seen}</span>
            <span className="monoChip">capped {st.capped}</span>
            <span className="mutedText">A17_STAT 原始：{d.A17_STAT || '—'}</span>
          </div>
        </Card>

        <Card title="低电流满充保护（A17_FULL_GUARD）" action={<Badge tone={guardState === '默认关闭（原厂生效）' ? 'neutral' : guardState === '租约有效' ? 'success' : guardState === '租约未激活' ? 'warning' : 'danger'} pill>{guardState}</Badge>}>
          <p className="cardLead">{guardState === '默认关闭（原厂生效）' ? '默认关闭（原厂生效）' : guardState} · 配置 A17_FULL_GUARD={guard}</p>
          <p className="mutedText">该保护默认关闭，仅由 root 租约满足安全条件（温度 &lt;43°C、VBAT ≤ 4350mV、SOC ≤ 90%）时才激活，不会修改配置开关。</p>
          {grid3([
            { label: 'seen 触发采样', value: String(fg.seen) },
            { label: 'suppressed 抑制', value: String(fg.suppressed) },
            { label: 'passed 放行', value: String(fg.passed) },
          ])}
          <p className="monoFoot">A17_FULL_STAT: {d.A17_FULL_STAT || '—'} (armed={fg.armed})</p>
        </Card>

        <Card title="实时遥测" action={<Badge tone="neutral" size="sm">HT_HOLD={d.HT_HOLD || '0'}</Badge>}>
          {grid3([
            { label: 'VBAT 电池电压', value: vbatV.toFixed(3) + ' V', sub: (d.VBAT_MV || '—') + ' mV' },
            { label: 'IBAT 电流', value: (Math.abs(ibatRaw) / 1000).toFixed(2) + ' A', sub: ibatRaw < 0 ? '充电中' : '放电/静置' },
            ...(dualCell ? [
              { label: '主电池温度', value: battT + ' °C', sub: 'BATT_TEMP' },
              { label: '副电池温度', value: subBattText, sub: 'SUB_BATT_TEMP' },
              { label: '壳体温度', value: shellT + ' °C' },
            ] : [
              { label: '电池 / 壳温', value: battT + ' / ' + shellT + ' °C' },
            ]),
            { label: 'UI / 电池 SOC', value: (d.UI_SOC || '—') + '% / ' + (d.BATT_SOC || '—') + '%' },
            { label: 'VBUS 电压', value: (num(d.VBUS_MV, 0) / 1000).toFixed(2) + ' V' },
            { label: '适配器功率', value: adpW + ' W' },
            { label: '充电协议', value: PROTO_MAP[ct] || ('协议 ' + (ct || '—')), sub: 'CHARGE_TYPE=' + (ct || '—') },
            { label: '屏幕状态', value: d.SCREEN_ON === '1' ? '亮屏' : '息屏', sub: 'SCREEN_ON=' + (d.SCREEN_ON || '—') },
          ])}
          <p className="serviceLine">{svcPid > 0 ? '直连守护运行中 · 每 2s 校准上限 (PID ' + svcPid + ')' : '直连守护未运行'} · HT_HOLD={d.HT_HOLD || '0'}</p>
        </Card>
        <ThermalAccelCard d={d} />
      </div>
    );
  }

  if (route === 'generic') {
    const mode = d.GENERIC_MODE || 'readonly';
    const ph = genericPhaseInfo(d.CTL_PHASE || '');
    return (
      <div className="stack">
        <Card title="通用充电模式" action={<Badge tone={ph.tone} dot pill>{ph.text}</Badge>}>
          {mode === 'readonly' ? (
            <Alert tone="info" title="只读监控模式">只读监控模式（未发现可安全写入的标准限流节点，不修改任何充电参数）</Alert>
          ) : (
            <div className="stackSmall">
              <p className="cardLead">通用限流模式：按设定上限写入标准限流节点，温度超限时自动交还原厂。</p>
              {grid3([
                { label: '原厂上限 GENERIC_STOCK_MA', value: (d.GENERIC_STOCK_MA || '0') + ' mA' },
                { label: '当前生效限流 GENERIC_APPLIED_MA', value: (d.GENERIC_APPLIED_MA || '0') + ' mA', sub: num(d.GENERIC_APPLIED_MA, 0) === 0 ? '未施加' : '已写入' },
              ])}
              <div className="nodePath">节点：<code>{d.GENERIC_NODE || '未配置'}</code></div>
            </div>
          )}
        </Card>
        <Card title="实时遥测" action={<Badge tone="neutral" pill>{PROTO_MAP[d.CHARGE_TYPE || '0'] || d.CHARGE_TYPE}</Badge>}>
          {grid3([
            { label: 'VBAT 电压', value: vbatV.toFixed(3) + ' V' },
            { label: 'IBAT 电流', value: Math.abs(ibatRaw) + ' mA', sub: ibatRaw < 0 ? '充电中' : '放电/静置' },
            { label: 'PACK 功率', value: powerW.toFixed(1) + ' W' },
            { label: 'UI / 电池 SOC', value: (d.UI_SOC || '—') + '% / ' + (d.BATT_SOC || '—') + '%' },
            ...(dualCell ? [
              { label: '主电池温度', value: battT + ' °C', sub: 'BATT_TEMP' },
              { label: '副电池温度', value: subBattText, sub: 'SUB_BATT_TEMP' },
            ] : [
              { label: '电池温度', value: battT + ' °C' },
            ]),
            { label: 'VBUS / 在线', value: (num(d.VBUS_MV, 0) / 1000).toFixed(2) + ' V · ' + (d.WIRED_ONLINE === '1' ? '已接入' : '未接入') },
            { label: '充电协议', value: PROTO_MAP[d.CHARGE_TYPE || '0'] || ('协议 ' + (d.CHARGE_TYPE || '—')), sub: 'CHARGE_TYPE=' + (d.CHARGE_TYPE || '—') },
            { label: '屏幕状态', value: d.SCREEN_ON === '1' ? '亮屏' : '息屏' },
          ])}
          <p className="monoFoot">CTL_PHASE={d.CTL_PHASE || '—'} · CHARGE_TYPE={d.CHARGE_TYPE || '—'} · WIRED_ONLINE={d.WIRED_ONLINE || '—'}</p>
        </Card>
        <ThermalAccelCard d={d} />
      </div>
    );
  }

  const ph = VOTER_PHASE_MAP[d.CTL_PHASE || ''] || { text: d.CTL_PHASE || '加载中', tone: 'neutral' as const };
  const protoLabel = d.CHARGE_TYPE === '14'
    ? (d.CFG_SVOOC_CV_ENABLE !== '0' && d.CFG_VOOC_ENABLE !== '0' ? (d.CAPS_AP_VOOCPHY === '1' ? 'SVOOC (AP 加速)' : 'SVOOC') : 'SVOOC (原厂旁路)')
    : (PROTO_MAP[d.CHARGE_TYPE || '0'] || 'type=' + (d.CHARGE_TYPE || '0'));
  const uv = describeUvStatus(d);
  const thermalT = (num(d.EFF_THERMAL_TARGET || d.CFG_THERMAL_TARGET, 450) / 10).toFixed(1);
  const fcc = num(d.BATT_REAL_FCC, 0) || num(d.BATT_FCC, 0);

  return (
    <div className="stack">
      <Card title="充电概览" action={<Badge tone={ph.tone} dot pill>{ph.text}</Badge>}>
        <div className="phaseBanner">
          <div>
            <div className="phaseBig">{ph.text}</div>
            <div className="mutedText">当前协议：<Badge size="sm" tone="info" pill>{protoLabel}</Badge> {d.WIRED_ONLINE === '1' ? '· 充电器已连接' : '· 未插入充电器'}</div>
          </div>
        </div>
        <div className="heroMetricsRow">
          <div className="heroMetricHalf"><MetricCard label="实时充电功率" value={Number(powerW.toFixed(1))} suffix=" W" context={protoLabel} /></div>
          <div className="heroGauge"><Gauge value={uiSoc} min={0} max={100} label="UI 电量" detail={'BATT_SOC ' + (d.BATT_SOC || '—') + '%'} /></div>
        </div>
      </Card>

      <Card title="电压电流与温度">
        {grid3([
          { label: 'VBAT 电压', value: vbatV.toFixed(3) + ' V', sub: (d.VBAT_MV || '—') + ' mV' },
          { label: 'IBAT 电流', value: Math.abs(ibatRaw) + ' mA', sub: ibatRaw < 0 ? '充电中 (负值充电)' : '放电/静置' },
          { label: '适配器功率', value: adpW + ' W', sub: 'ADAPTER_POWER' },
          { label: dualCell ? '主电池温度' : '电池温度', value: battT + ' °C', sub: 'BATT_TEMP' },
          ...(dualCell ? [{ label: '副电池温度', value: subBattText, sub: 'SUB_BATT_TEMP' }] : []),
          { label: '壳体温度', value: shellT + ' °C', sub: 'SHELL_TEMP' },
          { label: 'SOC (UI / 电芯)', value: (d.UI_SOC || '—') + '% / ' + (d.BATT_SOC || '—') + '%' },
          { label: '充电协议', value: protoLabel, sub: 'CHARGE_TYPE=' + (d.CHARGE_TYPE || '—') },
          { label: '屏幕状态', value: d.SCREEN_ON === '1' ? '亮屏' : '息屏', sub: 'SCREEN_ON=' + (d.SCREEN_ON || '—') },
        ])}
      </Card>

      <Card title="动态限流与温控目标">
        {grid3([
          { label: '动态上限 DYN_CAP', value: (d.DYN_CAP || '—') + ' mA' },
          { label: '动态天花板 DYN_CEILING', value: (d.DYN_CEILING || '—') + ' mA' },
          { label: '最近目标 LAST_TARGET', value: (d.LAST_TARGET_MA || '—') + ' mA' },
          { label: 'Timer Reset 次数', value: (d.TIMER_COUNT || '0') + ' 次' },
          { label: '平衡温度目标', value: thermalT + ' °C', sub: 'THERMAL_PRED ' + (d.THERMAL_PRED || '—') },
          { label: 'UV 关机电压', value: (d.UV_EFF_SHUTDOWN_MV || '—') + ' mV', sub: uv.pill },
        ])}
      </Card>

      <ThermalAccelCard d={d} />

      <Card title="活跃钩子与健康度">
        <div className="badgeWrap">
          {[
            ['LADDER', d.LADDER_HOOK], ['FULL', d.FULL_HOOK], ['WARM', d.WARM_HOOK], ['PDO', d.PDO_HOOK],
            ['SVOOC_FULL', d.SVOOC_FULL_HOOK], ['SVOOC_WARM', d.SVOOC_WARM_HOOK],
          ].map(([name, v]) => <Badge key={name} size="sm" tone={v === '1' || v === '2' ? 'success' : 'neutral'} dot>{name} {v === '2' ? '全表' : v === '1' ? '启用' : '关'}</Badge>)}
        </div>
        {grid3([
          { label: '循环次数 BATT_CYCLE', value: (d.BATT_CYCLE || '—') + ' 次' },
          { label: '真实/标称 FCC', value: fcc ? fcc + ' mAh' : '—', sub: d.BATT_FCC ? '标称 ' + d.BATT_FCC + ' mAh' : undefined },
          { label: '电池 SOH', value: (d.BATT_SOH || '—') + '%' },
        ])}
      </Card>
    </div>
  );
}

export default function OverviewView() {
  return (
    <div className="stack">
      <DeviceIdentityCard />
      <OverviewContent />
    </div>
  );
}
