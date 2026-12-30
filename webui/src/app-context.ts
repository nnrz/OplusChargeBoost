import { createContext, useContext } from 'react';
import type { ExecResult } from './lib/bridge';
import type { KvMap, ParsedDiag, CsvPoint } from './lib/parsers';

export type RouteKind = 'voter' | 'a17' | 'generic';
export type TabKey = 'overview' | 'details' | 'tuning' | 'records' | 'diag';

export interface CsvDetail { file: string; kv: KvMap; points: CsvPoint[]; }

export interface AppContextValue {
  status: KvMap;
  route: RouteKind;
  preview: boolean;
  moduleDir: string;
  diag: ParsedDiag;
  nodesRaw: string;
  nodesLoading: boolean;
  loadNodes: () => Promise<void>;
  advRaw: string;
  advLoading: boolean;
  loadAdv: (refresh?: boolean) => Promise<void>;
  draft: Record<string, number>;
  baseline: Record<string, number>;
  setField: (key: string, value: number) => void;
  dirtyCount: number;
  discardDraft: () => void;
  saveDraft: () => Promise<void>;
  saving: boolean;
  resetConfig: () => Promise<void>;
  filterEmpty: boolean;
  setFilterEmpty: (next: boolean) => void;
  selectedCsv: string;
  selectCsv: (file: string) => void;
  csvDetail: CsvDetail | null;
  csvLoading: boolean;
  loadCsv: (file: string, silent?: boolean) => Promise<boolean>;
  pruneCsv: () => Promise<void>;
  deleteCsv: (file: string) => Promise<boolean>;
  exportCsv: (file: string) => Promise<void>;
  exportBundle: () => Promise<void>;
  exportLog: () => Promise<void>;
  runRecon: () => Promise<void>;
  runWebui: (subArgs: string[], forceMutation?: boolean) => Promise<{ res: ExecResult; kv: KvMap }>;
  showToast: (title: string, description?: string) => void;
  refreshStatus: () => Promise<void>;
  refreshDiag: () => Promise<void>;
  navigate: (tab: TabKey) => void;
}

export const AppContext = createContext<AppContextValue | null>(null);
export function useApp(): AppContextValue {
  const ctx = useContext(AppContext);
  if (!ctx) throw new Error('useApp must be used inside App');
  return ctx;
}
