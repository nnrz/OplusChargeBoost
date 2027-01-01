import { useState } from 'react';
import { Card } from '@/components/arc/card/card';
import { Switch } from '@/components/arc/switch/switch';
import { Badge } from '@/components/arc/badge/badge';
import { Button } from '@/components/arc/button/button';
import { Alert } from '@/components/arc/alert/alert';
import { Accordion } from '@/components/arc/accordion/accordion';
import { Dialog, DialogContent } from '@/components/arc/dialog/dialog';
import { useApp } from '@/app-context';
import SegmentedControl from '@/components/arc/segmented-control/segmented-control';
import { DraftSwitch, DraftNumber, SwitchRow, LazyPanel } from '@/components/ui/controls';
import { describeUvStatus, getPolicy, getUvInfo, parseKV, formatCmdError, isCmdOk, formatHhmm, parseHhmmToInt } from '@/lib/parsers';

function TimeField({ field, label }: { field: string; label: string }) {
  const { draft, setField } = useApp();
  return (
    <label className="timeField">
      <span>{label}</span>
      <input
        type="time"
        aria-label={label}
        value={formatHhmm(draft[field], field.endsWith('START') ? 2300 : 700)}
        onChange={(e) => setField(field, parseHhmmToInt(e.currentTarget.value, draft[field]))}
      />
    </label>
  );
}


const MODE_OPTIONS = [
  { value: '0', label: '关闭' },
  { value: '1', label: '仅充电' },
  { value: '2', label: '始终开启' },
];

function ModeField({ field }: { field: string }) {
  const { draft, setField } = useApp();
  const value = String(draft[field] ?? 1);
  return (
    <div className="modeField">
      <div className="switchLabelLine"><span className="switchLabel">温控改写模式 (THERMAL_REWRITE_MODE)</span></div>
      <SegmentedControl
        label="温控改写模式"
        fullWidth
        options={MODE_OPTIONS}
        value={value}
        onValueChange={(v) => setField(field, Number(v))}
      />
      <p className="rowDesc">关闭：不改写；仅充电：充电时伪装温度并覆盖厂商温控配置；始终开启：未充电也保持伪装。安全墙触发时会自动撤销电池伪装。</p>
    </div>
  );
}

