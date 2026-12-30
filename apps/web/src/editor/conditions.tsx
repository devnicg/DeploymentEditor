import { Plus, Trash2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { api } from '../api/client';
import type { Cond } from '../api/types/Cond';
import type { CondKind } from '../api/types/CondKind';
import type { ConditionView } from '../api/types/ConditionView';
import type { Group } from '../api/types/Group';
import type { GroupMode } from '../api/types/GroupMode';
import type { Node } from '../api/types/Node';
import type { Op } from '../api/types/Op';
import type { SystemFlag } from '../api/types/SystemFlag';
import { Check, Dialog, failed, SelectField, TextField } from '../ui';

const KINDS: [CondKind, string][] = [
  ['System', 'Operating system'],
  ['OsVersion', 'Windows version'],
  ['App', 'Installed application'],
  ['File', 'File or folder'],
  ['RegistryKey', 'Registry key'],
  ['RegistryValue', 'Registry value'],
  ['Process', 'Running process'],
  ['Variable', 'Variable'],
  ['DeployMode', 'Deploy mode'],
  ['Expression', 'PowerShell expression'],
];
const OPS: [Op, string][] = [
  ['Eq', 'equals'],
  ['Ne', 'not equals'],
  ['Gt', 'greater than'],
  ['Ge', 'greater than or equals'],
  ['Lt', 'less than'],
  ['Le', 'less than or equals'],
  ['Like', 'is like (wildcard)'],
  ['NotLike', 'is not like (wildcard)'],
];
const FLAGS: [SystemFlag, string][] = [
  ['Is64Bit', 'Windows is 64-bit'],
  ['IsWorkstationOS', 'Device is a workstation'],
  ['IsServerOS', 'Device is a server'],
  ['IsMachinePartOfDomain', 'Device is domain joined'],
  ['IsMultiSessionOS', 'Windows is multi-session (AVD)'],
  ['IsTerminalServer', 'Device is a terminal server'],
];
const WINDOWS: [string, string][] = [
  ['10.0.19045', 'Windows 10 22H2'],
  ['10.0.22000', 'Windows 11 21H2'],
  ['10.0.22621', 'Windows 11 22H2'],
  ['10.0.22631', 'Windows 11 23H2'],
  ['10.0.26100', 'Windows 11 24H2'],
  ['10.0.26200', 'Windows 11 25H2'],
  ['10.0.17763', 'Windows Server 2019'],
  ['10.0.20348', 'Windows Server 2022'],
];
const VARIABLES = [
  '$envOSArchitecture',
  '$envOSVersionMajor',
  '$envOSVersionBuild',
  '$envOSName',
  '$envOSProductType',
  '$envComputerName',
  '$envMachineDNSDomain',
  '$envUserName',
  '$adtSession.DeploymentType',
  '$adtSession.AppVersion',
];

function blank(kind: CondKind): Cond {
  switch (kind) {
    case 'Variable':
      return { kind, name: '', op: 'Eq', value: '' };
    case 'System':
      return { kind, flag: 'Is64Bit', is: true };
    case 'OsVersion':
      return { kind, op: 'Ge', version: '10.0.22000' };
    case 'DeployMode':
      return { kind, mode: 'Interactive', is: true };
    case 'File':
      return { kind, path: '', folder: false, exists: true };
    case 'RegistryKey':
      return { kind, key: '', exists: true };
    case 'RegistryValue':
      return { kind, key: '', name: '', op: null, data: '', exists: true };
    case 'App':
      return { kind, name: '', exact: false, installed: true };
    case 'Process':
      return { kind, name: '', running: true };
    case 'Expression':
      return { kind, code: '' };
  }
}

function Negatable(props: { label: string; value: boolean; yes: string; no: string; onChange: (v: boolean) => void }) {
  return (
    <SelectField
      label={props.label}
      value={props.value ? 'y' : 'n'}
      options={[
        ['y', props.yes],
        ['n', props.no],
      ]}
      onChange={(v) => props.onChange(v === 'y')}
    />
  );
}

function Leaf({ cond, set }: { cond: Cond; set: (c: Cond) => void }) {
  switch (cond.kind) {
    case 'Variable':
      return (
        <>
          <TextField label="Variable" mono list="variables" value={cond.name} onChange={(name) => set({ ...cond, name })} />
          <SelectField label="Comparison" value={cond.op} options={OPS} onChange={(op) => set({ ...cond, op })} />
          <TextField label="Value" value={cond.value} onChange={(value) => set({ ...cond, value })} />
        </>
      );
    case 'System':
      return (
        <>
          <SelectField label="Property" value={cond.flag} options={FLAGS} onChange={(flag) => set({ ...cond, flag })} />
          <Negatable label="Must be" value={cond.is} yes="True" no="False" onChange={(is) => set({ ...cond, is })} />
        </>
      );
    case 'OsVersion':
      return (
        <>
          <SelectField label="Comparison" value={cond.op} options={OPS.slice(0, 6)} onChange={(op) => set({ ...cond, op })} />
          <TextField label="Version" mono list="windows" value={cond.version} onChange={(version) => set({ ...cond, version })} />
        </>
      );
    case 'DeployMode':
      return (
        <>
          <Negatable label="Deploy mode" value={cond.is} yes="is" no="is not" onChange={(is) => set({ ...cond, is })} />
          <SelectField
            label="Mode"
            value={cond.mode}
            options={['Silent', 'NonInteractive', 'Interactive'].map((m) => [m, m] as const)}
            onChange={(mode) => set({ ...cond, mode })}
          />
        </>
      );
    case 'File':
      return (
        <>
          <SelectField
            label="Type"
            value={cond.folder ? 'folder' : 'file'}
            options={[
              ['file', 'File'],
              ['folder', 'Folder'],
            ]}
            onChange={(v) => set({ ...cond, folder: v === 'folder' })}
          />
          <TextField label="Path" mono value={cond.path} onChange={(path) => set({ ...cond, path })} />
          <Negatable label="State" value={cond.exists} yes="exists" no="does not exist" onChange={(exists) => set({ ...cond, exists })} />
        </>
      );
    case 'RegistryKey':
      return (
        <>
          <TextField label="Key" mono value={cond.key} onChange={(key) => set({ ...cond, key })} />
          <Negatable label="State" value={cond.exists} yes="exists" no="does not exist" onChange={(exists) => set({ ...cond, exists })} />
        </>
      );
    case 'RegistryValue':
      return (
        <>
          <TextField label="Key" mono value={cond.key} onChange={(key) => set({ ...cond, key })} />
          <TextField label="Value name" value={cond.name} onChange={(name) => set({ ...cond, name })} />
          <SelectField
            label="Comparison"
            value={cond.op ?? 'exists'}
            options={[['exists', 'presence only'] as const, ...OPS]}
            onChange={(v) => set({ ...cond, op: v === 'exists' ? null : (v as Op) })}
          />
          {cond.op ? (
            <TextField label="Data" value={cond.data} onChange={(data) => set({ ...cond, data })} />
          ) : (
            <Negatable label="State" value={cond.exists} yes="exists" no="does not exist" onChange={(exists) => set({ ...cond, exists })} />
          )}
        </>
      );
    case 'App':
      return (
        <>
          <TextField label="Application name" value={cond.name} onChange={(name) => set({ ...cond, name })} />
          <Negatable label="State" value={cond.installed} yes="is installed" no="is not installed" onChange={(installed) => set({ ...cond, installed })} />
          <Check label="Exact name" checked={cond.exact} onChange={(exact) => set({ ...cond, exact })} />
        </>
      );
    case 'Process':
      return (
        <>
          <TextField label="Process name" value={cond.name} onChange={(name) => set({ ...cond, name })} />
          <Negatable label="State" value={cond.running} yes="is running" no="is not running" onChange={(running) => set({ ...cond, running })} />
        </>
      );
    case 'Expression':
      return <TextField label="Expression" mono value={cond.code} onChange={(code) => set({ ...cond, code })} />;
  }
}

function GroupEditor({ group, set, remove }: { group: Group; set: (g: Group) => void; remove?: () => void }) {
  const replace = (i: number, node: Node) => set({ ...group, children: group.children.map((c, n) => (n === i ? node : c)) });
  const drop = (i: number) => set({ ...group, children: group.children.filter((_, n) => n !== i) });
  const add = (node: Node) => set({ ...group, children: [...group.children, node] });
  return (
    <fieldset className="cond-group">
      <legend>
        <select aria-label="Group matches" value={group.mode} onChange={(e) => set({ ...group, mode: e.target.value as GroupMode })}>
          <option value="All">All of these</option>
          <option value="Any">Any of these</option>
          <option value="None">None of these</option>
        </select>
      </legend>
      {group.children.map((node, i) =>
        node.node === 'Group' ? (
          <GroupEditor key={i} group={node.value} set={(g) => replace(i, { node: 'Group', value: g })} remove={() => drop(i)} />
        ) : (
          <div className="cond" key={i}>
            <SelectField
              label="Condition"
              value={node.value.kind}
              options={KINDS}
              onChange={(kind) => replace(i, { node: 'Leaf', value: blank(kind) })}
            />
            <Leaf cond={node.value} set={(c) => replace(i, { node: 'Leaf', value: c })} />
            <button className="icon" aria-label="Remove condition" onClick={() => drop(i)}>
              <Trash2 />
            </button>
          </div>
        ),
      )}
      <div className="row">
        <button onClick={() => add({ node: 'Leaf', value: blank('System') })}>
          <Plus /> Condition
        </button>
        <button onClick={() => add({ node: 'Group', value: { mode: 'Any', children: [] } })}>
          <Plus /> Group
        </button>
        {remove && <button onClick={remove}>Remove group</button>}
      </div>
    </fieldset>
  );
}

export function ConditionDialog(props: { value: string; onClose: () => void; apply: (text: string) => void }) {
  const [view, setView] = useState<ConditionView | null>(null);
  useEffect(() => {
    api.post<ConditionView>('/api/conditions/parse', { text: props.value }).then(setView, failed);
  }, [props.value]);

  const change = (tree: Group) => {
    setView((v) => v && { ...v, tree });
    api.post<ConditionView>('/api/conditions/build', tree).then(
      // Keep the tree being typed in; take only what the server derives from it.
      (built) => setView((v) => v && { ...v, text: built.text, description: built.description, problems: built.problems }),
      failed,
    );
  };

  return (
    <Dialog
      wide
      title="Run this step only if"
      onClose={props.onClose}
      footer={
        <>
          <button onClick={() => props.apply('')}>Remove condition</button>
          <span className="spacer" />
          <button onClick={props.onClose}>Cancel</button>
          <button className="primary" disabled={!view} onClick={() => view && props.apply(view.text)}>
            Apply
          </button>
        </>
      }
    >
      <datalist id="variables">
        {VARIABLES.map((v) => (
          <option key={v} value={v} />
        ))}
      </datalist>
      <datalist id="windows">
        {WINDOWS.map(([v, name]) => (
          <option key={v} value={v}>
            {name}
          </option>
        ))}
      </datalist>
      {view && (
        <>
          <GroupEditor group={view.tree} set={change} />
          <p>{view.description}</p>
          {view.problems.map((p) => (
            <p className="bad" key={p}>
              {p}
            </p>
          ))}
          <pre className="preview">{view.text || 'Always runs.'}</pre>
        </>
      )}
    </Dialog>
  );
}
