import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react';
import { Alert } from '@/components/arc/alert/alert';
import { Button } from '@/components/arc/button/button';

const PREFIX = 'opluschargeboost_notice_';

export function noticeFingerprint(id: string, title: string, body: string): string {
  const str = id + '|' + title + '|' + body;
  let h = 5381;
  for (let i = 0; i < str.length; i++) h = ((h << 5) + h + str.charCodeAt(i)) >>> 0;
  return h.toString(36);
}

function storageKey(id: string, fp: string) { return PREFIX + id + '_' + fp; }

function readDismissedKeys(): Record<string, true> {
  const out: Record<string, true> = {};
  try {
    for (let i = 0; i < localStorage.length; i++) {
      const k = localStorage.key(i);
      if (k && k.startsWith(PREFIX)) out[k] = true;
    }
  } catch { /* storage unavailable */ }
  return out;
}

interface NoticeCtxValue {
  isDismissed: (key: string) => boolean;
  dismiss: (key: string) => void;
  restoreAll: () => void;
  hiddenCount: number;
}

const NoticeCtx = createContext<NoticeCtxValue | null>(null);

export function NoticeProvider({ children }: { children: ReactNode }) {
  const [dismissed, setDismissed] = useState<Record<string, true>>(readDismissedKeys);
  const [localExtra, setLocalExtra] = useState<Record<string, true>>({});

  const isDismissed = useCallback((key: string) => !!(dismissed[key] || localExtra[key]), [dismissed, localExtra]);
  const dismiss = useCallback((key: string) => {
    try { localStorage.setItem(key, '1'); } catch { /* ignore quota */ }
    setDismissed((prev) => ({ ...prev, [key]: true }));
  }, []);
  const restoreAll = useCallback(() => {
    try {
      const toRemove: string[] = [];
      for (let i = 0; i < localStorage.length; i++) {
        const k = localStorage.key(i);
        if (k && k.startsWith(PREFIX)) toRemove.push(k);
      }
      toRemove.forEach((k) => localStorage.removeItem(k));
    } catch { /* ignore */ }
    setDismissed({});
    setLocalExtra({});
  }, []);

  const hiddenCount = useMemo(() => Object.keys(dismissed).length + Object.keys(localExtra).filter((k) => !dismissed[k]).length, [dismissed, localExtra]);
  const value = useMemo(() => ({ isDismissed, dismiss, restoreAll, hiddenCount }), [isDismissed, dismiss, restoreAll, hiddenCount]);
  return <NoticeCtx.Provider value={value}>{children}</NoticeCtx.Provider>;
}

export function useNoticeCenter(): NoticeCtxValue {
  const ctx = useContext(NoticeCtx);
  if (ctx) return ctx;
  // Standalone fallback without provider (still persists to localStorage).
  throw new Error('useNoticeCenter must be used inside NoticeProvider');
}

export interface DismissibleNoticeProps {
  id: string;
  title: string;
  body: string;
}

export function DismissibleNotice({ id, title, body }: DismissibleNoticeProps) {
  const ctx = useContext(NoticeCtx);
  const fp = noticeFingerprint(id, title, body);
  const key = storageKey(id, fp);
  const [localOpen, setLocalOpen] = useState(() => {
    try { return localStorage.getItem(key) !== '1'; } catch { return true; }
  });
  const hidden = ctx ? ctx.isDismissed(key) : !localOpen;
  if (hidden) return null;
  return (
    <Alert
      tone="info"
      title={title}
      open={!hidden}
      onDismiss={() => {
        try { localStorage.setItem(key, '1'); } catch { /* ignore */ }
        setLocalOpen(false);
        ctx?.dismiss(key);
      }}
    >
      {body}
    </Alert>
  );
}

export function RestoreNoticesButton() {
  const ctx = useContext(NoticeCtx);
  if (!ctx || ctx.hiddenCount <= 0) return null;
  return (
    <Button type="button" variant="ghost" size="sm" onClick={ctx.restoreAll}>
      恢复已隐藏提示 ({ctx.hiddenCount})
    </Button>
  );
}
