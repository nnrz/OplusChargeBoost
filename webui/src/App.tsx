import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import './components/arc/foundation.css';
import '@/styles.css';
import '@/coui.css';
import { modelDisplayText } from '@/components/DeviceIdentityCard';
import { Badge } from '@/components/arc/badge/badge';
import { Button } from '@/components/arc/button/button';
import { Alert } from '@/components/arc/alert/alert';
import Toast from '@/components/arc/toast/toast';
import { SunMoonIcon } from '@/components/arc/icon-morph/icon-morph';
import { Icon } from '@/components/arc/lib/icons';
import { Home01Icon, InformationCircleIcon, Settings02Icon, Analytics01Icon, Activity01Icon, BatteryCharging01Icon } from '@hugeicons/core-free-icons';
import { AppContext, type RouteKind, type TabKey, type CsvDetail } from './app-context';
import {
  execAsync, buildWebuiCommand, buildBinCommand, setConfCommand, shellQuote,
  resolveModuleDir, hasKsuBridge, enqueueMutation, type ExecResult,
} from './lib/bridge';
import {
  parseKV, parseDiag, isCmdOk, parseCsvListEntries, parseCsvPoints, isValidCsvName,
  formatCmdError, getPolicy, getUvInfo, validateConfBeforeSave, type KvMap,
} from './lib/parsers';
import { configFromStatus, computeDirtyPairs } from './lib/config';
import { MockBackend } from './lib/mock';
import { NoticeProvider, DismissibleNotice, RestoreNoticesButton } from './components/notices';
import OverviewView from './views/OverviewView';
import DetailsView from '@/views/DetailsView';
import TuningView from './views/TuningView';
import RecordsView from './views/RecordsView';
import DiagnosticsView from './views/DiagnosticsView';

const MUTATION_SUBS = new Set(['set_conf', 'reset_conf', 'set_hook', 'stop_and_clear', 'restart_service', 'clear_forces', 'csv_delete', 'csv_prune_empty', 'export']);

const NAV_ITEMS = [
  { key: 'overview' as TabKey, label: '主页', icon: Home01Icon },
  { key: 'details' as TabKey, label: '详细信息', icon: InformationCircleIcon },
  { key: 'tuning' as TabKey, label: '调参', icon: Settings02Icon },
  { key: 'records' as TabKey, label: '记录', icon: Analytics01Icon },
  { key: 'diag' as TabKey, label: '诊断', icon: Activity01Icon },
];

export interface AppProps {
  initialStatus?: KvMap;
  initialDiag?: string;
  executor?: (cmd: string) => Promise<ExecResult>;
  initialTab?: TabKey;
  previewMode?: boolean;
  pollIntervalMs?: number;
}

export default function App(props: AppProps) {
  return (
    <NoticeProvider>
      <AppInner {...props} />
    </NoticeProvider>
  );
}

