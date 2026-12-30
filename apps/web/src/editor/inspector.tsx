import { ExternalLink } from 'lucide-react';
import { useState } from 'react';
import type { Action } from '../api/types/Action';
import type { CatalogView } from '../api/types/CatalogView';
import type { Issue } from '../api/types/Issue';
import type { ParameterView } from '../api/types/ParameterView';
import { Code } from '../code';
import { Check, Field, TextField } from '../ui';
import { ConditionDialog } from './conditions';
import { CUSTOM } from './icons';
import { SeverityIcon } from './sequence';

const value = (a: Action, name: string) => [...a.values].reverse().find(([n]) => n === name)?.[1] ?? '';

function withValue(a: Action, name: string, v: string): Action {
  const found = a.values.some(([n]) => n === name);
  const values: [string, string][] = found ? a.values.map(([n, old]) => [n, n === name ? v : old]) : [...a.values, [name, v]];
  return { ...a, values };
}

export function Inspector(props: {
  action: Action;
  catalog: CatalogView;
  issues: Issue[];
  files: string[];
  edit: (a: Action) => void;
  commit: () => void;
}) {
  const { action, edit } = props;
  const [conditions, setConditions] = useState(false);
  const command = props.catalog.commands.find((c) => c.command === action.command);
  const custom = action.command === CUSTOM;

  const parameter = (p: ParameterView) => {
    const current = value(action, p.name);
    const label = (
      <>
        {p.name}
        {p.required && !p.checkbox && <span className="required">required</span>}
      </>
    );
    const set = (v: string) => edit(withValue(action, p.name, v));
    if (p.checkbox) {
      return (
        <div className="field" key={p.name}>
          <Check label={label} checked={current === '1'} onChange={(v) => set(v ? '1' : '0')} />
          <p className="hint">{p.description}</p>
        </div>
      );
    }
    if (p.script) {
      return (
        <div className="field" key={p.name}>
          <span className="label">{label}</span>
          <Code label={p.name} value={current} onChange={set} onBlur={props.commit} />
          <p className="hint">{p.description}</p>
        </div>
      );
    }
    return (
      <TextField
        key={p.name}
        mono
        label={label}
        value={current}
        list={/path|file/i.test(p.name) ? 'project-files' : undefined}
        hint={[p.ptype, p.description].filter(Boolean).join(' · ')}
        onChange={set}
      />
    );
  };

  // Required first, then filled in, then the rest behind a disclosure.
  const params = command?.parameters ?? [];
  const primary = params.filter((p) => p.required || (value(action, p.name) && value(action, p.name) !== '0'));
  const rest = params.filter((p) => !primary.includes(p));

  return (
    <div
      className="inspector-body"
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) props.commit();
      }}
    >
      <datalist id="project-files">
        {props.files.map((f) => (
          <option key={f} value={f} />
        ))}
      </datalist>
      <header>
        <h2>{custom ? 'Custom script' : (command?.name ?? action.command)}</h2>
        {command && (
          <a href={command.help_url} target="_blank" rel="noreferrer">
            Help <ExternalLink />
          </a>
        )}
      </header>
      {command && <p className="hint">{command.description}</p>}
      {props.issues.map((i, n) => (
        <p key={n} className="issue">
          <SeverityIcon severity={i.severity} /> {i.message}
        </p>
      ))}
      <TextField label="Step name" value={action.name} onChange={(name) => edit({ ...action, name })} />
      <TextField label="Description" value={action.description} onChange={(description) => edit({ ...action, description })} />

      {custom ? (
        <div className="field">
          <span className="label">Script</span>
          <Code className="tall" label="Script" value={value(action, 'Script')} onChange={(v) => edit(withValue(action, 'Script', v))} onBlur={props.commit} />
          {props.catalog.snippets.length > 0 && (
            <Field label="Insert snippet">
              {(id) => (
                <select
                  id={id}
                  value=""
                  onChange={(e) => {
                    const snippet = props.catalog.snippets.find((s) => s.name === e.target.value);
                    if (!snippet) return;
                    const script = value(action, 'Script');
                    edit(withValue(action, 'Script', script ? `${script}\r\n${snippet.code}` : snippet.code));
                  }}
                >
                  <option value="">Choose a snippet…</option>
                  {props.catalog.snippets.map((s) => (
                    <option key={s.name}>{s.name}</option>
                  ))}
                </select>
              )}
            </Field>
          )}
        </div>
      ) : (
        <>
          {primary.map(parameter)}
          {rest.length > 0 && (
            <details open={primary.length === 0}>
              <summary>
                More parameters <span className="count">{rest.length}</span>
              </summary>
              {rest.map(parameter)}
            </details>
          )}
        </>
      )}

      <h3>Options</h3>
      <div className="field">
        <span className="label">Run only if</span>
        <button className="condition" onClick={() => setConditions(true)}>
          {action.conditions || 'Always runs. Add a condition…'}
        </button>
      </div>
      {!custom && (
        <TextField
          mono
          label="Store result in variable"
          value={action.variable_name}
          placeholder="$result"
          onChange={(variable_name) => edit({ ...action, variable_name })}
        />
      )}
      <Check label="Continue if this step fails" checked={action.continue_on_error} onChange={(continue_on_error) => edit({ ...action, continue_on_error })} />
      <Check label="Disabled" checked={action.disabled} onChange={(disabled) => edit({ ...action, disabled })} />

      {conditions && (
        <ConditionDialog
          value={action.conditions}
          onClose={() => setConditions(false)}
          apply={(text) => {
            setConditions(false);
            edit({ ...action, conditions: text });
            queueMicrotask(props.commit);
          }}
        />
      )}
    </div>
  );
}
