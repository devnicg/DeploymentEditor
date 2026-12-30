import { Download, File, Folder, FolderPlus, Pencil, Plus, Trash2, Upload } from 'lucide-react';
import { useEffect, useState } from 'react';
import { api, download } from '../api/client';
import type { DeploymentType } from '../api/types/DeploymentType';
import type { DetectionRule } from '../api/types/DetectionRule';
import type { FileEntry } from '../api/types/FileEntry';
import type { Issue } from '../api/types/Issue';
import type { Method } from '../api/types/Method';
import type { Operation } from '../api/types/Operation';
import type { Operator } from '../api/types/Operator';
import type { ProjectState } from '../api/types/ProjectState';
import type { RemoteOptions } from '../api/types/RemoteOptions';
import type { Script } from '../api/types/Script';
import type { SyntaxError as ScriptError } from '../api/types/SyntaxError';
import type { TextFile } from '../api/types/TextFile';
import { Code } from '../code';
import { Check, Dialog, failed, Field, notify, SelectField, TextField } from '../ui';
import { SeverityIcon } from './sequence';

export interface PanelProps {
  project: ProjectState;
  apply: (op: Operation) => Promise<boolean>;
  onClose: () => void;
}

const DEPLOYMENTS = [
  ['Installation', 'Install'],
  ['Uninstall', 'Uninstall'],
  ['Repair', 'Repair'],
] as const;
const MODES = [
  ['Interactive', 'Interactive'],
  ['NonInteractive', 'Non-interactive'],
  ['Silent', 'Silent'],
] as const;

/** Errors block running and publishing until the user chooses to continue. */
export function useGate(issues: Issue[]) {
  const errors = issues.filter((i) => i.severity === 'Error');
  const [accepted, setAccepted] = useState(false);
  const node = errors.length > 0 && (
    <div className="gate">
      <p className="bad">
        {errors.length === 1 ? '1 check failed' : `${errors.length} checks failed`}: {errors[0]!.message}
      </p>
      <Check label="Continue anyway" checked={accepted} onChange={setAccepted} />
    </div>
  );
  return { blocked: errors.length > 0 && !accepted, node };
}

export function SettingsPanel({ project, apply, onClose }: PanelProps) {
  const [form, setForm] = useState(project.settings);
  const field = (key: keyof typeof form, label: string) => (
    <TextField label={label} value={form[key]} onChange={(v) => setForm({ ...form, [key]: v })} />
  );
  return (
    <Dialog title="Project settings" onClose={onClose}>
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          if (await apply({ op: 'settings', settings: form })) onClose();
        }}
      >
        {field('project_name', 'Project name')}
        {field('app_vendor', 'Vendor')}
        {field('app_name', 'Application name')}
        {field('app_version', 'Version')}
        <div className="row">
          {field('app_architecture', 'Architecture')}
          {field('app_language', 'Language')}
        </div>
        {field('app_author', 'Script author')}
        <div className="form-actions">
          <button type="submit" className="primary">
            Save settings
          </button>
        </div>
      </form>
      <h3>Extras</h3>
      <div className="row wrap">
        <button
          onClick={() =>
            api.post(`/api/projects/${project.id}/branding`).then(() => notify('Corporate assets copied into the project.'), failed)
          }
        >
          Add company branding assets
        </button>
        <button onClick={() => download('/api/scripts/install-module')}>PSADT module installer (.ps1)</button>
        <button onClick={() => download('/api/scripts/help-console')}>PSADT help console (.ps1)</button>
      </div>
    </Dialog>
  );
}

const OPERATORS: [Operator, string][] = [
  ['equal', '='],
  ['notEqual', '≠'],
  ['greaterThan', '>'],
  ['greaterThanOrEqual', '≥'],
  ['lessThan', '<'],
  ['lessThanOrEqual', '≤'],
];

function emptyRule(type: DetectionRule['type']): DetectionRule {
  switch (type) {
    case 'msi':
      return { type, productCode: '', versionOperator: 'notConfigured', productVersion: '' };
    case 'file':
      return { type, path: '%ProgramFiles%\\', fileOrFolder: '', check: 'exists', operator: 'notConfigured', value: '', check32bit: false };
    case 'registry':
      return { type, keyPath: 'HKEY_LOCAL_MACHINE\\SOFTWARE\\', valueName: '', check: 'exists', operator: 'notConfigured', value: '', check32bit: false };
    case 'script':
      return { type, script: '', runAs32bit: false, enforceSignatureCheck: false };
  }
}

