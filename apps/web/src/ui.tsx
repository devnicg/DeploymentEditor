import { X } from 'lucide-react';
import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import type { JobStatus } from './api/types/JobStatus';

export const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

export interface Toast {
  id: number;
  text: string;
  kind: 'info' | 'error';
}

let listeners: ((t: Toast) => void)[] = [];
let next = 0;

export function notify(text: string, kind: Toast['kind'] = 'info') {
  listeners.forEach((l) => l({ id: ++next, text, kind }));
}
export const failed = (e: unknown) => notify(message(e), 'error');

export function Toasts() {
  const [items, setItems] = useState<Toast[]>([]);
  useEffect(() => {
    const add = (t: Toast) => {
      setItems((all) => [...all.slice(-3), t]);
      if (t.kind === 'info') setTimeout(() => setItems((all) => all.filter((x) => x.id !== t.id)), 4000);
    };
    listeners.push(add);
    return () => {
      listeners = listeners.filter((l) => l !== add);
    };
  }, []);
  return (
    <div className="toasts" role="status" aria-live="polite">
      {items.map((t) => (
        <div key={t.id} className={`toast ${t.kind}`}>
          <span>{t.text}</span>
          <button className="icon" aria-label="Dismiss" onClick={() => setItems((all) => all.filter((x) => x.id !== t.id))}>
            <X />
          </button>
        </div>
      ))}
    </div>
  );
}

/** A native modal dialog: focus is trapped and Escape closes it. */
export function Dialog(props: { title: string; onClose: () => void; children: ReactNode; wide?: boolean; footer?: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  useEffect(() => {
    const dialog = ref.current;
    const opener = document.activeElement as HTMLElement | null;
    dialog?.showModal();
    return () => {
      dialog?.close();
      opener?.focus();
    };
  }, []);
  return (
    <dialog
      ref={ref}
      className={props.wide ? 'wide' : undefined}
      aria-labelledby={titleId}
      onCancel={(e) => {
        e.preventDefault();
        props.onClose();
      }}
    >
      <header>
        <h2 id={titleId}>{props.title}</h2>
        <button className="icon" aria-label="Close" onClick={props.onClose}>
          <X />
        </button>
      </header>
      <div className="dialog-body">{props.children}</div>
      {props.footer && <footer>{props.footer}</footer>}
    </dialog>
  );
}

export function Field(props: { label: ReactNode; hint?: ReactNode; children: (id: string) => ReactNode }) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{props.label}</label>
      {props.children(id)}
      {props.hint && <p className="hint">{props.hint}</p>}
    </div>
  );
}

export function TextField(props: {
  label: ReactNode;
  value: string;
  onChange: (v: string) => void;
  hint?: ReactNode;
  type?: string;
  placeholder?: string;
  list?: string;
  mono?: boolean;
}) {
  return (
    <Field label={props.label} hint={props.hint}>
      {(id) => (
        <input
          id={id}
          type={props.type ?? 'text'}
          list={props.list}
          className={props.mono ? 'mono' : undefined}
          value={props.value}
          placeholder={props.placeholder}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => props.onChange(e.target.value)}
        />
      )}
    </Field>
  );
}

export function SelectField<T extends string>(props: {
  label: ReactNode;
  value: T;
  options: readonly (readonly [T, string])[];
  onChange: (v: T) => void;
}) {
  return (
    <Field label={props.label}>
      {(id) => (
        <select id={id} value={props.value} onChange={(e) => props.onChange(e.target.value as T)}>
          {props.options.map(([v, text]) => (
            <option key={v} value={v}>
              {text}
            </option>
          ))}
        </select>
      )}
    </Field>
  );
}

export function Check(props: { label: ReactNode; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="check">
      <input type="checkbox" checked={props.checked} onChange={(e) => props.onChange(e.target.checked)} />
      <span>{props.label}</span>
    </label>
  );
}

/** A button that opens a short list of actions. */
export function Menu(props: { label: ReactNode; items: [string, () => void, ReactNode?][]; className?: string }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useEffect(() => {
    if (!open) return;
    root.current?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
    const outside = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) close();
    };
    document.addEventListener('pointerdown', outside);
    return () => document.removeEventListener('pointerdown', outside);
  }, [open, close]);
  const onKey = (e: React.KeyboardEvent) => {
    const items = [...(root.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? [])];
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    const move = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: items.length - 1 }[e.key];
    if (e.key === 'Escape') {
      close();
      root.current?.querySelector('button')?.focus();
    } else if (move !== undefined && open) {
      items[(move + items.length) % items.length]?.focus();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };
  return (
    // eslint-disable-next-line jsx-a11y/no-static-element-interactions
    <div className="menu" ref={root} onKeyDown={onKey}>
      <button className={props.className} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        {props.label}
      </button>
      {open && (
        <div role="menu" className="menu-list">
          {props.items.map(([text, run, icon]) => (
            <button
              key={text}
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                close();
                run();
              }}
            >
              {icon}
              {text}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function Progress({ job, onCancel }: { job: JobStatus; onCancel?: () => void }) {
  return (
    <div className="job">
      <p aria-live="polite" className={job.state === 'failed' ? 'bad' : undefined}>
        {job.message}
      </p>
      {job.state === 'running' && (
        <>
          <progress max={1} value={job.progress || undefined} aria-label="Progress" />
          {onCancel && <button onClick={onCancel}>Cancel</button>}
        </>
      )}
    </div>
  );
}