function ThermalRewriteCard({ showAccel }: { showAccel: boolean }) {
  const { status, draft } = useApp();
  const masterOn = draft.CHARGE_ACCEL_ENABLE === 1;
  const modeText = !masterOn ? '总开关关闭' : status.THERMAL_REWRITE_MODE === '2' ? '始终开启' : status.THERMAL_REWRITE_MODE === '0' ? '关闭' : '仅充电';
  const realT = status.THERMAL_SPOOF_REAL_BATT ? Number(status.THERMAL_SPOOF_REAL_BATT).toFixed(1) + ' °C' : '—';
  return (
    <Card title="温控改写加速" description="通过温区温度伪装与厂商温控配置覆盖提高充电电流；不包含刷新率改写" action={<Badge tone={!masterOn ? 'neutral' : status.THERMAL_REWRITE_MODE === '0' ? 'neutral' : status.THERMAL_WALL_LATCHED === '1' ? 'warning' : 'info'} pill>{modeText}</Badge>}>
      <Alert tone="warning" title="注意">温度伪装会让系统显示温度低于实际温度，存在过热风险；真实电池温度达到安全墙时会自动撤销电池伪装。异常发热请把模式切到“关闭”。</Alert>
      <DraftSwitch field="CHARGE_ACCEL_ENABLE" label="充电加速总开关 (CHARGE_ACCEL_ENABLE)" description="关闭后立即停用温控改写、厂商温控配置覆盖、亮屏快充与降流解锁并恢复原厂策略；开启后按下方各分项开关生效" badge={draft.CHARGE_ACCEL_ENABLE === 1 ? '已开启' : '已关闭'} badgeTone={draft.CHARGE_ACCEL_ENABLE === 1 ? 'success' : 'neutral'} />
      <ModeField field="THERMAL_REWRITE_MODE" />
      <div className="statPills">
        <span>作用域：<Badge size="sm" tone={status.THERMAL_SPOOF_ACTIVE === '1' ? 'success' : 'neutral'}>{status.THERMAL_SPOOF_SCOPES || '未生效'}</Badge></span>
        <span className="monoChip">真实电池 {realT}</span>
        <span className="monoChip">覆盖层 {status.THERMAL_OVERLAY_STATE || 'none'} {status.THERMAL_OVERLAY_MOUNTED || '0'}/{status.THERMAL_OVERLAY_COUNT || '0'}</span>
      </div>
      <div className="numGrid">
        <DraftNumber field="THERMAL_BATT_SPOOF" label="电池伪装温度 (THERMAL_BATT_SPOOF)" min={20} max={40} step={1} unit=" °C" description="目标温度 °C（20–40）" />
        <DraftNumber field="THERMAL_CORE_SPOOF" label="核心温区伪装 (THERMAL_CORE_SPOOF)" min={20} max={45} step={1} unit=" °C" />
        <DraftNumber field="THERMAL_NONCORE_SPOOF" label="非核心温区伪装 (THERMAL_NONCORE_SPOOF)" min={20} max={60} step={1} unit=" °C" />
        <DraftNumber field="THERMAL_REAL_STOP" label="真实温度安全墙 (THERMAL_REAL_STOP)" min={38} max={50} step={1} unit=" °C" description="真实电池温度达到该值时撤销电池伪装，回落 1°C 恢复" />
        <DraftNumber field="THERMAL_CURVE_OFFSET" label="充电曲线偏移 (THERMAL_CURVE_OFFSET)" min={0} max={300} step={10} />
      </div>
      <DraftSwitch field="THERMAL_OVERLAY_ENABLE" label="厂商温控配置覆盖 (THERMAL_OVERLAY_ENABLE)" description="改写 sys_high_temp_protect / sys_thermal_control_config / sys_thermal_config / devices_config.json / QEGA_Config.txt / charging_*.txt（不含 thermallevel_to_fps.xml）" badge={status.THERMAL_OVERLAY_STATE ? '覆盖: ' + status.THERMAL_OVERLAY_STATE : undefined} badgeTone="info" />
      {showAccel && (
        <>
          <DraftSwitch field="SCREEN_FAST_CHARGE" label="亮屏快充 (SCREEN_FAST_CHARGE)" description="亮屏时通过 ignore_screen_state 或 FCC 回写恢复高电流（仅 A17 直连路线生效）" badge={status.SCREEN_FC_WAY ? '方式: ' + status.SCREEN_FC_WAY : undefined} badgeTone="info" />
          <DraftSwitch field="COOL_DOWN_UNLOCK" label="降流解锁 (COOL_DOWN_UNLOCK)" description="充电中把 cool_down 写 0 并复查功率，无提升自动恢复并退避（仅 A17 直连路线生效）" badge={status.COOL_DOWN ? 'cool_down=' + status.COOL_DOWN : undefined} badgeTone="info" />
          <DraftSwitch field="A17_SCREEN_BOOST" label="A17 亮屏 AP 电流覆盖（实验） (A17_SCREEN_BOOST)" description="通过 kretprobe 将亮屏 ap_current 提升到 svooc_ibus_ma 上限；保留 max_curr/temp_curr 等原厂限制，默认关闭，仅 A17 直连路线生效" badge={draft.A17_SCREEN_BOOST === 1 ? '已开启' : '已关闭'} badgeTone={draft.A17_SCREEN_BOOST === 1 ? 'warning' : 'neutral'} />
        </>
      )}
    </Card>
  );
}

