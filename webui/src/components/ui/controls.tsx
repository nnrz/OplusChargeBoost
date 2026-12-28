import React, { memo, useCallback } from 'react';
import { Switch } from '@/components/arc/switch/switch';
import { NumberField } from '@/components/arc/number-field/number-field';
import { Badge } from '@/components/arc/badge/badge';
import { useApp } from '@/app-context';

export const SwitchRow = memo(function SwitchRow(props: {
  label: string;
  field?: string;
  description?: string;
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  badge?: string;
  badgeTone?: 'neutral' | 'success' | 'info' | 'warning' | 'danger';
}) {
  return (
    <div className="switchRow">
      <div className="switchCopy">
        <div className="switchLabelLine">
          <span className="switchLabel">{props.label}</span>
          {props.badge && <Badge size="sm" tone={props.badgeTone || 'neutral'} variant="soft">{props.badge}</Badge>}
        </div>
        {props.field && <code className="keyTag">{props.field}</code>}
        {props.description && <p className="rowDesc">{props.description}</p>}
      </div>
      <Switch aria-label={props.label} checked={props.checked} disabled={props.disabled} onCheckedChange={props.onChange} />
    </div>
  );
});

export function DraftSwitch(props: { field: string; label: string; description?: string; disabled?: boolean; badge?: string; badgeTone?: 'neutral' | 'success' | 'info' | 'warning' | 'danger' }) {
  const { draft, setField } = useApp();
  const field = props.field;
  const onChange = useCallback((on: boolean) => setField(field, on ? 1 : 0), [field, setField]);
  return <SwitchRow label={props.label} field={field} description={props.description} checked={draft[field] === 1} disabled={props.disabled} badge={props.badge} badgeTone={props.badgeTone} onChange={onChange} />;
}

const MemoNumberField = memo(function MemoNumberField(props: {
  label: string; value: number; min: number; max: number; step: number; unit?: string; description?: string; disabled?: boolean; onValueChange: (v: number) => void;
}) {
  return (
    <NumberField
      label={props.label}
      value={props.value}
      min={props.min}
      max={props.max}
      step={props.step}
      suffix={props.unit}
      description={props.description}
      disabled={props.disabled}
      onValueChange={props.onValueChange}
    />
  );
});

export const DraftNumber = memo(function DraftNumber(props: {
  field: string;
  label: string;
  min: number;
  max: number;
  step?: number;
  scale?: number;
  unit?: string;
  description?: string;
  disabled?: boolean;
}) {
  const { draft, setField } = useApp();
  const field = props.field;
  const scale = props.scale || 1;
  const step = props.step || 1;
  const value = Number(((draft[field] ?? 0) / scale).toFixed(4));
  const handleChange = useCallback((v: number) => setField(field, Math.round(v * scale)), [field, scale, setField]);
  return (
    <div className="numItem">
      <div className="keyTagRow"><code className="keyTag">{field}</code></div>
      <MemoNumberField label={props.label} value={value} min={props.min} max={props.max} step={step} unit={props.unit} description={props.description} disabled={props.disabled} onValueChange={handleChange} />
    </div>
  );
});

export function LazyPanel({ children }: { children: React.ReactNode }) {
  const ref = React.useRef<HTMLDivElement>(null);
  const [opened, setOpened] = React.useState(false);
  React.useEffect(() => {
    const node = ref.current;
    if (!node) return;
    const host = node.closest('[data-state]');
    if (!host) return;
    const check = () => { if (host.getAttribute('data-state') === 'open') setOpened(true); };
    check();
    if (typeof MutationObserver === 'undefined') { setOpened(true); return; }
    const mo = new MutationObserver(check);
    mo.observe(host, { attributes: true, attributeFilter: ['data-state'] });
    return () => mo.disconnect();
  }, []);
  return <div ref={ref}>{opened ? children : null}</div>;
}
