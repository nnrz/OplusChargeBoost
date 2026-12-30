import { useEffect, useMemo, useState } from 'react';
import { Card } from '@/components/arc/card/card';
import { Button } from '@/components/arc/button/button';
import { Badge } from '@/components/arc/badge/badge';
import { Switch } from '@/components/arc/switch/switch';
import { EmptyState } from '@/components/arc/empty-state/empty-state';
import { LineChart, type LineChartDatum, type LineChartSeries } from '@/components/arc/line-chart/line-chart';
import { BottomSheet } from '@/components/arc/bottom-sheet/bottom-sheet';
import { Dialog, DialogContent } from '@/components/arc/dialog/dialog';
import { useApp } from '@/app-context';
import { DraftNumber } from '@/components/ui/controls';
import { parseCsvListEntries, computeSessionStats, fmtClock, friendlyNote } from '@/lib/parsers';

const SERIES_DEFS: Array<{ key: string; label: string; color: string; dashed?: boolean; unit: string; dec: number }> = [
  { key: 'power', label: '功率(W)', color: 'var(--accent)', unit: ' W', dec: 1 },
  { key: 'current', label: '电流(mA)', color: 'var(--v2-blue, #3b82f6)', unit: ' mA', dec: 0 },
  { key: 'temp', label: '温度(°C)', color: 'var(--tone-amber, #d97706)', unit: ' °C', dec: 1 },
  { key: 'vbat', label: '电压', color: 'var(--tone-green, #16a34a)', unit: ' V', dec: 3 },
  { key: 'soc', label: 'SOC', color: 'var(--tone-orchid, #a855f7)', unit: ' %', dec: 0 },
  { key: 'target', label: '目标电流', color: 'var(--text-muted)', dashed: true, unit: ' mA', dec: 0 },
];