export function DetectionPanel({ project, apply, onClose }: PanelProps) {
  const [rule, setRule] = useState<DetectionRule>(project.detection ?? emptyRule('file'));
  const compare = (operator: Operator, onChange: (o: Operator) => void, optional = false) => (
    <SelectField
      label="Comparison"
      value={operator}
      options={optional ? [['notConfigured', 'any version'], ...OPERATORS] : OPERATORS}
      onChange={onChange}
    />
  );
  return (
    <Dialog
      wide
      title="Detection rule"
      onClose={onClose}
      footer={
        <>
          {project.detection && (
            <button onClick={async () => (await apply({ op: 'detection', rule: null })) && onClose()}>Remove rule</button>
          )}
          <span className="spacer" />
          <button onClick={onClose}>Cancel</button>
          <button className="primary" onClick={async () => (await apply({ op: 'detection', rule })) && onClose()}>
            Save rule
          </button>
        </>
      }
    >
      <p className="hint">How Intune decides that the application is installed.</p>
      {project.suggestions.length > 0 && (
        <ul className="results">
          {project.suggestions.map((s) => (
            <li key={s.title}>
              <button onClick={() => setRule(s.rule)}>
                <span>Use: {s.title}</span>
                <span className="hint">{s.reason}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <SelectField
        label="Rule type"
        value={rule.type}
        options={[
          ['msi', 'MSI product code'],
          ['file', 'File or folder'],
          ['registry', 'Registry'],
          ['script', 'PowerShell script'],
        ]}
        onChange={(t) => setRule(emptyRule(t))}
      />
      {rule.type === 'msi' && (
        <>
          <TextField mono label="Product code" value={rule.productCode} onChange={(productCode) => setRule({ ...rule, productCode })} />
          {compare(rule.versionOperator, (versionOperator) => setRule({ ...rule, versionOperator }), true)}
          {rule.versionOperator !== 'notConfigured' && (
            <TextField label="Product version" value={rule.productVersion} onChange={(productVersion) => setRule({ ...rule, productVersion })} />
          )}
        </>
      )}
      {rule.type === 'file' && (
        <>
          <TextField mono label="Folder path" value={rule.path} onChange={(path) => setRule({ ...rule, path })} />
          <TextField mono label="File or folder name" value={rule.fileOrFolder} onChange={(fileOrFolder) => setRule({ ...rule, fileOrFolder })} />
          <SelectField
            label="Check"
            value={rule.check}
            options={[
              ['exists', 'exists'],
              ['doesNotExist', 'does not exist'],
              ['version', 'version'],
              ['sizeInMB', 'size in MB'],
            ]}
            onChange={(check) => setRule({ ...rule, check, operator: check === 'exists' || check === 'doesNotExist' ? 'notConfigured' : 'greaterThanOrEqual' })}
          />
          {(rule.check === 'version' || rule.check === 'sizeInMB') && (
            <>
              {compare(rule.operator, (operator) => setRule({ ...rule, operator }))}
              <TextField label="Value" value={rule.value} onChange={(value) => setRule({ ...rule, value })} />
            </>
          )}
          <Check label="32-bit application on 64-bit Windows" checked={rule.check32bit} onChange={(check32bit) => setRule({ ...rule, check32bit })} />
        </>
      )}
      {rule.type === 'registry' && (
        <>
          <TextField mono label="Key path" value={rule.keyPath} onChange={(keyPath) => setRule({ ...rule, keyPath })} />
          <TextField label="Value name" value={rule.valueName} onChange={(valueName) => setRule({ ...rule, valueName })} />
          <SelectField
            label="Check"
            value={rule.check}
            options={[
              ['exists', 'exists'],
              ['doesNotExist', 'does not exist'],
              ['string', 'text comparison'],
              ['integer', 'number comparison'],
              ['version', 'version comparison'],
            ]}
            onChange={(check) => setRule({ ...rule, check, operator: check === 'exists' || check === 'doesNotExist' ? 'notConfigured' : 'equal' })}
          />
          {rule.check !== 'exists' && rule.check !== 'doesNotExist' && (
            <>
              {compare(rule.operator, (operator) => setRule({ ...rule, operator }))}
              <TextField label="Value" value={rule.value} onChange={(value) => setRule({ ...rule, value })} />
            </>
          )}
          <Check label="32-bit registry view on 64-bit Windows" checked={rule.check32bit} onChange={(check32bit) => setRule({ ...rule, check32bit })} />
        </>
      )}
      {rule.type === 'script' && (
        <>
          <Code className="tall" label="Detection script" value={rule.script} onChange={(script) => setRule({ ...rule, script })} />
          <p className="hint">The application counts as installed when the script writes output and exits with 0.</p>
          <Check label="Run as 32-bit" checked={rule.runAs32bit} onChange={(runAs32bit) => setRule({ ...rule, runAs32bit })} />
          <Check label="Enforce signature check" checked={rule.enforceSignatureCheck} onChange={(enforceSignatureCheck) => setRule({ ...rule, enforceSignatureCheck })} />
        </>
      )}
    </Dialog>
  );
}

const TEXT = /\.(ps1|psd1|psm1|xml|txt|json|ini|cmd|bat|template|reg|yaml|md|wsb|config)$/i;
const size = (n: number) => (n < 1024 ? `${n} B` : n < 1 << 20 ? `${Math.round(n / 1024)} KB` : `${(n / (1 << 20)).toFixed(1)} MB`);

export function FilesPanel(props: PanelProps & { dt: DeploymentType; files: FileEntry[]; reload: () => void }) {
  const { project, files, reload } = props;
  const [folder, setFolder] = useState('Files');
  const [status, setStatus] = useState('');
  const [editing, setEditing] = useState<{ path: string; content: string } | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const base = `/api/projects/${project.id}`;
  const at = (kind: string, path: string) => `${base}/${kind}?path=${encodeURIComponent(path)}`;
  const folders = ['', ...files.filter((f) => f.dir).map((f) => f.path)];
  const shown = files.filter((f) => !f.dir && (folder === '' ? !f.path.includes('/') : f.path.startsWith(`${folder}/`)));

  const upload = async (list: FileList) => {
    try {
      for (const file of list) {
        const id = await api.upload(file, (p) => setStatus(`Uploading ${file.name}: ${Math.round(p * 100)} %`));
        await api.post(`${base}/files`, { path: folder ? `${folder}/${file.name}` : file.name, upload: id });
      }
    } catch (e) {
      failed(e);
    }
    setStatus('');
    reload();
  };

  return (
    <Dialog wide title="Project files" onClose={props.onClose}>
      <div className="row wrap">
        <SelectField label="Folder" value={folder} options={folders.map((f) => [f, f || 'Project root'] as const)} onChange={setFolder} />
        <label className="file">
          <Upload /> Upload files
          <input type="file" multiple onChange={(e) => e.target.files && upload(e.target.files)} />
        </label>
        <button
          onClick={() => {
            const name = window.prompt('Name of the new folder');
            if (name) api.post(`${base}/files`, { path: folder ? `${folder}/${name}` : name, upload: null }).then(reload, failed);
          }}
        >
          <FolderPlus /> New folder
        </button>
      </div>
      <p role="status">{status}</p>
      {editing ? (
        <>
          <p>
            <strong>{editing.path}</strong>
          </p>
          <Code className="tall" label={editing.path} value={editing.content} onChange={(content) => setEditing({ ...editing, content })} />
          <div className="form-actions">
            <button onClick={() => setEditing(null)}>Discard</button>
            <button
              className="primary"
              onClick={() =>
                api.put(at('text', editing.path), { content: editing.content }).then(() => {
                  setEditing(null);
                  reload();
                  notify('File saved.');
                }, failed)
              }
            >
              Save file
            </button>
          </div>
        </>
      ) : shown.length === 0 ? (
        <p className="hint">
          <Folder aria-hidden="true" /> This folder is empty. Installers belong in Files.
        </p>
      ) : (
        <ul className="files">
          {shown.map((f) => (
            <li key={f.path}>
              <File aria-hidden="true" />
              <span className="mono">{folder ? f.path.slice(folder.length + 1) : f.path}</span>
              <span className="hint">{size(f.size)}</span>
              {f.path.startsWith('Files/') && (
                <button
                  onClick={async () => {
                    if (await props.apply({ op: 'add_files', dt: props.dt, paths: [f.path.slice(6)] })) notify('Step added.');
                  }}
                >
                  <Plus /> Add step
                </button>
              )}
              {TEXT.test(f.path) && f.size < 2 << 20 && (
                <button
                  className="icon"
                  aria-label={`Edit ${f.path}`}
                  onClick={() => api.get<TextFile>(at('text', f.path)).then((t) => setEditing({ path: f.path, content: t.content }), failed)}
                >
                  <Pencil />
                </button>
              )}
              <button className="icon" aria-label={`Download ${f.path}`} onClick={() => download(at('file', f.path))}>
                <Download />
              </button>
              {removing === f.path ? (
                <button
                  className="danger"
                  onClick={() => api.delete(at('file', f.path)).then(reload, failed)}
                  onBlur={() => setRemoving(null)}
                >
                  Delete
                </button>
              ) : (
                <button className="icon" aria-label={`Delete ${f.path}`} onClick={() => setRemoving(f.path)}>
                  <Trash2 />
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}

export function ScriptPanel({ project, onClose, syntax }: PanelProps & { syntax: boolean }) {
  const [script, setScript] = useState<string | null>(null);
  const [errors, setErrors] = useState<ScriptError[] | 'checking' | null>(null);
  const base = `/api/projects/${project.id}`;
  useEffect(() => {
    api.get<Script>(`${base}/script`).then((s) => setScript(s.script), failed);
  }, [base]);
  const check = () => {
    setErrors('checking');
    api.post<ScriptError[]>(`${base}/syntax`).then(setErrors, (e) => {
      setErrors(null);
      failed(e);
    });
  };
  const steps = [...project.sequences.installation, ...project.sequences.uninstall, ...project.sequences.repair];
  return (
    <Dialog
      wide
      title="Invoke-AppDeployToolkit.ps1"
      onClose={onClose}
      footer={
        <>
          {syntax && (
            <button onClick={check} disabled={errors === 'checking'}>
              {errors === 'checking' ? 'Checking…' : 'Check syntax'}
            </button>
          )}
          <span className="spacer" />
          <button onClick={() => script !== null && navigator.clipboard.writeText(script).then(() => notify('Script copied.'), failed)}>Copy</button>
          <button className="primary" onClick={() => download(`${base}/file?path=Invoke-AppDeployToolkit.ps1`)}>
            Download .ps1
          </button>
        </>
      }
    >
      {Array.isArray(errors) &&
        (errors.length === 0 ? (
          <p role="status">No syntax errors.</p>
        ) : (
          <ul className="issues" role="status">
            {errors.map((e, i) => (
              <li key={i}>
                <SeverityIcon severity="Error" />
                <span>
                  {e.id === 0 ? 'Script' : (steps.find((s) => s.id === e.id)?.name ?? 'Step')}, line {e.line}: {e.message}
                </span>
              </li>
            ))}
          </ul>
        ))}
      {script === null ? <p className="hint">Generating…</p> : <Code className="full" label="Deployment script" value={script} />}
    </Dialog>
  );
}

export function ChecksPanel({ project, onClose, open }: PanelProps & { open: (i: Issue) => void }) {
  return (
    <Dialog title="Checks" onClose={onClose}>
      {project.issues.length === 0 ? (
        <p>All checks pass.</p>
      ) : (
        <ul className="results">
          {project.issues.map((i, n) => (
            <li key={n}>
              <button onClick={() => open(i)}>
                <span>
                  <SeverityIcon severity={i.severity} /> {i.message}
                </span>
                <span className="hint">
                  {i.action_id ? `${i.dt === 'Installation' ? 'Install' : i.dt} step ${i.step}: ${i.action_name}` : 'Project'}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}

export function RunPanel(props: PanelProps & { saved: RemoteOptions | null; save: (r: RemoteOptions) => void }) {
  const [kind, setKind] = useState<'local' | 'sandbox' | 'remote'>('sandbox');
  const [deployment, setDeployment] = useState<DeploymentType>('Installation');
  const [mode, setMode] = useState('Interactive');
  const [remote, setRemote] = useState<RemoteOptions>(
    props.saved ?? {
      computers: '',
      method: 'Auto',
      deploy_mode: 'Silent',
      ask_credentials: false,
      remote_dir: 'C:\\Windows\\Temp\\DeploymentEditor',
      cleanup: true,
      copy_logs: true,
      timeout_minutes: 60,
    },
  );
  const [busy, setBusy] = useState(false);
  const gate = useGate(props.project.issues);
  const run = async () => {
    setBusy(true);
    try {
      if (kind === 'remote') props.save(remote);
      const body = kind === 'sandbox' ? { kind } : kind === 'local' ? { kind, deployment, deploy_mode: mode } : { kind, deployment, options: remote };
      await api.postDownload(`/api/projects/${props.project.id}/runkit`, body);
    } catch (e) {
      failed(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      title="Test or deploy"
      onClose={props.onClose}
      footer={
        <>
          <span className="spacer" />
          <button className="primary" disabled={gate.blocked || busy || (kind === 'remote' && !remote.computers.trim())} onClick={run}>
            {busy ? 'Preparing…' : 'Download run kit'}
          </button>
        </>
      }
    >
      <p className="hint">
        A browser cannot start programs on your computer. Download the kit, extract the whole folder and double-click the
        .cmd file inside.
      </p>
      <SelectField
        label="Where"
        value={kind}
        options={[
          ['sandbox', 'Windows Sandbox on this computer'],
          ['local', 'This computer'],
          ['remote', 'Other computers'],
        ]}
        onChange={setKind}
      />
      {kind !== 'sandbox' && <SelectField label="Deployment" value={deployment} options={DEPLOYMENTS} onChange={setDeployment} />}
      {kind === 'local' && <SelectField label="Deploy mode" value={mode} options={MODES} onChange={setMode} />}
      {kind === 'remote' && (
        <>
          <Field label="Computers" hint="One per line, or separated by commas.">
            {(id) => <textarea id={id} rows={3} value={remote.computers} onChange={(e) => setRemote({ ...remote, computers: e.target.value })} />}
          </Field>
          <SelectField<Method>
            label="Connection"
            value={remote.method}
            options={[
              ['Auto', 'Automatic'],
              ['WinRm', 'PowerShell remoting (WinRM)'],
              ['Task', 'Scheduled task over SMB'],
            ]}
            onChange={(method) => setRemote({ ...remote, method })}
          />
          <SelectField label="Deploy mode" value={remote.deploy_mode} options={MODES} onChange={(deploy_mode) => setRemote({ ...remote, deploy_mode })} />
          <TextField mono label="Working folder on the target" value={remote.remote_dir} onChange={(remote_dir) => setRemote({ ...remote, remote_dir })} />
          <TextField
            type="number"
            label="Timeout in minutes"
            value={String(remote.timeout_minutes)}
            onChange={(v) => setRemote({ ...remote, timeout_minutes: Math.max(1, Math.min(1440, Number(v) || 60)) })}
          />
          <Check label="Ask for credentials" checked={remote.ask_credentials} onChange={(ask_credentials) => setRemote({ ...remote, ask_credentials })} />
          <Check label="Copy logs back" checked={remote.copy_logs} onChange={(copy_logs) => setRemote({ ...remote, copy_logs })} />
          <Check label="Remove the working folder afterwards" checked={remote.cleanup} onChange={(cleanup) => setRemote({ ...remote, cleanup })} />
        </>
      )}
      {gate.node}
    </Dialog>
  );
}

export function DocsPanel({ project, onClose }: PanelProps) {
  const [opts, setOpts] = useState({ include_disabled: true, include_code: true, include_checks: true });
  const toggle = (key: keyof typeof opts, label: string) => (
    <Check label={label} checked={opts[key]} onChange={(v) => setOpts({ ...opts, [key]: v })} />
  );
  return (
    <Dialog
      title="Documentation"
      onClose={onClose}
      footer={
        <>
          <span className="spacer" />
          <button
            className="primary"
            onClick={() => download(`/api/projects/${project.id}/report.pdf?${new URLSearchParams(Object.entries(opts).map(([k, v]) => [k, String(v)]))}`)}
          >
            Download PDF
          </button>
        </>
      }
    >
      {toggle('include_disabled', 'Include disabled steps')}
      {toggle('include_code', 'Include the script code')}
      {toggle('include_checks', 'Include check results')}
    </Dialog>
  );
}
