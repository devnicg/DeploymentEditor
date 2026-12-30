import { useEffect, useState } from 'react';
import { api, download } from '../api/client';
import type { ExistingApp } from '../api/types/ExistingApp';
import type { IntuneAppSettings } from '../api/types/IntuneAppSettings';
import type { JobStatus } from '../api/types/JobStatus';
import { Check, Dialog, failed, Progress, SelectField, TextField } from '../ui';
import { useGate, type PanelProps } from './panels';

export interface IntuneConnection {
  tenant: string;
  client_id: string;
  use_secret: boolean;
}

const cancel = (job: JobStatus) => api.delete(`/api/jobs/${job.id}`).catch(failed);

export function IntunePanel(
  props: PanelProps & { saved: IntuneConnection | null; save: (c: IntuneConnection) => void; editDetection: () => void },
) {
  const { project } = props;
  const [conn, setConn] = useState<IntuneConnection>(props.saved ?? { tenant: '', client_id: '', use_secret: false });
  const [secret, setSecret] = useState('');
  const [remember, setRemember] = useState(false);
  const [signIn, setSignIn] = useState<JobStatus | null>(null);
  const [build, setBuild] = useState<JobStatus | null>(null);
  const [upload, setUpload] = useState<JobStatus | null>(null);
  const [form, setForm] = useState<IntuneAppSettings>(project.intune);
  const [apps, setApps] = useState<ExistingApp[]>([]);
  const [existing, setExisting] = useState('');
  const gate = useGate(project.issues);
  const connected = signIn?.state === 'done';

  useEffect(() => {
    if (connected && project.settings.app_name) {
      api.get<ExistingApp[]>(`/api/intune/apps?name=${encodeURIComponent(project.settings.app_name)}`).then(setApps, failed);
    }
  }, [connected, project.settings.app_name]);

  const start = async (path: string, body: unknown, update: (s: JobStatus) => void) => {
    try {
      return await api.watch(await api.post<JobStatus>(path, body), update);
    } catch (e) {
      failed(e);
    }
  };
  const connect = async (e: React.FormEvent) => {
    e.preventDefault();
    props.save(conn);
    await start('/api/intune/connect', { ...conn, secret, remember }, setSignIn);
    setSecret('');
  };
  const set = <K extends keyof IntuneAppSettings>(key: K, value: IntuneAppSettings[K]) => setForm({ ...form, [key]: value });
  const text = (key: 'display_name' | 'publisher' | 'description' | 'developer' | 'notes' | 'install_cmd' | 'uninstall_cmd', label: string, mono = false) => (
    <TextField mono={mono} label={label} value={form[key]} onChange={(v) => set(key, v)} />
  );
  const publish = async () => {
    const done = await start(
      `/api/projects/${project.id}/intune-upload`,
      { app: form, existing: existing || null, icon: form.use_icon ? 'Assets/AppIcon.png' : null },
      setUpload,
    );
    if (done?.state === 'done') setExisting(done.message);
  };

  return (
    <Dialog wide title="Microsoft Intune" onClose={props.onClose}>
      <section>
        <h3>Package file</h3>
        <p className="hint">Creates Invoke-AppDeployToolkit.intunewin. IntuneWinAppUtil is not needed.</p>
        {gate.node}
        <button disabled={gate.blocked || build?.state === 'running'} onClick={() => start(`/api/projects/${project.id}/intunewin`, undefined, setBuild)}>
          Create .intunewin
        </button>
        {build && <Progress job={build} />}
        {build?.state === 'done' && (
          <button className="primary" onClick={() => download(`/api/jobs/${build.id}/file`)}>
            Download {build.file_name}
          </button>
        )}
      </section>

      <section>
        <h3>Upload to your tenant</h3>
        <p className={project.detection ? 'hint' : 'bad'}>
          {project.detection ? 'A detection rule is set.' : 'Intune needs a detection rule first.'}{' '}
          <button className="link" onClick={props.editDetection}>
            Edit detection rule
          </button>
        </p>
        {!connected ? (
          <form onSubmit={connect}>
            <TextField mono label="Tenant ID" value={conn.tenant} onChange={(tenant) => setConn({ ...conn, tenant })} hint="Optional for device sign-in." />
            <TextField
              mono
              label="Application (client) ID"
              value={conn.client_id}
              onChange={(client_id) => setConn({ ...conn, client_id })}
              hint="An app registration with DeviceManagementApps.ReadWrite.All."
            />
            <Check label="Sign in with a client secret instead of a device code" checked={conn.use_secret} onChange={(use_secret) => setConn({ ...conn, use_secret })} />
            {conn.use_secret && (
              <>
                <TextField type="password" label="Client secret" value={secret} onChange={setSecret} hint="Leave empty to use the stored secret." />
                <Check label="Store the secret, encrypted" checked={remember} onChange={setRemember} />
              </>
            )}
            <button type="submit" disabled={signIn?.state === 'running'}>
              Sign in
            </button>
            {signIn && <Progress job={signIn} onCancel={() => cancel(signIn)} />}
            {signIn?.device_code && (
              <p className="device-code">
                Open{' '}
                <a href={signIn.device_code.verification_uri} target="_blank" rel="noreferrer">
                  {signIn.device_code.verification_uri}
                </a>{' '}
                and enter <strong className="mono">{signIn.device_code.user_code}</strong>
              </p>
            )}
          </form>
        ) : (
          <>
            <p>
              Signed in.{' '}
              <button className="link" onClick={() => api.post('/api/intune/disconnect').then(() => setSignIn(null), failed)}>
                Sign out
              </button>
            </p>
            <SelectField
              label="Target"
              value={existing}
              options={[['', 'Create a new app'] as const, ...apps.map((a) => [a.id, `Update ${a.display_name} ${a.version}`] as const)]}
              onChange={setExisting}
            />
            {text('display_name', 'Name')}
            {text('publisher', 'Publisher')}
            {text('description', 'Description')}
            {text('developer', 'Developer')}
            {text('notes', 'Notes')}
            {text('install_cmd', 'Install command', true)}
            {text('uninstall_cmd', 'Uninstall command', true)}
            <SelectField
              label="Install context"
              value={form.run_as_system ? 'system' : 'user'}
              options={[
                ['system', 'System'],
                ['user', 'User'],
              ]}
              onChange={(v) => set('run_as_system', v === 'system')}
            />
            <SelectField
              label="Restart behaviour"
              value={form.restart_behavior}
              options={[
                ['suppress', 'No specific action'],
                ['basedOnReturnCode', 'Based on return code'],
                ['allow', 'App may restart'],
                ['force', 'Force restart'],
              ]}
              onChange={(v) => set('restart_behavior', v)}
            />
            <SelectField
              label="Architectures"
              value={form.architectures}
              options={['x64', 'x86', 'arm64', 'x64,x86', 'x64,x86,arm64'].map((v) => [v, v] as const)}
              onChange={(v) => set('architectures', v)}
            />
            <SelectField
              label="Minimum Windows"
              value={form.min_os}
              options={[
                ['1607', 'Windows 10 1607'],
                ['Windows10_21H2', 'Windows 10 21H2'],
                ['Windows10_22H2', 'Windows 10 22H2'],
                ['Windows11_21H2', 'Windows 11 21H2'],
                ['Windows11_22H2', 'Windows 11 22H2'],
                ['Windows11_23H2', 'Windows 11 23H2'],
                ['Windows11_24H2', 'Windows 11 24H2'],
              ]}
              onChange={(v) => set('min_os', v)}
            />
            <TextField
              type="number"
              label="Maximum install time in minutes"
              value={String(form.max_runtime_minutes)}
              onChange={(v) => set('max_runtime_minutes', Math.max(1, Math.min(1440, Number(v) || 60)))}
            />
            <Check label="Allow uninstall from Company Portal" checked={form.allow_available_uninstall} onChange={(v) => set('allow_available_uninstall', v)} />
            <Check label="Use Assets/AppIcon.png as the app icon" checked={form.use_icon} onChange={(v) => set('use_icon', v)} />
            <button className="primary" disabled={gate.blocked || !project.detection || upload?.state === 'running'} onClick={publish}>
              {existing ? 'Update app in Intune' : 'Create app in Intune'}
            </button>
            {upload && <Progress job={upload} onCancel={() => cancel(upload)} />}
          </>
        )}
      </section>
    </Dialog>
  );
}