function AppInner(props: AppProps) {
  const ksuPresent = hasKsuBridge();
  const preview = props.previewMode ?? (!ksuPresent && !props.executor && !props.initialStatus);
  const mockBackend = useMemo(() => new MockBackend('voter'), []);
  const executor = useCallback((cmd: string) => {
    if (props.executor) return props.executor(cmd);
    if (preview) return mockBackend.run(cmd);
    return execAsync(cmd);
  }, [props.executor, preview, mockBackend]);

  const moduleDir = useMemo(() => resolveModuleDir(), []);
  const [status, setStatus] = useState<KvMap>(() => props.initialStatus ? { ...props.initialStatus } : (preview ? { ...mockBackend.status } : {}));
  const statusRef = useRef(status);
  statusRef.current = status;
  const route: RouteKind = status.PLATFORM_ROUTE === 'a17-svooc-cap-only' ? 'a17' : status.PLATFORM_ROUTE === 'generic-sysfs' ? 'generic' : 'voter';
  const routeRef = useRef(route);
  routeRef.current = route;

  const [theme, setTheme] = useState<'light' | 'dark'>(() => {
    try { return localStorage.getItem('opluschargeboost_theme') === 'light' ? 'light' : 'dark'; } catch { return 'dark'; }
  });
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    document.documentElement.dataset.accent = 'blue';
    try { localStorage.setItem('opluschargeboost_theme', theme); } catch { /* ignore */ }
  }, [theme]);

  const [tab, setTab] = useState<TabKey>(props.initialTab || 'overview');
  const [diagRaw, setDiagRaw] = useState<string>(() => props.initialDiag || '');
  const diag = useMemo(() => parseDiag(diagRaw), [diagRaw]);
  const diagRef = useRef(diagRaw); diagRef.current = diagRaw;

  const [nodesRaw, setNodesRaw] = useState('');
  const [nodesLoading, setNodesLoading] = useState(false);
  const [advRaw, setAdvRaw] = useState('');
  const [advLoading, setAdvLoading] = useState(false);

  const initialCfg = useMemo(() => configFromStatus(status), []); // eslint-disable-line react-hooks/exhaustive-deps
  const [baseline, setBaseline] = useState<Record<string, number>>(initialCfg);
  const baselineRef = useRef(baseline);
  baselineRef.current = baseline;
  const [draft, setDraft] = useState<Record<string, number>>(initialCfg);
  const draftRef = useRef(draft); draftRef.current = draft;
  const dirtyRef = useRef<Set<string>>(new Set());
  const [dirtyCount, setDirtyCount] = useState(0);
  const [saving, setSaving] = useState(false);

  const [filterEmpty, setFilterEmptyState] = useState<boolean>(() => {
    try { return localStorage.getItem('opluschargeboost_filter_empty_csv') !== '0'; } catch { return true; }
  });
  const setFilterEmpty = useCallback((next: boolean) => {
    setFilterEmptyState(next);
    try { localStorage.setItem('opluschargeboost_filter_empty_csv', next ? '1' : '0'); } catch { /* ignore */ }
  }, []);
  const [selectedCsv, setSelectedCsv] = useState<string>('');
  const selectedCsvRef = useRef(selectedCsv); selectedCsvRef.current = selectedCsv;
  const [csvDetail, setCsvDetail] = useState<CsvDetail | null>(null);
  const [csvLoading, setCsvLoading] = useState(false);
  const csvInFlight = useRef(false);

  const [toast, setToast] = useState<{ key: number; title: string; description?: string } | null>(null);
  const toastSeq = useRef(0);
  const toastTimer = useRef<number | null>(null);
  const showToast = useCallback((title: string, description?: string) => {
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    setToast({ key: ++toastSeq.current, title, description });
    toastTimer.current = window.setTimeout(() => setToast(null), 5200);
  }, []);

  const refreshStatus = useCallback(async () => {
    const res = await executor(buildWebuiCommand(['status'], moduleDir));
    const kv = parseKV(res.out);
    if (res.code === 0 && kv.RESULT === 'ok') {
      setStatus(kv);
      statusRef.current = kv;
      const serverCfg = configFromStatus(kv);
      setBaseline(serverCfg);
      setDraft((prev) => {
        const next = { ...serverCfg };
        for (const k of dirtyRef.current) next[k] = prev[k];
        return next;
      });
    }
  }, [executor, moduleDir]);

  const refreshDiag = useCallback(async () => {
    const res = await executor(buildWebuiCommand(['diag'], moduleDir));
    if (res.code === 0) setDiagRaw(res.out);
  }, [executor, moduleDir]);

  const runWebui = useCallback(async (subArgs: string[], forceMutation?: boolean) => {
    const cmd = buildWebuiCommand(subArgs, moduleDir);
    const isMut = forceMutation ?? MUTATION_SUBS.has(subArgs[0] || '');
    const res = isMut ? await enqueueMutation(() => executor(cmd)) : await executor(cmd);
    return { res, kv: parseKV(res.out) };
  }, [executor, moduleDir]);

  // Initial data load (status refresh for non-mock, diag).
  useEffect(() => {
    if (!props.initialStatus) void refreshStatus();
    if (!props.initialDiag) void refreshDiag();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Non-overlapping status polling every 2500ms.
  const statusBusy = useRef(false);
  useEffect(() => {
    const period = props.pollIntervalMs === undefined ? 2500 : props.pollIntervalMs;
    if (period <= 0) return;
    const id = window.setInterval(() => {
      if (statusBusy.current || document.hidden) return;
      statusBusy.current = true;
      refreshStatus().finally(() => { statusBusy.current = false; });
    }, period);
    return () => window.clearInterval(id);
  }, [props.pollIntervalMs, refreshStatus]);

  // Diag refresh on tab switch to records/diag or route change.
  useEffect(() => {
    if (tab === 'records' || tab === 'diag') void refreshDiag();
  }, [tab, route, refreshDiag]);

  // Keep session list fresh on records tab while an active recording exists.
  useEffect(() => {
    if (tab !== 'records') return;
    const id = window.setInterval(() => { if (!document.hidden) void refreshDiag(); }, 5000);
    return () => window.clearInterval(id);
  }, [tab, refreshDiag]);

  // Auto-select ACTIVE_CSV or newest visible session when list updates.
  useEffect(() => {
    const { visible } = parseCsvListEntries(diag.csvLines, filterEmpty, status.ACTIVE_CSV || '');
    const active = status.ACTIVE_CSV || '';
    const cur = selectedCsvRef.current;
    const curStillVisible = visible.some((s) => s.name === cur);
    let next = cur;
    if (!cur || !curStillVisible) {
      next = (active && visible.some((s) => s.name === active) ? active : visible[0]?.name) || '';
      if (!next && filterEmpty) next = ''; // keep empty state when only 1-row sessions exist
    }
    if (next !== cur) {
      selectedCsvRef.current = next;
      setSelectedCsv(next);
    }
  }, [diag.csvLines, filterEmpty, status.ACTIVE_CSV]);

  const loadCsv = useCallback(async (file: string, silent = false) => {
    if (!isValidCsvName(file)) return false;
    if (csvInFlight.current) return false;
    csvInFlight.current = true;
    if (!silent) setCsvLoading(true);
    try {
      const { res, kv } = await runWebui(['csv_read', shellQuote(file)]);
      if (!isCmdOk(res, kv)) {
        if (!silent) showToast('读取充电记录失败', formatCmdError(res, kv, '读取失败'));
        return false;
      }
      const rawLines = (kv._BODY || '').split(/\r?\n/).filter(Boolean);
      const points = parseCsvPoints(rawLines, Number(kv.CELL_SERIES || statusRef.current.CELL_SERIES || 2), 2);
      setCsvDetail({ file, kv, points });
      return true;
    } finally {
      csvInFlight.current = false;
      if (!silent) setCsvLoading(false);
    }
  }, [runWebui, showToast]);

  useEffect(() => {
    if (tab === 'records' && selectedCsv) void loadCsv(selectedCsv, false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedCsv, tab === 'records']);

  // Live CSV refresh ~5s when viewing the active session on visible tab.
  useEffect(() => {
    if (tab !== 'records' || !selectedCsv) return;
    const isLive = selectedCsv === (status.ACTIVE_CSV || '') || !status.ACTIVE_CSV;
    if (!isLive) return;
    const id = window.setInterval(() => {
      if (document.hidden || csvInFlight.current) return;
      void loadCsv(selectedCsv, true);
    }, 5000);
    return () => window.clearInterval(id);
  }, [tab, selectedCsv, status.ACTIVE_CSV, loadCsv]);

  // Clear stale detail if switching to an empty selection.
  useEffect(() => {
    if (!selectedCsv) setCsvDetail(null);
  }, [selectedCsv]);

  const setField = useCallback((key: string, value: number) => {
    if (!Number.isFinite(value)) return;
    const rounded = Math.round(value);
    if (rounded === baselineRef.current[key]) {
      dirtyRef.current.delete(key);
    } else {
      dirtyRef.current.add(key);
    }
    setDraft((prev) => ({ ...prev, [key]: rounded }));
    setDirtyCount(dirtyRef.current.size);
  }, []);

  const discardDraft = useCallback(() => {
    dirtyRef.current.clear();
    setDraft({ ...baseline });
    setDirtyCount(0);
  }, [baseline]);

  const saveDraft = useCallback(async () => {
    if (saving) return;
    const pol = getPolicy(statusRef.current);
    const uv = getUvInfo(statusRef.current);
    const pairs = computeDirtyPairs(draftRef.current, baseline);
    if (routeRef.current === 'generic' && !pairs.some(([k]) => k === 'GENERIC_CAP_MA')) {
      pairs.push(['GENERIC_CAP_MA', Math.round(draftRef.current.GENERIC_CAP_MA ?? 0)]);
    }
    if (routeRef.current === 'a17' && pairs.some(([k]) => k === 'VOOC_ENABLE') && draftRef.current.SVOOC_CV_ENABLE !== 1) {
      pairs.push(['SVOOC_CV_ENABLE', 1]);
      draftRef.current = { ...draftRef.current, SVOOC_CV_ENABLE: 1 };
      dirtyRef.current.add('SVOOC_CV_ENABLE');
    }
    if (pairs.length === 0 && routeRef.current !== 'generic') {
      dirtyRef.current.clear();
      setDirtyCount(0);
      return;
    }
    const dirtySet = dirtyRef.current;
    const touchedNightWin = dirtySet.has('NIGHT_THERMAL_START') || dirtySet.has('NIGHT_THERMAL_END');
    const touchedUv = dirtySet.has('UV_UNLOCK_ENABLE') || dirtySet.has('UV_TARGET_MV') || dirtySet.has('UV_NO_SUPER_PS');
    const err = validateConfBeforeSave(draftRef.current, pol, {
      touchedNightWin, touchedUv, uv, route: routeRef.current,
    });
    if (err) { showToast('参数校验未通过', err); return; }
    setSaving(true);
    try {
      const cmd = setConfCommand(pairs, moduleDir);
      const res = preview || props.executor
        ? (preview ? await enqueueMutation(() => executor(cmd)) : await enqueueMutation(() => executor(cmd)))
        : await enqueueMutation(() => executor(cmd));
      const kv = parseKV(res.out);
      if (res.code !== 0 || kv.RESULT !== 'ok') {
        showToast('保存失败', formatCmdError(res, kv, '写入配置失败'));
        return;
      }
      for (const [k] of pairs) dirtyRef.current.delete(k);
      setBaseline(configFromStatus(statusRef.current));
      setDirtyCount(dirtyRef.current.size);
      setDraft((prev) => ({ ...prev }));
      await refreshStatus();
      await refreshDiag();
      if (preview) {
        showToast('预览模式：已模拟保存', '当前处于浏览器预览模式，配置未写入设备');
      } else if (kv.DEFERRED_HIGH_TEMP === '1') {
        showToast('配置已保存（高温暂缓生效）', '当前电池温度偏高，待温度回落后自动应用部分限流参数');
      } else if (kv.REPLUG_REQUIRED === '1') {
        showToast('配置已保存', '部分协议参数已变更，请重新插拔充电器后生效');
      } else {
        showToast('配置已保存，约 2 秒内生效');
      }
      void baseline;
    } finally {
      setSaving(false);
    }
  }, [saving, baseline, moduleDir, preview, props.executor, executor, refreshStatus, refreshDiag, showToast]);

  const resetConfig = useCallback(async () => {
    const { res, kv } = await runWebui(['reset_conf']);
    if (!isCmdOk(res, kv)) { showToast('恢复默认失败', formatCmdError(res, kv, '操作失败')); return; }
    dirtyRef.current.clear();
    setDirtyCount(0);
    await refreshStatus();
    await refreshDiag();
    showToast('已恢复默认配置');
  }, [runWebui, refreshStatus, refreshDiag, showToast]);

  const loadNodes = useCallback(async () => {
    if (routeRef.current !== 'voter') return;
    setNodesLoading(true);
    try {
      const { res, kv } = await runWebui(['nodes']);
      if (res.code === 0 && kv.RESULT === 'ok') setNodesRaw(res.out);
      else showToast('读取节点失败', formatCmdError(res, kv, '读取失败'));
    } finally { setNodesLoading(false); }
  }, [runWebui, showToast]);

  const loadAdv = useCallback(async (refresh = false) => {
    setAdvLoading(true);
    try {
      const subArgs = refresh ? ['adv_info', 'refresh'] : ['adv_info'];
      const { res, kv } = await runWebui(subArgs, false);
      if (res.code === 0) setAdvRaw(res.out);
      else showToast('读取适配器信息失败', formatCmdError(res, kv, '读取失败'));
    } finally { setAdvLoading(false); }
  }, [runWebui, showToast]);

  const selectCsv = useCallback((file: string) => {
    selectedCsvRef.current = file;
    setSelectedCsv(file);
  }, []);

  const pruneCsv = useCallback(async () => {
    const { res, kv } = await runWebui(['csv_prune_empty']);
    if (!isCmdOk(res, kv)) {
      showToast('清理空记录失败', formatCmdError(res, kv, '当前后端可能不支持该命令'));
      return;
    }
    await refreshDiag();
    showToast('已清理空会话', '删除 ' + (kv.DELETED || '0') + ' 份，保留 ' + (kv.SKIPPED || '0') + ' 份');
  }, [runWebui, refreshDiag, showToast]);

  const deleteCsv = useCallback(async (file: string) => {
    if (!isValidCsvName(file)) return false;
    const { res, kv } = await runWebui(['csv_delete', shellQuote(file)]);
    if (!isCmdOk(res, kv)) {
      showToast('删除记录失败', formatCmdError(res, kv, '删除失败'));
      return false;
    }
    if (selectedCsvRef.current === file) {
      selectedCsvRef.current = '';
      setSelectedCsv('');
      setCsvDetail(null);
    }
    await refreshDiag();
    showToast('已删除充电记录', file);
    return true;
  }, [runWebui, refreshDiag, showToast]);

  const exportCsv = useCallback(async (file: string) => {
    const { res, kv } = await runWebui(['export', 'csv', shellQuote(file)]);
    if (!isCmdOk(res, kv)) { showToast('导出 CSV 失败', formatCmdError(res, kv, '导出失败')); return; }
    showToast('CSV 已导出到 Download', kv.PATH || '已复制到导出目录');
  }, [runWebui, showToast]);

  const exportBundle = useCallback(async () => {
    const { res, kv } = await runWebui(['export', 'bundle']);
    if (!isCmdOk(res, kv)) { showToast('导出诊断包失败', formatCmdError(res, kv, '导出失败')); return; }
    showToast('诊断包已导出到 Download', kv.PATH || '导出成功');
  }, [runWebui, showToast]);

  const exportLog = useCallback(async () => {
    const { res, kv } = await runWebui(['export', 'log']);
    if (!isCmdOk(res, kv)) { showToast('导出日志失败', formatCmdError(res, kv, '导出失败')); return; }
    showToast('日志已导出到 Download', kv.PATH || '导出成功');
  }, [runWebui, showToast]);

  const runRecon = useCallback(async () => {
    const cmd = buildBinCommand(['recon'], moduleDir);
    const res = preview ? { code: 0, out: 'RESULT=ok\n', err: '' } : await enqueueMutation(() => executor(cmd));
    const kv = parseKV(res.out);
    if (res.code === 0) showToast('重新侦察完成', '设备节点与充电能力已重新探测');
    else showToast('侦察失败', formatCmdError(res, kv, 'recon 执行失败'));
    await refreshStatus();
  }, [moduleDir, preview, executor, refreshStatus, showToast]);

  const navigate = useCallback((next: TabKey) => setTab(next), []);
  const ctxValue = useMemo(() => ({
    status, route, preview, moduleDir, diag, nodesRaw, nodesLoading, loadNodes, advRaw, advLoading, loadAdv,
    draft, baseline, setField, dirtyCount, discardDraft, saveDraft, saving, resetConfig,
    filterEmpty, setFilterEmpty, selectedCsv, selectCsv, csvDetail, csvLoading, loadCsv,
    pruneCsv, deleteCsv, exportCsv, exportBundle, exportLog, runRecon, runWebui,
    showToast, refreshStatus, refreshDiag, navigate,
  }), [
    status, route, preview, moduleDir, diag, nodesRaw, nodesLoading, loadNodes, advRaw, advLoading, loadAdv,
    draft, baseline, setField, dirtyCount, discardDraft, saveDraft, saving, resetConfig,
    filterEmpty, setFilterEmpty, selectedCsv, selectCsv, csvDetail, csvLoading, loadCsv,
    pruneCsv, deleteCsv, exportCsv, exportBundle, exportLog, runRecon, runWebui,
    showToast, refreshStatus, refreshDiag, navigate,
  ]);

  const routeLabel = route === 'voter' ? '闭环调压' : route === 'a17' ? 'A17 直连限流' : '通用 Sysfs';
  const phaseStopped = status.CTL_PHASE === 'stopped' || (route !== 'voter' ? status.SVC_PID === '0' : false);
  const uvConflict = status.UV_CONFLICT && status.UV_CONFLICT !== 'none';

  const tabLabel = NAV_ITEMS.find((item) => item.key === tab)?.label || '主页';
  const view = tab === 'overview' ? <OverviewView />
    : tab === 'details' ? <DetailsView />
    : tab === 'tuning' ? <TuningView />
    : tab === 'records' ? <RecordsView />
    : <DiagnosticsView />;

  return (
    <AppContext.Provider value={ctxValue}>
      <div className="couiShell">
        <aside className="couiSidebar">
          <div className="couiBrand">
            <div className="couiBrandMark"><Icon icon={BatteryCharging01Icon} size={20} /></div>
            <div className="couiBrandText">
              <strong>OplusChargeBoost</strong>
              <span>COUI · {status.MOD_VERSION || 'WebUI'}</span>
            </div>
          </div>
          <div className="couiNav" role="tablist" aria-label="主导航" aria-orientation="vertical">
            {NAV_ITEMS.map((item) => (
              <button
                key={item.key}
                type="button"
                role="tab"
                id={'tab-' + item.key}
                aria-selected={tab === item.key}
                aria-controls={'panel-' + item.key}
                aria-label={item.label}
                title={item.label}
                className="couiNavItem"
                onClick={() => setTab(item.key)}
              >
                <span className="couiNavIcon"><Icon icon={item.icon} size={20} /></span>
                <span className="couiNavLabel">{item.label}</span>
              </button>
            ))}
          </div>
          <div className="couiSidebarFooter">
            <div className="couiSidebarMeta">
              <Badge tone="info" size="sm" pill>{routeLabel}</Badge>
              <span className="couiAuthor">叶子</span>
            </div>
            <Button
              type="button" variant="secondary" size="sm" iconOnly
              aria-label="切换深浅色主题"
              onClick={() => setTheme((t) => (t === 'dark' ? 'light' : 'dark'))}
            >
              <SunMoonIcon state={theme === 'dark'} width={18} height={18} />
            </Button>
          </div>
        </aside>

        <div className="couiWorkspace">
          <header className="couiTopbar">
            <div>
              <h2 className="couiPageTitle">{tabLabel}</h2>
              <p className="couiPageSub">OplusChargeBoost · 全平台充电控制</p>
            </div>
            <div className="couiTopMeta">
              <span data-testid="topbar-device-model"><Badge tone="success" size="sm" pill>{modelDisplayText(status.DEVICE_MODEL)}</Badge></span>
              <Badge tone="info" size="sm" pill>{status.MOD_VERSION || 'WebUI'}</Badge>
              <Badge tone="neutral" size="sm" variant="outline" pill>{routeLabel}</Badge>
            </div>
          </header>

          <main className="appMain couiMain">
            {preview && <Alert tone="warning" title="当前处于浏览器预览模式">未检测到 KernelSU 接口，页面展示模拟数据，所有修改仅作交互演示，不会写入设备。</Alert>}
            {phaseStopped && <Alert tone="danger" title="充电服务已停用">当前未检测到控制守护进程，请检查模块状态或在诊断页重启服务。</Alert>}
            {status.HT_HOLD === '1' && <Alert tone="warning" title="高温保持中">电池温度偏高，已交还原厂策略降温，温度回落后将自动恢复。</Alert>}
            {route === 'voter' && status.HOOK_LOADED === '0' && <Alert tone="warning" title="内核钩子未就绪">opluschargeboost 内核模块未加载，闭环调压与钩子状态不可用。</Alert>}
            {route === 'a17' && status.A17_DIRECT_READY !== '1' && status.CTL_PHASE !== 'stopped' && <Alert tone="warning" title="直连钩子未就绪">A17 直连限流钩子尚未就绪，正在等待或已交还原厂策略。</Alert>}
            {route === 'voter' && uvConflict && <Alert tone="warning" title="欠压解容冲突">检测到独立解容模块 {uvConflict}，Mode A1 关机电压功能已停用。</Alert>}

            <NoticeArea route={route} status={status} />

            <div role="tabpanel" id={'panel-' + tab} aria-labelledby={'tab-' + tab} className="couiPanel">
              {view}
            </div>
          </main>
        </div>

        {dirtyCount > 0 && (
          <div className="dirtyBarWrap" role="region" aria-label="未保存更改">
            <div className="dirtyBar">
              <span className="dirtyInfo">有 {dirtyCount} 项未保存更改</span>
              <div className="dirtyActions">
                <Button type="button" variant="secondary" size="sm" onClick={discardDraft} disabled={saving}>放弃</Button>
                <Button type="button" variant="primary" size="sm" onClick={() => void saveDraft()} loading={saving}>保存配置</Button>
              </div>
            </div>
          </div>
        )}

        {toast && (
          <div className="toastHost">
            <Toast key={toast.key} title={toast.title} description={toast.description} open duration={4800} onOpenChange={(o) => { if (!o) setToast(null); }} />
          </div>
        )}
      </div>
    </AppContext.Provider>
  );
}

function NoticeArea({ route, status }: { route: RouteKind; status: KvMap }) {
  return (
    <div className="noticeStack">
      <RestoreNoticesButton />
      {route === 'voter' && <DismissibleNotice id="voter-tip" title="闭环调压提示" body="修改调参页任意开关或数值后，使用底部浮动栏统一保存；未保存的草稿不会被后台轮询覆盖。" />}
      {route === 'a17' && <DismissibleNotice id="a17-tip" title="A17 直连限流说明" body="直连模式仅调整 SVOOC 输入电流上限，每 2 秒校准一次；温度超阈值时自动释放交还原厂，低温后恢复。" />}
      {route === 'generic' && <DismissibleNotice id="generic-tip" title="通用限流说明" body="通用模式通过标准 Sysfs 限流节点工作，仅建议在确认节点安全可写时启用限流值。" />}
      {status.NIGHT_ACTIVE === '1' && route === 'voter' && <DismissibleNotice id="night-active" title="夜间温控已生效" body="当前处于夜间温控时间窗内，目标温度按夜间配置执行。" />}
      {route === 'voter' && status.CTL_PHASE === 'low_temp' && <Alert tone="warning" title="低温保护已接管">当前电池温度过低（&lt;15.0°C），模块已释放强控交还原厂保护，回温至 17.0°C 以上自动恢复接管。</Alert>}
      {route === 'voter' && status.CTL_PHASE === 'drop_latched' && <Alert tone="warning" title="掉 5V 熔断">本次充电会话连续掉 5V 达到重接管上限，已自动熔断交还原厂，物理拔线重插或冷却后恢复。</Alert>}
    </div>
  );
}




