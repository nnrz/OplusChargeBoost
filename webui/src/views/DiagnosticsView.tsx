import { useEffect, useMemo, useState } from 'react';
import { Card } from '@/components/arc/card/card';
import { Badge } from '@/components/arc/badge/badge';
import { Button } from '@/components/arc/button/button';
import { StatusDot } from '@/components/arc/status-dot/status-dot';
import { EmptyState } from '@/components/arc/empty-state/empty-state';
import SegmentedControl from '@/components/arc/segmented-control/segmented-control';
import { Dialog, DialogContent } from '@/components/arc/dialog/dialog';
import DeviceIdentityCard from '@/components/DeviceIdentityCard';
import { useApp } from '@/app-context';
import { filterLogLines, parseKV, parseA17Stat, parseA17FullStat, num, type KvMap } from '@/lib/parsers';

function parseStatInts(raw: string | undefined, labels: string[]): Array<{ label: string; value: string }> {
  const parts = String(raw || '').trim().split(/\s+/).filter(Boolean);
  return labels.map((label, i) => ({ label, value: parts[i] ?? '—' }));
}

function LogsCard() {
  const app = useApp();
  const [logsRaw, setLogsRaw] = useState('');
  const [filter, setFilter] = useState('all');
  const [search, setSearch] = useState('');
  const [loading, setLoading] = useState(false);

  const loadLogs = async () => {
    setLoading(true);
    try {
      const { res } = await app.runWebui(['logs', '120']);
      if (res.code === 0) {
        const kv = parseKV(res.out);
        setLogsRaw(kv._BODY || '');
      } else {
        app.showToast('刷新日志失败', res.err || 'exit=' + res.code);
      }
    } finally { setLoading(false); }
  };

  const source = logsRaw || app.diag.logText || '';
  const lines = useMemo(() => filterLogLines(source, filter as 'all' | 'events' | 'warn', search), [source, filter, search]);

  return (
    <Card title="运行日志" action={<Button size="sm" variant="secondary" loading={loading} onClick={() => void loadLogs()}>拉取 logs 120</Button>}>
      <SegmentedControl
        label="日志过滤"
        options={[{ value: 'all', label: '全部' }, { value: 'events', label: '事件' }, { value: 'warn', label: '告警' }]}
        value={filter}
        onValueChange={setFilter}
        fullWidth
      />
      <input className="searchInput" type="search" placeholder="搜索日志关键字…" aria-label="搜索日志" value={search} onChange={(e) => setSearch(e.currentTarget.value)} />
      <p className="mutedText">显示 {lines.length} 行日志片段</p>
      {lines.length > 0 ? <pre className="logBox">{lines.join('\n')}</pre> : <EmptyState title="没有匹配的日志" description="可切换过滤条件或重新拉取日志。" />}
    </Card>
  );
}

function ToolsCard() {
  const app = useApp();
  const [confirmAction, setConfirmAction] = useState<{ label: string; sub: string[] } | null>(null);
  const doOp = async (sub: string[]) => {
    const { res, kv } = await app.runWebui(sub);
    const { isCmdOk, formatCmdError } = await import('./diag-helpers');
    if (isCmdOk(res, kv)) {
      app.showToast('操作成功', sub[0] + ' 已执行');
      await app.refreshStatus();
      await app.refreshDiag();
    } else {
      app.showToast('操作失败', formatCmdError(res, kv, sub[0] + ' 失败'));
    }
  };
  return (
    <Card title="诊断与服务工具">
      <div className="btnWrap">
        <Button size="sm" variant="secondary" onClick={() => void app.runRecon()}>重新侦察 (recon)</Button>
        <Button size="sm" variant="secondary" onClick={() => void app.exportBundle()}>导出诊断包</Button>
        <Button size="sm" variant="secondary" onClick={() => void app.exportLog()}>导出日志</Button>
      </div>
      <div className="btnWrap">
        <Button size="sm" variant="ghost" onClick={() => setConfirmAction({ label: '重启充电控制服务', sub: ['restart_service'] })}>重启服务</Button>
        <Button size="sm" variant="ghost" onClick={() => setConfirmAction({ label: '清理强制写入节点', sub: ['clear_forces'] })}>清理强制写入</Button>
        <Button size="sm" variant="danger" onClick={() => setConfirmAction({ label: '停止并清理全部接管', sub: ['stop_and_clear'] })}>停止并清理</Button>
      </div>
      <Dialog open={!!confirmAction} onOpenChange={(o) => { if (!o) setConfirmAction(null); }}>
        <DialogContent title="确认执行操作" description={(confirmAction?.label || '') + '？执行后服务状态将立即改变。'}>
          <div className="dialogActions">
            <Button variant="secondary" onClick={() => setConfirmAction(null)}>取消</Button>
            <Button variant="danger" onClick={() => { const a = confirmAction; setConfirmAction(null); if (a) void doOp(a.sub); }}>确认执行</Button>
          </div>
        </DialogContent>
      </Dialog>
    </Card>
  );
}