export default function TuningView() {
  const app = useApp();
  const { route, draft, status, resetConfig, runWebui, showToast } = app;
  const [dangerOpen, setDangerOpen] = useState(false);
  const [confirmReset, setConfirmReset] = useState(false);
  const [hookBusy, setHookBusy] = useState(false);

  const doHook = async (param: string, val: string) => {
    setHookBusy(true);
    try {
      const { res, kv } = await runWebui(['set_hook', param, val]);
      if (isCmdOk(res, kv)) showToast('内核钩子指令已执行', param + '=' + val);
      else showToast('钩子操作失败', formatCmdError(res, kv, 'set_hook 失败'));
      void parseKV;
    } finally { setHookBusy(false); }
  };

  if (route === 'a17') {
    return (
      <div className="stack">
        <Card title="A17 协议与直连上限" description="仅开放直连限流所需参数，其他参数保持不变">
          <DraftSwitch field="VOOC_ENABLE" label="VOOC 协议开关" description="控制 SVOOC/VOOC 直连限流协议开关（不受节点禁用能力位影响，保存时保持直连 CV 使能默认开启）" badge={draft.VOOC_ENABLE === 1 ? '已开启' : '已关闭'} badgeTone={draft.VOOC_ENABLE === 1 ? 'success' : 'neutral'} />
          <div className="numGrid">
            <DraftNumber field="SVOOC_CAP_MAX" label="SVOOC 直连电流上限 (SVOOC_CAP_MAX)" min={500} max={12700} step={100} unit=" mA" description="允许范围 500–12700 mA，高温或低电量阶段由守护自动回落" />
          </div>
        </Card>
        <Card title="温度保护阈值" description="直连守护超过退回温度时交还原厂，降到恢复温度后重新接管">
          <div className="numGrid">
            <DraftNumber field="ENGAGE_MAX_TEMP" label="退回阈值 (ENGAGE_MAX_TEMP)" min={30} max={49.5} step={0.5} scale={10} unit=" °C" />
            <DraftNumber field="ENGAGE_RESUME_TEMP" label="恢复阈值 (ENGAGE_RESUME_TEMP)" min={30} max={49.5} step={0.5} scale={10} unit=" °C" />
          </div>
        </Card>
        <ThermalRewriteCard showAccel />
        <Card title="恢复默认" action={<Button type="button" variant="secondary" size="sm" onClick={() => setConfirmReset(true)}>恢复默认参数</Button>}>
          <p className="mutedText">将重置配置文件中的参数为模块推荐默认值并重启策略评估。</p>
        </Card>
        <Dialog open={confirmReset} onOpenChange={setConfirmReset}>
          <DialogContent title="恢复默认配置？" description="当前未保存的草稿也会被重置，确定继续？">
            <div className="dialogActions">
              <Button variant="secondary" onClick={() => setConfirmReset(false)}>取消</Button>
              <Button variant="danger" onClick={() => { setConfirmReset(false); void resetConfig(); }}>确认恢复</Button>
            </div>
          </DialogContent>
        </Dialog>
      </div>
    );
  }

  if (route === 'generic') {
    return (
      <div className="stack">
        <Card title="通用限流参数" description="通过标准 Sysfs 限流节点施加电流上限">
          <DraftNumber field="GENERIC_CAP_MA" label="通用限流上限 (GENERIC_CAP_MA)" min={0} max={20000} step={100} unit=" mA" description="填 0 表示关闭限流并交还原厂；或填写 300–20000 mA。保存时始终提交该项。" />
          <div className="numGrid">
            <DraftNumber field="ENGAGE_MAX_TEMP" label="退回阈值 (ENGAGE_MAX_TEMP)" min={30} max={49.5} step={0.5} scale={10} unit=" °C" />
            <DraftNumber field="ENGAGE_RESUME_TEMP" label="恢复阈值 (ENGAGE_RESUME_TEMP)" min={30} max={49.5} step={0.5} scale={10} unit=" °C" />
          </div>
        </Card>
        <ThermalRewriteCard showAccel={false} />
      </div>
    );
  }

  const uv = getUvInfo(status);
  const uvDesc = describeUvStatus(status);
  const pol = getPolicy(status);
  const maxTempC = pol.engageMaxTemp / 10;
  const maxResumeC = Math.max(300, pol.engageMaxTemp - 1) / 10;
  const ufaDisabled = status.CAPS_UFCS_DISABLE === '1';
  const voocDisabled = status.CAPS_VOOC_DISABLE === '1';
  const ppsDisabled = status.CAPS_PPS_DISABLE === '1';

  return (
    <div className="stack">
      <Card title="快充协议开关" description="开关右侧胶囊显示节点能力与禁用状态">
        <DraftSwitch field="UFCS_ENABLE" label="UFCS 协议开关" description="允许融合快充 UFCS 闭环接管" badge={ufaDisabled ? '节点禁用中' : status.CAPS_UFCS === '1' ? '节点支持' : '无节点'} badgeTone={ufaDisabled ? 'warning' : 'info'} />
        <DraftSwitch field="VOOC_ENABLE" label="VOOC 协议开关" description="允许 VOOC / SVOOC 协议接管" badge={voocDisabled ? '节点禁用中' : status.CAPS_VOOC_CURR === '1' ? '节点支持' : '未检测到'} badgeTone={voocDisabled ? 'warning' : 'info'} />
        <DraftSwitch field="PPS_ENABLE" label="PPS 协议开关" description="允许 PPS 可编程电源闭环调压" badge={ppsDisabled ? '节点禁用中' : status.CAPS_PPS === '1' ? '节点支持' : '无节点'} badgeTone={ppsDisabled ? 'warning' : 'info'} />
        <DraftSwitch field="SVOOC_CV_ENABLE" label="SVOOC CV 使能开关" description="允许 SVOOC 阶段进入恒压电流控制" badge="SVOOC_CV" />
        <DraftSwitch field="PPS_55W_UNLOCK" label="PPS 55W 解锁开关 (PPS_55W_UNLOCK)" description="解锁更高 PPS 功率档位（仅适配器与内核支持时有效）" badge={status.POLICY_PPS_55W_UNLOCKABLE === '1' ? '可解锁' : '默认能力'} />
      </Card>

      <Card title="温控与夜间温控" description="目标平衡温度与高温退回/恢复阈值">
        <div className="numGrid">
          <DraftNumber field="THERMAL_TARGET" label="目标平衡温度 (THERMAL_TARGET)" min={30} max={maxTempC} step={0.5} scale={10} unit=" °C" />
          <DraftNumber field="DERATE_FLOOR_MA" label="温控降额下限 (DERATE_FLOOR_MA)" min={300} max={2000} step={50} unit=" mA" />
          <DraftNumber field="ENGAGE_MAX_TEMP" label="退回阈值 MAX_TEMP" min={35} max={maxTempC} step={0.5} scale={10} unit=" °C" />
          <DraftNumber field="ENGAGE_RESUME_TEMP" label="恢复阈值 RESUME_TEMP" min={30} max={maxResumeC} step={0.5} scale={10} unit=" °C" />
        </div>
        <div className="subDivider">
          <DraftSwitch field="NIGHT_THERMAL_ENABLE" label="夜间温控开关" description={status.NIGHT_ACTIVE === '1' ? '夜间温控当前生效中' : '在设定时间窗内使用夜间目标温度'} badge={status.NIGHT_ACTIVE === '1' ? '生效中' : undefined} badgeTone="info" />
          <div className="numGrid">
            <TimeField field="NIGHT_THERMAL_START" label="夜间开始时间 (NIGHT_THERMAL_START)" />
            <TimeField field="NIGHT_THERMAL_END" label="夜间结束时间 (NIGHT_THERMAL_END)" />
            <DraftNumber field="NIGHT_THERMAL_TARGET" label="夜间目标温度 (NIGHT_THERMAL_TARGET)" min={30} max={maxTempC} step={0.5} scale={10} unit=" °C" />
          </div>
        </div>
      </Card>

      <ThermalRewriteCard showAccel={false} />

      <Card title="协议电流上限与 CV" description="UFCS / PPS / SVOOC 电流封顶及恒压阈值">
        <div className="numGrid">
          <DraftNumber field="UFCS_CAP_MAX" label="UFCS 电流上限 (UFCS_CAP_MAX)" min={500} max={13000} step={100} unit=" mA" />
          <DraftNumber field="PPS_CAP_MAX" label="PPS 电流上限 (PPS_CAP_MAX)" min={500} max={13000} step={100} unit=" mA" />
          <DraftNumber field="SVOOC_CAP_MAX" label="SVOOC 电流上限 (SVOOC_CAP_MAX)" min={500} max={12700} step={100} unit=" mA" />
          <DraftNumber field="SOC_CV_ONLY" label="SOC 限压起点 (SOC_CV_ONLY)" min={0} max={100} unit=" %" />
          <DraftNumber field="VBAT_CV_ONLY" label="电压限压起点 (VBAT_CV_ONLY)" min={4000} max={4600} step={5} unit=" mV" />
          <DraftNumber field="MAX_REENGAGE" label="最大重接管次数 (MAX_REENGAGE)" min={0} max={20} unit=" 次" />
        </div>
      </Card>

      <Card title="壳温注入 / 旁路降压 / Timer Reset">
        <DraftSwitch field="SHELL_TEMP_INJECT" label="壳温注入开关 (SHELL_TEMP_INJECT)" description={status.SHELL_INJECT_STATE ? '当前状态: ' + status.SHELL_INJECT_STATE : '向系统壳温节点注入虚拟温度以触发温控降流'} badge={status.SHELL_INJECT_ACTIVE === '1' ? '注入中' : undefined} badgeTone="warning" />
        <DraftSwitch field="BYPASS_FORCE_BUCK" label="强制 Buck 旁路开关 (BYPASS_FORCE_BUCK)" description={status.PLC_STATUS ? 'PLC 状态: ' + status.PLC_STATUS : '开启后强制旁路供电'} badge={status.PLC_BYPASS === '1' ? '旁路中' : undefined} badgeTone="warning" />
        <DraftSwitch field="TIMER_RESET_ENABLE" label="Timer Reset 开关" description="充电器限流降档时自动模拟重插恢复功率" />
        <Accordion defaultOpen={-1} items={[
          { title: 'Timer Reset 高级参数 (TR)', content: <LazyPanel><div className="numGrid">
            <DraftNumber field="TIMER_RESET_INTERVAL" label="TR 间隔 (TIMER_RESET_INTERVAL)" min={30} max={900} unit=" s" />
            <DraftNumber field="TIMER_RESET_SOC" label="TR 触发 SOC (TIMER_RESET_SOC)" min={0} max={100} unit=" %" />
            <DraftNumber field="TIMER_RESET_MAX" label="TR 最大次数 (TIMER_RESET_MAX)" min={1} max={30} />
            <DraftNumber field="TIMER_RESET_PULSE_MS" label="TR 脉冲宽度 (TIMER_RESET_PULSE_MS)" min={200} max={5000} step={50} unit=" ms" />
            <DraftNumber field="TIMER_RESET_VBAT_MARGIN" label="TR 电压裕量 (TIMER_RESET_VBAT_MARGIN)" min={0} max={200} unit=" mV" />
          </div></LazyPanel> },
        ]} />
      </Card>

      <Card title="内核钩子控制" description="运行时 LADDER_HOOK 支持 0(关)/1(普通)/2(全表) 状态">
        <DraftSwitch field="LADDER_HOOK_ENABLE" label="阶梯钩子开关 (LADDER_HOOK_ENABLE)" description={'当前内核 LADDER_HOOK=' + (status.LADDER_HOOK ?? '—') + '（0=关 / 1=普通 / 2=全表）'} badge={'运行时 ' + (status.LADDER_HOOK || '0')} />
        <DraftSwitch field="FULL_HOOK_ENABLE" label="全量钩子开关 (FULL_HOOK_ENABLE)" description="启用 Full Hook 接管满充与电压表逻辑" badge={status.FULL_HOOK === '1' ? '运行中' : '未运行'} badgeTone={status.FULL_HOOK === '1' ? 'success' : 'neutral'} />
        <div className="btnWrap">
          <Button size="sm" variant="secondary" loading={hookBusy} onClick={() => void doHook('full', '0')}>停用 Full Hook</Button>
          <Button size="sm" variant="secondary" loading={hookBusy} onClick={() => void doHook('ladder', '0')}>停用阶梯钩子</Button>
          <Button size="sm" variant="ghost" loading={hookBusy} onClick={() => void doHook('reset', '1')}>重置阶梯校验</Button>
        </div>
      </Card>

      <Card title="Mode A1 欠压解容 (关机电压)" action={<Badge tone={uvDesc.tone} pill>{uvDesc.pill}</Badge>}>
        <p className="cardLead">{uvDesc.desc}</p>
        {uv.conflict !== 'none' && <Alert tone="warning" title="独立解容模块冲突">检测到 {uv.conflict} 正在运行，UV 解容已被后端强制停用。</Alert>}
        {uv.policyWarn && <Alert tone="warning" title="UV 策略告警">{uv.policyWarn}</Alert>}
        <div className="statPills">
          <span className="monoChip">UV_ACTIVE={status.UV_ACTIVE || '0'}</span>
          <span className="monoChip">安全范围 {uv.minMv || '—'}–{uv.maxMv || '—'} mV</span>
          <span className="monoChip">UV_EFF_SHUTDOWN_MV={status.UV_EFF_SHUTDOWN_MV || '—'}</span>
        </div>
        <SwitchRow label="启用 Mode A1 解容" field="UV_UNLOCK_ENABLE" description="下调软件欠压关机门槛以释放低电压段容量" checked={draft.UV_UNLOCK_ENABLE === 1} onChange={(on) => app.setField('UV_UNLOCK_ENABLE', on ? 1 : 0)}  />
        <div className="numGrid">
          <DraftNumber field="UV_TARGET_MV" label="目标关机电压 (UV_TARGET_MV)" min={uv.minMv || 2600} max={uv.maxMv || 3300} step={10} unit=" mV" description={uv.defaultTarget ? '默认目标 ' + uv.defaultTarget + ' mV，安全范围 ' + uv.minMv + '–' + uv.maxMv + ' mV' : '本机未提供范围信息'} />
        </div>
        <DraftSwitch field="UV_NO_SUPER_PS" label="禁用 1% 超级省电策略 (UV_NO_SUPER_PS)" description="避免系统在 1% 电量强制进入省电限制，保证解容段体验" />
      </Card>

      <Card title="高级 PID 与钩子参数" description="展开后可调整控制器增益、终止条件与阶梯参数">
        <Accordion defaultOpen={-1} items={[
          { title: 'PID 增益与终止参数', content: <LazyPanel><div className="numGrid">
            <DraftNumber field="KP" label="比例增益 KP" min={0} max={50} />
            <DraftNumber field="KI" label="积分增益 KI" min={0} max={50} />
            <DraftNumber field="KD" label="微分增益 KD" min={0} max={50} />
            <DraftNumber field="TERM_CURR" label="终止电流 TERM_CURR" min={100} max={5000} step={50} unit=" mA" />
            <DraftNumber field="TERM_SOC" label="终止电量 TERM_SOC" min={50} max={100} unit=" %" />
            <DraftNumber field="TERM_COUNT" label="终止确认拍数 TERM_COUNT" min={1} max={20} />
          </div></LazyPanel> },
          { title: '阶梯 / 斜坡 / 采样参数', content: <LazyPanel><div className="numGrid">
            <DraftNumber field="FULL_HOOK_MAX_TEMP" label="Full Hook 温度上限" min={30} max={maxTempC} scale={10} step={0.5} unit=" °C" />
            <DraftNumber field="LADDER_MV_MARGIN" label="阶梯电压裕量 LADDER_MV_MARGIN" min={1} max={60} unit=" mV" />
            <DraftNumber field="RAMP_COARSE_MA" label="粗调步长 RAMP_COARSE_MA" min={50} max={2000} step={50} unit=" mA" />
            <DraftNumber field="RAMP_COARSE_BELOW_PCT" label="粗调区间 SOC RAMP_COARSE_BELOW_PCT" min={10} max={100} unit=" %" />
            <DraftNumber field="GAUGE_RATE" label="电量计速率 GAUGE_RATE" min={100} max={5000} step={100} />
            <DraftNumber field="VOTABLE_DIV" label="分压系数 VOTABLE_DIV" min={1} max={2} />
          </div></LazyPanel> },
        ]} />
      </Card>

      <Card title="危险电压阈值" action={<Badge tone={dangerOpen ? 'warning' : 'neutral'} pill>{dangerOpen ? '已解锁' : '已锁定'}</Badge>}>
        <div className="switchRow">
          <div className="switchCopy">
            <span className="switchLabel">解锁危险电压阈值</span>
            <p className="rowDesc">高压阈值错误可能导致过压保护锁存，确认理解风险后再开启编辑。</p>
          </div>
          <Switch aria-label="解锁危险电压阈值" checked={dangerOpen} onCheckedChange={setDangerOpen} />
        </div>
        {dangerOpen ? (
          <div className="numGrid">
            <DraftNumber field="SETPOINT" label="恒压目标 SETPOINT" min={4300} max={4585} unit=" mV" />
            <DraftNumber field="PPS_SETPOINT" label="PPS 设定电压 PPS_SETPOINT" min={4200} max={4590} unit=" mV" />
            <DraftNumber field="FV_TARGET" label="FV 节点上限 FV_TARGET" min={4300} max={4600} unit=" mV" />
            <DraftNumber field="VOLT_MAX" label="急降阈值 VOLT_MAX" min={4300} max={4600} unit=" mV" />
            <DraftNumber field="WARN_ZONE" label="慢升区 WARN_ZONE" min={4200} max={4590} unit=" mV" />
            <DraftNumber field="STOP_ZONE" label="停升区 STOP_ZONE" min={4200} max={4595} unit=" mV" />
            <DraftNumber field="HARD_RED" label="硬红线 HARD_RED" min={4350} max={4595} unit=" mV" />
            <DraftNumber field="FAILSAFE" label="锁存线 FAILSAFE" min={4350} max={4600} unit=" mV" />
            <DraftNumber field="FAILSAFE_HOLD_TICKS" label="锁存保持拍数 FAILSAFE_HOLD_TICKS" min={1} max={10} />
            <DraftNumber field="FAILSAFE_RECOVER_MV" label="解锁恢复电压 FAILSAFE_RECOVER_MV" min={3800} max={4500} unit=" mV" />
          </div>
        ) : <p className="mutedText lockNote">高压阈值已锁定隐藏，开启上方解锁开关后再编辑。</p>}
      </Card>

      <Card title="恢复默认配置" action={<Button type="button" variant="secondary" size="sm" onClick={() => setConfirmReset(true)}>恢复默认配置</Button>}>
        <p className="mutedText">清空当前调参改动并将配置重置为模块出厂策略，同时清理已废弃参数。</p>
      </Card>

      <Dialog open={confirmReset} onOpenChange={setConfirmReset}>
        <DialogContent title="恢复默认配置？" description="将重置全部调参参数并放弃未保存修改。">
          <div className="dialogActions">
            <Button variant="secondary" onClick={() => setConfirmReset(false)}>取消</Button>
            <Button variant="danger" onClick={() => { setConfirmReset(false); void resetConfig(); }}>确认恢复</Button>
          </div>
        </DialogContent>
      </Dialog>
      <div className="saveHintSpacer" />
    </div>
  );
}