export default function RecordsView() {
  const app = useApp();
  const { diag, status, filterEmpty, setFilterEmpty, selectedCsv, selectCsv, csvDetail, csvLoading, loadCsv, pruneCsv, deleteCsv, exportCsv } = app;
  const [hiddenKeys, setHiddenKeys] = useState<string[]>(['current', 'vbat', 'soc', 'target']);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [detailOpen, setDetailOpen] = useState(false);
  const [pruning, setPruning] = useState(false);

  const { all, visible, empty } = useMemo(() => parseCsvListEntries(diag.csvLines, filterEmpty, status.ACTIVE_CSV || ''), [diag.csvLines, filterEmpty, status.ACTIVE_CSV]);

  // Keep a valid selection even if user toggled filter while an empty session was chosen.
  useEffect(() => {
    if (selectedCsv && !visible.some((s) => s.name === selectedCsv)) {
      const active = status.ACTIVE_CSV || '';
      const next = (active && visible.some((s) => s.name === active) ? active : visible[0]?.name) || '';
      if (next !== selectedCsv) selectCsv(next);
    }
  }, [visible, selectedCsv, status.ACTIVE_CSV, selectCsv]);

  const currentDetail = csvDetail && csvDetail.file === selectedCsv ? csvDetail : null;
  const points = currentDetail?.points || [];
  const kv = currentDetail?.kv || {};
  const stats = useMemo(() => computeSessionStats(points, kv, selectedCsv), [points, kv, selectedCsv]);

  const series: LineChartSeries[] = useMemo(() => SERIES_DEFS.map((s) => ({
    key: s.key, label: s.label, color: s.color, dashed: s.dashed, area: s.key === 'power',
  })), []);

  const chartData: LineChartDatum[] = useMemo(() => points.map((p, idx) => ({
    key: String(p.ts) + '-' + idx,
    label: fmtClock(p.ts, true) + ' · SOC ' + p.soc + '%',
    axisLabel: idx === 0 || idx === points.length - 1 || idx === Math.floor(points.length / 2) ? fmtClock(p.ts, false).slice(0, 5) : undefined,
    values: { power: p.power, current: p.ibat, temp: p.temp, vbat: Number((p.vbat / 1000).toFixed(3)), soc: p.soc, target: p.target },
  })), [points]);

  const noteBadges = useMemo(() => {
    const rawNotes = points.map((p) => p.note).filter(Boolean);
    const out: string[] = [];
    for (const n of rawNotes) { const f = friendlyNote(n); if (f && !out.includes(f)) out.push(f); }
    return out.slice(0, 8);
  }, [points]);

  const toggleSeries = (key: string) => {
    setHiddenKeys((prev) => {
      if (prev.includes(key)) {
        if (prev.length === SERIES_DEFS.length) return prev; // keep at least one
        return prev.filter((k) => k !== key);
      }
      return [...prev, key];
    });
  };
  const hidden = SERIES_DEFS.map((s) => s.key).filter((k) => hiddenKeys.includes(k));
  const isLive = !!selectedCsv && selectedCsv === (status.ACTIVE_CSV || '');
  const seriesButtons = (
    <div className="seriesChips" role="group" aria-label="曲线序列开关">
      {SERIES_DEFS.map((s) => {
        const active = !hidden.includes(s.key);
        return (
          <button key={s.key} type="button" className={'seriesChip' + (active ? ' active' : '')} aria-pressed={active} onClick={() => toggleSeries(s.key)}>
            <span className="seriesDot" style={{ background: s.color }} />{s.label}
          </button>
        );
      })}
    </div>
  );

  return (
    <div className="stack">
      <Card title="记录保留策略" description="每次充电会话生成一个独立 CSV 文件；超过保留数量后自动清理最旧记录">
        <div className="numGrid">
          <DraftNumber field="CSV_RETENTION_COUNT" label="保留记录数量 (CSV_RETENTION_COUNT)" min={0} max={500} step={1} unit=" 份" description="0 = 不自动清理；默认 30。当前充电会话始终保留，不会被自动删除。" />
        </div>
      </Card>
      <Card
        title="充电会话记录"
        description="每次充电一个独立文件；来自 diag CSV 列表，默认过滤仅 1 行的空会话"
        action={<Button type="button" variant="ghost" size="sm" onClick={() => void app.refreshDiag()}>刷新列表</Button>}
      >
        <div className="switchRow compactSwitchRow">
          <div className="switchCopy"><span className="switchLabel">过滤空会话</span><p className="rowDesc">隐藏点数 ≤ 1 的记录（当前已识别 {empty.length} 份空会话，共 {all.length} 份）</p></div>
          <Switch aria-label="过滤空会话" checked={filterEmpty} onCheckedChange={setFilterEmpty} />
        </div>
        <div className="sessionToolbar">
          <label className="sessionSelectWrap">
            <span className="srOnly">选择充电会话</span>
            <select aria-label="选择充电会话" className="sessionSelect" value={visible.some((s) => s.name === selectedCsv) ? selectedCsv : ''} onChange={(e) => selectCsv(e.currentTarget.value)}>
              {visible.length === 0 && <option value="">暂无可见会话</option>}
              {visible.map((s) => (
                <option key={s.name} value={s.name}>{s.name} · {s.rows} 行{s.name === status.ACTIVE_CSV ? ' · 记录中' : ''}</option>
              ))}
            </select>
          </label>
          <Button type="button" size="sm" variant="secondary" loading={pruning} onClick={async () => {
            setPruning(true);
            try { await pruneCsv(); } finally { setPruning(false); }
          }}>清理空记录</Button>
        </div>
      </Card>

      {visible.length === 0 ? (
        <Card title="会话曲线">
          <EmptyState
            title="暂无充电会话记录"
            description={all.length > 0 && filterEmpty ? '当前会话均被“过滤空会话”隐藏，可关闭过滤查看单点记录。' : '设备开始充电接管后，这里会自动记录并绘制充电曲线。'}
            action={all.length > 0 && filterEmpty ? <Button size="sm" variant="secondary" onClick={() => setFilterEmpty(false)}>显示空会话</Button> : undefined}
          />
        </Card>
      ) : (
        <Card
          title={selectedCsv || '会话详情'}
          action={isLive ? <Badge tone="success" dot pill>实时会话 · 5s 刷新</Badge> : <Badge tone="neutral" pill>历史会话</Badge>}
        >
          <div className="statsGrid">
            <div><span>开始时间</span><strong>{stats.startClock}</strong></div>
            <div><span>点数</span><strong>{stats.count}</strong></div>
            <div><span>时长</span><strong>{stats.durationLabel}</strong></div>
            <div><span>峰值功率</span><strong>{stats.peakW.toFixed(1)} W</strong></div>
            <div><span>峰值电流</span><strong>{Math.round(stats.peakMa)} mA</strong></div>
            <div><span>峰值温度</span><strong>{stats.peakTemp.toFixed(1)} °C</strong></div>
            <div><span>估算容量</span><strong>{stats.capacityAh.toFixed(2)} Ah</strong></div>
            <div><span>估算能量</span><strong>{stats.energyWh.toFixed(2)} Wh</strong></div>
          </div>
          {noteBadges.length > 0 && <div className="badgeWrap">{noteBadges.map((n) => <Badge key={n} size="sm" tone="info" variant="soft">{n}</Badge>)}</div>}

          {seriesButtons}
          {points.length > 0 ? (
            <LineChart
              data={chartData}
              series={series}
              hiddenSeries={hidden}
              onHiddenSeriesChange={(h) => setHiddenKeys(h)}
              legend={false}
              label="充电会话曲线"
              height={210}
              curve="smooth"
              categoryLabel="采样时间"
              formatValue={(v, s) => {
                const def = SERIES_DEFS.find((x) => x.key === s.key) || SERIES_DEFS[0];
                return v.toFixed(def.dec) + def.unit;
              }}
              formatTick={(v) => String(Math.round(v * 10) / 10)}
              emptyLabel="该会话暂无有效采样点"
            />
          ) : (
            <EmptyState title={csvLoading ? '正在加载记录…' : '暂无有效采样点'} description={csvLoading ? '正在通过 csv_read 读取会话数据' : '该会话没有可绘制的有效行，可尝试切换其他会话。'} />
          )}

          {isLive && <p className="rowDesc">当前会话正在记录中：为防止丢失数据已禁用删除，可通过“导出 CSV”备份。</p>}
          <div className="btnWrap csvActions">
            <Button size="sm" variant="secondary" disabled={!selectedCsv} onClick={() => void exportCsv(selectedCsv)}>导出 CSV</Button>
            <Button size="sm" variant="secondary" disabled={!selectedCsv || points.length === 0} onClick={() => setDetailOpen(true)}>详细图表</Button>
            <Button size="sm" variant="danger" disabled={!selectedCsv || isLive} title={isLive ? '当前会话正在记录中，不可删除' : ''} onClick={() => setConfirmDelete(selectedCsv)}>删除会话</Button>
          </div>
          <p className="mutedText footNote">说明：估算容量与能量采用梯形积分，自动跳过间隔大于 60s 的采样断层；电流已按绝对值显示（原始负值为充电）。</p>
        </Card>
      )}

      <BottomSheet
        open={detailOpen}
        onOpenChange={setDetailOpen}
        title="完整会话曲线分析"
        description={(selectedCsv || '') + ' · ' + stats.count + ' 点 · 峰值 ' + stats.peakW.toFixed(1) + ' W'}
        detents={[0.6, 0.94]}
        initialDetent={1}
      >
        <div className="sheetBody">
          <div className="statsGrid">
            <div><span>开始时间</span><strong>{stats.startClock}</strong></div>
            <div><span>时长</span><strong>{stats.durationLabel}</strong></div>
            <div><span>峰值电流</span><strong>{Math.round(stats.peakMa)} mA</strong></div>
            <div><span>峰值温度</span><strong>{stats.peakTemp.toFixed(1)} °C</strong></div>
          </div>
          {seriesButtons}
          <LineChart
            data={chartData}
            series={series}
            hiddenSeries={hidden}
            onHiddenSeriesChange={(h) => setHiddenKeys(h)}
            legend={false}
            label="详细充电曲线"
            height={320}
            categoryLabel="采样时间"
            formatValue={(v, s) => {
              const def = SERIES_DEFS.find((x) => x.key === s.key) || SERIES_DEFS[0];
              return v.toFixed(def.dec) + def.unit;
            }}
            emptyLabel="暂无数据"
          />
          {noteBadges.length > 0 && <div className="badgeWrap">{noteBadges.map((n) => <Badge key={n} size="sm" tone="info">{n}</Badge>)}</div>}
          <div className="btnWrap">
            <Button size="sm" variant="secondary" onClick={() => void exportCsv(selectedCsv)}>导出 CSV 到 Download</Button>
          </div>
        </div>
      </BottomSheet>

      <Dialog open={!!confirmDelete} onOpenChange={(o) => { if (!o) setConfirmDelete(null); }}>
        <DialogContent title="删除充电记录" description={'确认永久删除 ' + (confirmDelete || '') + '？此操作不可撤销。'}>
          <div className="dialogActions">
            <Button variant="secondary" onClick={() => setConfirmDelete(null)}>取消</Button>
            <Button variant="danger" onClick={async () => {
              const target = confirmDelete;
              setConfirmDelete(null);
              if (target) {
                const ok = await deleteCsv(target);
                if (!ok) void loadCsv(selectedCsv, true);
              }
            }}>确认删除</Button>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}