function CsvSummaryCard() {
  const { diag, status } = useApp();
  const entries = diag.csvLines.map((l) => {
    const [name, rows] = l.slice(4).split('|');
    return { name, rows: num(rows, 0) };
  });
  return (
    <Card title="CSV 会话记录摘要" action={<Badge tone="neutral" pill>{entries.length} 份</Badge>}>
      <p className="mutedText">当前活动会话：{status.ACTIVE_CSV || '无（未在记录）'} · 完整曲线与导出请前往“记录”页。</p>
      {entries.length > 0 ? (
        <div className="kvList">
          {entries.slice(0, 10).map((e) => <div key={e.name} className="kvLine"><code>{e.name}</code><span>{e.rows} 行</span></div>)}
        </div>
      ) : <p className="mutedText">暂无 CSV 会话文件。</p>}
    </Card>
  );
}


function ThermalDiagCard({ d }: { d: KvMap }) {
  const modeText = d.THERMAL_REWRITE_MODE === '2' ? '始终开启' : d.THERMAL_REWRITE_MODE === '0' ? '关闭' : '仅充电';
  return (
    <Card title="温控改写与充电加速诊断" action={<Badge tone={d.THERMAL_REWRITE_MODE === '0' ? 'neutral' : d.THERMAL_WALL_LATCHED === '1' ? 'warning' : 'success'} pill>{modeText}</Badge>}>
      <div className="kvList">
        <div className="kvLine"><span>温控改写模式 THERMAL_REWRITE_MODE</span><strong>{d.THERMAL_REWRITE_MODE || '—'}</strong></div>
        <div className="kvLine"><span>伪装生效 / 作用域</span><strong>{d.THERMAL_SPOOF_ACTIVE || '0'} / {d.THERMAL_SPOOF_SCOPES || '—'}</strong></div>
        <div className="kvLine"><span>真实电池温度 / 安全墙</span><strong>{d.THERMAL_SPOOF_REAL_BATT ? (num(d.THERMAL_SPOOF_REAL_BATT, 0) / 10).toFixed(1) + ' °C' : '—'} / {d.THERMAL_REAL_STOP || '—'} °C{d.THERMAL_WALL_LATCHED === '1' ? '（已触发）' : ''}</strong></div>
        <div className="kvLine"><span>电池伪装目标 / 状态</span><strong>{d.THERMAL_SPOOF_TARGET_BATT || '—'} °C / {d.THERMAL_SPOOF_BATT_ON === '1' ? '已伪装' : '未伪装'}</strong></div>
        <div className="kvLine"><span>覆盖层状态 / 挂载 / 文件数</span><strong>{d.THERMAL_OVERLAY_STATE || 'none'} / {d.THERMAL_OVERLAY_MOUNTED || '0'} / {d.THERMAL_OVERLAY_COUNT || '0'}</strong></div>
        <div className="kvLine"><span>亮屏状态 / 亮屏快充方式</span><strong>{d.SCREEN_ON === '1' ? '亮屏' : '息屏'} / {d.SCREEN_FC_WAY || '未接管'}（目标 {d.SCREEN_FC_TARGET_MA || '—'} mA）</strong></div>
        <div className="kvLine"><span>降流解锁 cool_down / 状态</span><strong>{d.COOL_DOWN || '—'} / {d.COOL_DOWN_APPLIED === '1' ? '已写入 0' : '未触发'}</strong></div>
      </div>
    </Card>
  );
}

