import { Card } from '@/components/arc/card/card';
import { Badge } from '@/components/arc/badge/badge';
import { Button } from '@/components/arc/button/button';
import DeviceIdentityCard from '@/components/DeviceIdentityCard';
import { useApp } from '@/app-context';
import {
  num, PROTO_MAP, VOTER_PHASE_MAP, a17PhaseInfo, genericPhaseInfo,
  parseA17Stat, parseA17FullStat,
} from '@/lib/parsers';

function temp01(value: string | undefined): string {
  if (!value) return '—';
  return (num(value, 0) / 10).toFixed(1) + ' °C';
}

function tempC(value: string | undefined): string {
  if (!value) return '—';
  return num(value, 0).toFixed(0) + ' °C';
}

function metricItems(items: Array<{ label: string; value: string; sub?: string }>) {
  return (
    <div className="metricGrid detailMetricGrid">
      {items.map((item) => (
        <div className="miniMetric" key={item.label}>
          <span className="miniLabel">{item.label}</span>
          <strong className="miniValue">{item.value}</strong>
          {item.sub && <span className="miniSub">{item.sub}</span>}
        </div>
      ))}
    </div>
  );
}

export default function DetailsView() {
  const { status: d, route, navigate } = useApp();
  const mode = d.THERMAL_REWRITE_MODE ?? '1';
  const masterOn = d.CFG_CHARGE_ACCEL_ENABLE !== '0';
  const modeText = !masterOn ? '总开关关闭' : mode === '2' ? '始终开启' : mode === '0' ? '关闭' : '仅充电';
  const realC = d.THERMAL_SPOOF_REAL_BATT
    ? num(d.THERMAL_SPOOF_REAL_BATT, 0)
    : (d.BATT_TEMP ? num(d.BATT_TEMP, 0) / 10 : null);
  const targetC = num(d.THERMAL_SPOOF_TARGET_BATT, 0);
  const battOn = masterOn && d.THERMAL_SPOOF_BATT_ON === '1';
  const delta = realC === null ? null : targetC - realC;
  const deltaText = delta === null ? '—' : (delta > 0 ? '+' : '') + delta.toFixed(1) + ' °C';
  const overlayState = d.THERMAL_OVERLAY_STATE === 'active' ? '已生效'
    : d.THERMAL_OVERLAY_STATE === 'partial' ? '部分生效' : '未生效';
  const fcState = d.SCREEN_FC_STATE || '';
  const screenWay = route !== 'a17' ? '不适用（仅 A17 直连）'
    : fcState === 'master_off' ? '总开关关闭'
    : fcState === 'disabled' ? '亮屏快充已关闭'
    : fcState === 'not_charging' ? '未充电'
    : fcState === 'screen_off' ? '屏幕未亮'
    : fcState === 'waiting' ? '等待 FCC 节点'
    : fcState === 'failed' ? '写入失败'
    : fcState === 'kernel' || d.SCREEN_FC_WAY === 'kernel' ? '内核参数'
    : fcState === 'fcc' || d.SCREEN_FC_WAY === 'fcc' ? 'FCC 回写'
    : fcState === 'bcc' || d.SCREEN_FC_WAY === 'bcc' ? 'bcc_current 回写'
    : '未接管';
  const phaseText = route === 'a17' ? a17PhaseInfo(d.CTL_PHASE || '').text
    : route === 'generic' ? genericPhaseInfo(d.CTL_PHASE || '').text
    : (VOTER_PHASE_MAP[d.CTL_PHASE || '']?.text || d.CTL_PHASE || '—');
  const a17Stat = parseA17Stat(d.A17_STAT);
  const a17Full = parseA17FullStat(d.A17_FULL_STAT);
  const routeText = route === 'voter' ? '闭环调压 (oplus-votable)'
    : route === 'a17' ? 'SVOOC 直连限流' : '通用标准 Sysfs';
  const protocol = PROTO_MAP[d.CHARGE_TYPE || '0'] || ('协议 ' + (d.CHARGE_TYPE || '—'));

  return (
    <div className="stack detailPage">
      <Card
        title="温控伪装前后对比"
        description="伪装前为真实电池温度；伪装后为当前目标温度。安全墙触发时会自动撤销电池伪装。"
        action={<Badge tone={!masterOn ? 'neutral' : d.THERMAL_WALL_LATCHED === '1' ? 'warning' : battOn ? 'success' : 'neutral'} dot pill>{modeText}</Badge>}
      >
        <div className="tempCompare">
          <div className="tempPanel tempBefore">
            <span className="tempLabel">伪装前 · 真实电池温度</span>
            <strong className="tempValue">{realC === null ? '—' : realC.toFixed(1) + ' °C'}</strong>
            <span className="tempHint">安全墙阈值 {num(d.THERMAL_REAL_STOP, 44)} °C</span>
          </div>
          <div className="tempArrow" aria-hidden="true">→</div>
          <div className="tempPanel tempAfter">
            <span className="tempLabel">伪装后 · 目标温度</span>
            <strong className="tempValue">{targetC > 0 ? targetC.toFixed(0) + ' °C' : '—'}</strong>
            <span className="tempHint">{battOn ? '电池伪装已挂载' : '当前未启用电池伪装'}</span>
          </div>
        </div>
        <div className="tempDeltaRow">
          <span>温差</span>
          <strong className={delta !== null && delta < 0 ? 'tempDown' : ''}>{deltaText}</strong>
          <span className="tempDeltaNote">真实温度 {realC === null ? '—' : realC.toFixed(1) + ' °C'} · 目标 {targetC > 0 ? targetC.toFixed(0) + ' °C' : '—'}</span>
        </div>
        <div className="statPills">
          <span>作用域：<Badge size="sm" tone={d.THERMAL_SPOOF_SCOPES ? 'success' : 'neutral'}>{d.THERMAL_SPOOF_SCOPES || '未生效'}</Badge></span>
          <span className="monoChip">安全墙 {d.THERMAL_WALL_LATCHED === '1' ? '已触发' : '正常'}</span>
          <span className="monoChip">覆盖层 {overlayState} {d.THERMAL_OVERLAY_MOUNTED || '0'}/{d.THERMAL_OVERLAY_COUNT || '0'}</span>
        </div>
        <div className="btnWrap">
          <Button size="sm" variant="secondary" onClick={() => navigate('tuning')}>调整加速设置</Button>
          <Button size="sm" variant="ghost" onClick={() => navigate('records')}>查看充电记录</Button>
        </div>
      </Card>

      <Card title="温控改写详情" action={<Badge tone={masterOn ? 'info' : 'neutral'} pill>{masterOn ? '总开关开启' : '总开关关闭'}</Badge>}>
        {metricItems([
          { label: '充电加速总开关', value: masterOn ? '开启' : '关闭', sub: 'CHARGE_ACCEL_ENABLE=' + (d.CFG_CHARGE_ACCEL_ENABLE || '1') },
          { label: '温控改写模式', value: modeText, sub: 'THERMAL_REWRITE_MODE=' + mode },
          { label: '生效作用域', value: d.THERMAL_SPOOF_SCOPES || '未生效', sub: d.THERMAL_SPOOF_ACTIVE === '1' ? '伪装已挂载' : '无伪装' },
          { label: '电池伪装目标', value: tempC(d.THERMAL_SPOOF_TARGET_BATT), sub: d.THERMAL_SPOOF_BATT_ON === '1' ? '已伪装' : '未伪装' },
          { label: '真实电池温度', value: realC === null ? '—' : realC.toFixed(1) + ' °C', sub: '安全墙 ' + num(d.THERMAL_REAL_STOP, 44) + ' °C' },
          { label: '安全墙锁存', value: d.THERMAL_WALL_LATCHED === '1' ? '已触发' : '正常', sub: '真实温度超限时撤销伪装' },
          { label: '厂商配置覆盖层', value: overlayState, sub: (d.THERMAL_OVERLAY_MOUNTED || '0') + ' / ' + (d.THERMAL_OVERLAY_COUNT || '0') + ' 个文件' },
          { label: '充电曲线偏移', value: num(d.CFG_THERMAL_CURVE_OFFSET, 120) + ' 档', sub: 'THERMAL_CURVE_OFFSET' },
          { label: '电池伪装目标配置', value: num(d.CFG_THERMAL_BATT_SPOOF, 30) + ' °C', sub: 'THERMAL_BATT_SPOOF' },
        ])}
      </Card>

      <Card title="充电加速详情" action={<Badge tone={d.SCREEN_FC_WAY ? 'success' : 'neutral'} pill>{screenWay}</Badge>}>
        {metricItems([
          { label: '屏幕状态', value: d.SCREEN_ON === '1' ? '亮屏' : '息屏', sub: 'SCREEN_ON=' + (d.SCREEN_ON || '—') },
          { label: '亮屏快充', value: d.CFG_SCREEN_FAST_CHARGE === '0' ? '关闭' : '开启', sub: 'SCREEN_FAST_CHARGE' },
          { label: '快充接管方式', value: screenWay, sub: 'SCREEN_FC_WAY=' + (d.SCREEN_FC_WAY || '—') },
          { label: 'FCC 目标电流', value: d.SCREEN_FC_TARGET_MA ? d.SCREEN_FC_TARGET_MA + ' mA' : '—', sub: 'SCREEN_FC_TARGET_MA' },
          { label: '降流解锁', value: d.CFG_COOL_DOWN_UNLOCK === '0' ? '关闭' : '开启', sub: 'COOL_DOWN_UNLOCK' },
          { label: 'cool_down 当前值', value: d.COOL_DOWN || '—', sub: d.COOL_DOWN_APPLIED === '1' ? '已写入 0' : '未写入 0' },
        ])}
      </Card>

      <Card title="充电与电池遥测" action={<Badge tone="info" pill>{protocol}</Badge>}>
        {metricItems([
          { label: '电池包功率', value: (Math.abs(num(d.PACK_MW, 0)) / 1000).toFixed(1) + ' W', sub: 'PACK_MW' },
          { label: '适配器功率', value: (num(d.ADAPTER_POWER, 0) / 1000).toFixed(1) + ' W', sub: 'ADAPTER_POWER' },
          { label: 'VBAT 电压', value: (num(d.VBAT_MV, 0) / 1000).toFixed(3) + ' V', sub: d.VBAT_MV || '—' },
          { label: 'IBAT 电流', value: (Math.abs(num(d.IBAT_MA, 0)) / 1000).toFixed(2) + ' A', sub: num(d.IBAT_MA, 0) < 0 ? '充电中' : '放电/静置' },
          { label: 'VBUS 电压', value: (num(d.VBUS_MV, 0) / 1000).toFixed(2) + ' V', sub: d.VBUS_MV || '—' },
          { label: 'UI / 电池 SOC', value: (d.UI_SOC || '—') + '% / ' + (d.BATT_SOC || '—') + '%' },
          { label: '主电池温度', value: temp01(d.BATT_TEMP), sub: 'BATT_TEMP' },
          ...(d.CELL_SERIES === '2' ? [{ label: '副电池温度', value: temp01(d.SUB_BATT_TEMP), sub: 'SUB_BATT_TEMP' }] : []),
          { label: '壳体温度', value: temp01(d.SHELL_TEMP), sub: 'SHELL_TEMP' },
          { label: '充电协议', value: protocol, sub: 'CHARGE_TYPE=' + (d.CHARGE_TYPE || '—') },
          { label: '有线接入', value: d.WIRED_ONLINE === '1' ? '已接入' : '未接入', sub: 'WIRED_ONLINE=' + (d.WIRED_ONLINE || '—') },
        ])}
      </Card>

      <Card title="系统与运行信息" action={<Badge tone="neutral" pill>{routeText}</Badge>}>
        {metricItems([
          { label: '当前阶段', value: phaseText, sub: 'CTL_PHASE=' + (d.CTL_PHASE || '—') },
          { label: '服务进程 PID', value: d.SVC_PID || '—', sub: 'SVC_PID' },
          { label: '内核钩子', value: d.HOOK_LOADED === '1' ? '已加载' : '未加载', sub: 'HOOK_LOADED' },
          { label: 'A17 直连就绪', value: d.A17_DIRECT_READY === '1' ? '就绪' : '未就绪', sub: 'A17_STAT ok=' + a17Stat.ok + ' seen=' + a17Stat.seen + ' capped=' + a17Stat.capped },
          { label: 'A17 满充保护', value: d.A17_FULL_GUARD === '1' ? (a17Full.armed === 1 ? '租约有效' : '未激活') : '默认关闭', sub: 'A17_FULL_STAT' },
          { label: '模块版本', value: d.MOD_VERSION || '—', sub: 'MOD_VERSION' },
          { label: '设备型号', value: d.DEVICE_MODEL || '—', sub: 'DEVICE_MODEL' },
          { label: '设备代号', value: d.DEVICE_PRODUCT || '—', sub: 'DEVICE_PRODUCT' },
          { label: 'SoC / KMI', value: (d.SOC_VENDOR || '—') + ' · ' + (d.KMI_KEY || '—'), sub: 'SOC_VENDOR / KMI_KEY' },
          { label: '记录保留数量', value: d.CFG_CSV_RETENTION_COUNT || '30', sub: 'CSV_RETENTION_COUNT（0=不限制）' },
        ])}
      </Card>

      <DeviceIdentityCard />
    </div>
  );
}