function DiagnosticsContent() {
  const app = useApp();
  const { route, status: d, diag, nodesRaw, loadNodes, nodesLoading, advRaw, loadAdv, advLoading } = app;

  useEffect(() => {
    if (route === 'voter') void loadAdv(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [route]);

  const nodesText = nodesRaw || (diag.favLines.length ? diag.favLines.join('\n') + '\n' + diag.effLines.join('\n') : '');
  const nodeLines = useMemo(() => nodesText.split(/\r?\n/).filter((l) => l.startsWith('FAV=') || l.startsWith('EFF=')), [nodesText]);
  const advKv = useMemo(() => parseKV(advRaw), [advRaw]);

  if (route === 'a17') {
    const st = parseA17Stat(d.A17_STAT);
    const fg = parseA17FullStat(d.A17_FULL_STAT);
    return (
      <div className="stack">
        <Card title="A17 直连状态诊断" action={<Badge tone={d.A17_DIRECT_READY === '1' && st.ok ? 'success' : 'warning'} pill>{d.A17_DIRECT_READY === '1' && st.ok ? '钩子就绪' : '钩子未就绪'}</Badge>}>
          <div className="kvList">
            <div className="kvLine"><span>服务进程 SVC_PID</span><strong>{d.SVC_PID || '0'} {num(d.SVC_PID, 0) > 0 ? '（运行中）' : '（未运行）'}</strong></div>
            <div className="kvLine"><span>当前直连上限 SVOOC_IBUS_MA</span><strong>{d.SVOOC_IBUS_MA || '0'} mA</strong></div>
            <div className="kvLine"><span>A17_STAT (ok seen capped)</span><code>{d.A17_STAT || '—'}</code></div>
            <div className="kvLine"><span>seen / capped</span><strong>{st.seen} / {st.capped}</strong></div>
            <div className="kvLine"><span>温度边界 ENGAGE_MAX / RESUME</span><strong>{(num(d.CFG_ENGAGE_MAX_TEMP, 495) / 10).toFixed(1)}°C / {(num(d.CFG_ENGAGE_RESUME_TEMP, 475) / 10).toFixed(1)}°C</strong></div>
            <div className="kvLine"><span>HT_HOLD / CTL_PHASE</span><strong>{d.HT_HOLD || '0'} / {d.CTL_PHASE || '—'}</strong></div>
            <div className="kvLine"><span>满充保护 A17_FULL_GUARD</span><strong>{d.A17_FULL_GUARD || '0'}</strong></div>
            <div className="kvLine"><span>A17_FULL_STAT</span><code>{d.A17_FULL_STAT || '—'}</code></div>
            <div className="kvLine"><span>租约 armed / seen / suppressed / passed</span><strong>{fg.armed} / {fg.seen} / {fg.suppressed} / {fg.passed}</strong></div>
          </div>
        </Card>
        <ThermalDiagCard d={d} />
        <CsvSummaryCard />
        <ToolsCard />
        <LogsCard />
      </div>
    );
  }

  if (route === 'generic') {
    return (
      <div className="stack">
        <Card title="通用模式诊断" action={<Badge tone="neutral" pill>{d.GENERIC_MODE || 'readonly'}</Badge>}>
          <div className="kvList">
            <div className="kvLine"><span>运行模式 GENERIC_MODE</span><strong>{d.GENERIC_MODE || 'readonly'}</strong></div>
            <div className="kvLine"><span>限流节点 GENERIC_NODE</span><code>{d.GENERIC_NODE || '未配置'}</code></div>
            <div className="kvLine"><span>原厂上限 / 最大支持</span><strong>{d.GENERIC_STOCK_MA || '—'} / {d.GENERIC_MAX_MA || '—'} mA</strong></div>
            <div className="kvLine"><span>当前生效限流 GENERIC_APPLIED_MA</span><strong>{d.GENERIC_APPLIED_MA || '0'} mA</strong></div>
            <div className="kvLine"><span>CTL_PHASE / SVC_PID</span><strong>{d.CTL_PHASE || '—'} / {d.SVC_PID || '0'}</strong></div>
          </div>
        </Card>
        <ThermalDiagCard d={d} />
        <CsvSummaryCard />
        <ToolsCard />
        <LogsCard />
      </div>
    );
  }

  const puc = parseStatInts(d.PUC_STAT, ['calls', 'patched', 'kprobe_ok', 'poisoned', 'src', 'desc_off', 'skipped', 'reason']);
  return (
    <div className="stack">
      <Card title="守护进程状态" action={<Button size="sm" variant="ghost" onClick={() => void app.refreshStatus()}>刷新状态</Button>}>
        <div className="procGrid">
          {[
            { label: '控制守护 SVC_PID', pid: d.SVC_PID },
            { label: '闭环进程 ZW_PID', pid: d.ZW_PID },
            { label: '等待进程 CW_PID', pid: d.CW_PID },
          ].map((p) => {
            const alive = num(p.pid, 0) > 0;
            return <div className="procItem" key={p.label}><StatusDot status={alive ? 'online' : 'offline'} tone={alive ? 'success' : 'danger'} /><div><strong>{p.pid || '0'}</strong><span>{p.label}</span></div></div>;
          })}
        </div>
      </Card>

      <ThermalDiagCard d={d} />

      <Card title="内核钩子统计" action={<Badge tone={d.HOOK_LOADED === '1' ? 'success' : 'warning'} pill>{d.HOOK_LOADED === '1' ? 'HOOK_LOADED=1' : '钩子未加载'}</Badge>}>
        <div className="kvList">
          <div className="kvLine"><span>PUC_STAT (calls/patched/kprobe/poison)</span><code>{d.PUC_STAT || '—'}</code></div>
          <div className="kvLine"><span>FULL_STAT (seen/blocked/kprobe_ok)</span><code>{d.FULL_STAT || '—'}</code></div>
          <div className="kvLine"><span>WARM_STAT</span><code>{d.WARM_STAT || '—'}</code></div>
          <div className="kvLine"><span>SVOOC_STAT</span><code>{d.SVOOC_STAT || '—'}</code></div>
          <div className="kvLine"><span>PDO_STAT</span><code>{d.PDO_STAT || '—'}</code></div>
          <div className="kvLine"><span>TFG_STAT (ok/temp01/seq)</span><code>{d.TFG_STAT || '—'}</code></div>
          <div className="kvLine"><span>PPS_UNLOCK_STAT</span><code>{d.PPS_UNLOCK_STAT || '—'}</code></div>
        </div>
        <p className="monoFoot">kprobe_ok={puc[2]?.value || '—'} · poisoned={puc[3]?.value || '—'} · LADDER_HOOK={d.LADDER_HOOK || '0'}</p>
      </Card>

      <Card title="votable 节点 FAV / EFF" action={<Button size="sm" variant="secondary" loading={nodesLoading} onClick={() => void loadNodes()}>刷新 nodes</Button>}>
        {nodeLines.length > 0 ? (
          <div className="nodeList">
            {nodeLines.map((line, i) => {
              const isFav = line.startsWith('FAV=');
              const parts = line.slice(4).split('|');
              return <div key={i} className="kvLine"><Badge size="sm" tone={isFav ? 'info' : 'success'}>{isFav ? 'FAV' : 'EFF'}</Badge><code>{parts[0]}</code><span>{isFav ? 'active=' + (parts[1] || '') + ' val=' + (parts.slice(2).join('|') || '') : (parts.slice(1).join('|') || '—')}</span></div>;
            })}
          </div>
        ) : <EmptyState title="尚未读取节点列表" description="点击右上角“刷新 nodes”通过 nodes 命令获取 votable 节点状态。" />}
      </Card>

      <Card
        title="适配器信息 adv_info"
        action={<div className="btnWrap tight">
          <Button size="sm" variant="ghost" loading={advLoading} onClick={() => void loadAdv(false)}>读取</Button>
          <Button size="sm" variant="secondary" loading={advLoading} onClick={() => void loadAdv(true)}>重新捕获 (refresh)</Button>
        </div>}
      >
        {advKv && advRaw ? (
          <div className="kvList">
            {Object.entries(advKv).filter(([k]) => k !== '_BODY').slice(0, 16).map(([k, v]) => <div className="kvLine" key={k}><span>{k}</span><code>{v}</code></div>)}
            {advKv._BODY && <pre className="logBox smallLog">{advKv._BODY}</pre>}
          </div>
        ) : <p className="mutedText">暂未获取适配器详情，点击“读取”加载 adv_info。</p>}
      </Card>

      <ToolsCard />
      <LogsCard />
    </div>
  );
}

export default function DiagnosticsView() {
  return (
    <div className="stack">
      <DeviceIdentityCard />
      <DiagnosticsContent />
    </div>
  );
}
