import { Copy, Download, FileText, FolderPlus, LogOut, MoreHorizontal, Package, Trash2, Upload } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { api, download } from '../api/client';
import type { CreateProject } from '../api/types/CreateProject';
import type { Hit } from '../api/types/Hit';
import type { JobStatus } from '../api/types/JobStatus';
import type { Logout } from '../api/types/Logout';
import type { Manifest } from '../api/types/Manifest';
import type { Me } from '../api/types/Me';
import type { ProjectSummary } from '../api/types/ProjectSummary';
import icon from '../icon.png';
import { go } from '../main';
import { Dialog, failed, Menu, message, Progress, TextField } from '../ui';

export function ProjectsPage({ me }: { me: Me }) {
  const [projects, setProjects] = useState<ProjectSummary[] | null>(null);
  const [filter, setFilter] = useState('');
  const [dialog, setDialog] = useState<'new' | 'winget' | null>(null);
  const [removing, setRemoving] = useState<ProjectSummary | null>(null);
  const [busy, setBusy] = useState('');
  const load = useCallback(() => api.get<ProjectSummary[]>('/api/projects').then(setProjects, failed), []);
  useEffect(() => {
    document.title = 'Projects · Deployment Editor';
    load();
  }, [load]);

  const create = async (request: CreateProject) => {
    const project = await api.post<ProjectSummary>('/api/projects', request);
    go(`/p/${project.id}`);
  };
  const run = (label: string, work: () => Promise<unknown>) => {
    setBusy(label);
    work()
      .catch(failed)
      .finally(() => setBusy(''));
  };
  const importFile = (file: File) =>
    run('Importing…', async () => {
      const upload = await api.upload(file, (f) => setBusy(`Uploading ${Math.round(f * 100)} %`));
      setBusy('Importing…');
      await create({ kind: 'import', upload });
    });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.altKey && e.key.toLowerCase() === 'n') {
        e.preventDefault();
        setDialog('new');
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const needle = filter.trim().toLowerCase();
  const shown = projects?.filter((p) => `${p.name} ${p.app_name} ${p.app_version}`.toLowerCase().includes(needle));
  const picker = useRef<HTMLInputElement>(null);

  return (
    <div className="page">
      <header className="appbar">
        <span className="brand">
          <img src={icon} alt="" width={22} height={22} /> Deployment Editor
        </span>
        <span className="spacer" />
        <button onClick={() => go('/logs')}>
          <FileText /> Log reader
        </button>
        <Menu
          label={me.name}
          items={[
            [
              'Sign out',
              () => api.post<Logout>('/api/logout').then((l) => window.location.assign(l.redirect), failed),
              <LogOut key="i" />,
            ],
          ]}
        />
      </header>
      <main className="projects">
        <div className="projects-head">
          <h1>Projects</h1>
          <button className="primary" onClick={() => setDialog('new')}>
            <FolderPlus /> New project
          </button>
          <button onClick={() => setDialog('winget')}>
            <Package /> From WinGet
          </button>
          <button onClick={() => picker.current?.click()}>
            <Upload /> Import
          </button>
          <input
            ref={picker}
            type="file"
            accept=".zip,.db"
            className="visually-hidden"
            tabIndex={-1}
            aria-label="Project to import"
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = '';
              if (file) importFile(file);
            }}
          />
          <button onClick={() => run('Creating the demo…', () => create({ kind: 'demo' }))}>Open demo</button>
        </div>
        {busy && <p role="status">{busy}</p>}
        {projects && projects.length > 6 && (
          <input type="search" placeholder="Filter projects" aria-label="Filter projects" value={filter} onChange={(e) => setFilter(e.target.value)} />
        )}
        {!projects ? (
          <p className="hint">Loading projects…</p>
        ) : projects.length === 0 ? (
          <div className="empty">
            <p>No projects yet.</p>
            <p className="hint">
              Start from an installer (.exe or .msi), pick a WinGet package, import a project folder you zipped from the
              desktop editor, or open the demo to look around.
            </p>
          </div>
        ) : (
          <table className="list">
            <thead>
              <tr>
                <th scope="col">Project</th>
                <th scope="col">Application</th>
                <th scope="col">Changed</th>
                <th scope="col">
                  <span className="visually-hidden">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {shown?.map((p) => (
                <tr key={p.id}>
                  <th scope="row">
                    <a
                      href={`/p/${p.id}`}
                      onClick={(e) => {
                        if (e.metaKey || e.ctrlKey) return;
                        e.preventDefault();
                        go(`/p/${p.id}`);
                      }}
                    >
                      {p.name}
                    </a>
                  </th>
                  <td>{[p.app_name, p.app_version].filter(Boolean).join(' ')}</td>
                  <td>
                    <time dateTime={p.updated_at}>{new Date(p.updated_at).toLocaleString()}</time>
                  </td>
                  <td className="actions">
                    <Menu
                      className="icon"
                      label={
                        <>
                          <MoreHorizontal />
                          <span className="visually-hidden">Actions for {p.name}</span>
                        </>
                      }
                      items={[
                        ['Duplicate', () => run('Copying…', () => api.post(`/api/projects/${p.id}/duplicate`).then(load)), <Copy key="i" />],
                        ['Export (.zip)', () => download(`/api/projects/${p.id}/export`), <Download key="i" />],
                        ['Delete', () => setRemoving(p), <Trash2 key="i" />],
                      ]}
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </main>
      {dialog === 'new' && <NewProject onClose={() => setDialog(null)} create={create} />}
      {dialog === 'winget' && <Winget onClose={() => setDialog(null)} />}
      {removing && (
        <Dialog
          title="Delete project"
          onClose={() => setRemoving(null)}
          footer={
            <>
              <button onClick={() => setRemoving(null)}>Keep</button>
              <button
                className="danger"
                onClick={() => {
                  const id = removing.id;
                  setRemoving(null);
                  run('Deleting…', () => api.delete(`/api/projects/${id}`).then(load));
                }}
              >
                Delete project
              </button>
            </>
          }
        >
          <p>
            Delete <strong>{removing.name}</strong> and its files? This cannot be undone. Export it first if you may need
            it again.
          </p>
        </Dialog>
      )}
    </div>
  );
}

function NewProject(props: { onClose: () => void; create: (r: CreateProject) => Promise<void> }) {
  const [name, setName] = useState('');
  const [file, setFile] = useState<File | null>(null);
  const [status, setStatus] = useState('');
  const [error, setError] = useState('');
  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError('');
    setStatus('Creating…');
    try {
      if (file) {
        const upload = await api.upload(file, (f) => setStatus(`Uploading ${Math.round(f * 100)} %`));
        setStatus('Creating…');
        await props.create({ kind: 'installer', name, upload });
      } else {
        await props.create({ kind: 'blank', name });
      }
    } catch (err) {
      setError(message(err));
      setStatus('');
    }
  };
  return (
    <Dialog title="New project" onClose={props.onClose}>
      <form onSubmit={submit}>
        <TextField label="Project name" value={name} onChange={setName} placeholder="New Project" />
        <div className="field">
          <label htmlFor="installer">Installer (optional)</label>
          <input id="installer" type="file" accept=".exe,.msi" onChange={(e) => setFile(e.target.files?.[0] ?? null)} />
          <p className="hint">
            With an .msi, name, version, vendor and the uninstall step are read from the file. Without an installer you
            get an empty project.
          </p>
        </div>
        {error && (
          <p className="bad" role="alert">
            {error}
          </p>
        )}
        <div className="form-actions">
          <button type="submit" className="primary" disabled={!!status}>
            {status || 'Create project'}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function Winget({ onClose }: { onClose: () => void }) {
  const [query, setQuery] = useState('');
  const [hits, setHits] = useState<Hit[] | null>(null);
  const [manifest, setManifest] = useState<Manifest | null>(null);
  const [choice, setChoice] = useState(0);
  const [job, setJob] = useState<JobStatus | null>(null);
  const [status, setStatus] = useState('');
  const work = async (label: string, run: () => Promise<void>) => {
    setStatus(label);
    try {
      await run();
      setStatus('');
    } catch (e) {
      setStatus(message(e));
    }
  };
  const search = (e: React.FormEvent) => {
    e.preventDefault();
    setManifest(null);
    work('Searching…', async () => setHits(await api.get<Hit[]>(`/api/winget/search?q=${encodeURIComponent(query)}`)));
  };
  const open = (hit: Hit) =>
    work('Reading the manifest…', async () => {
      const m = await api.get<Manifest>(
        `/api/winget/manifest?id=${encodeURIComponent(hit.id)}&version=${encodeURIComponent(hit.version)}`,
      );
      const x64 = m.installers.findIndex((i) => i.architecture === 'x64');
      setChoice(Math.max(x64, 0));
      setManifest(m);
    });
  const create = () =>
    work('', async () => {
      const started = await api.post<JobStatus>('/api/winget/import', {
        id: manifest!.id,
        version: manifest!.version,
        installer: choice,
      });
      const done = await api.watch(started, setJob);
      if (done.state === 'done') go(`/p/${done.message}`);
    });
  return (
    <Dialog title="New project from WinGet" onClose={onClose} wide>
      <form onSubmit={search} className="row">
        <input
          type="search"
          aria-label="Package name or ID"
          placeholder="Package name or ID, for example 7zip"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <button type="submit">Search</button>
      </form>
      <p role="status">{status}</p>
      {manifest ? (
        <>
          <p>
            <strong>{manifest.id}</strong> {manifest.version}
          </p>
          <fieldset>
            <legend>Installer</legend>
            {manifest.installers.map((i, n) => (
              <label key={n} className="check">
                <input type="radio" name="installer" checked={choice === n} onChange={() => setChoice(n)} />
                <span>
                  {i.architecture} · {i.installer_type}
                  {i.scope && ` · ${i.scope}`}
                </span>
              </label>
            ))}
          </fieldset>
          {job ? (
            <Progress job={job} onCancel={() => api.delete(`/api/jobs/${job.id}`).catch(failed)} />
          ) : (
            <div className="form-actions">
              <button onClick={() => setManifest(null)}>Back to results</button>
              <button className="primary" onClick={create}>
                Download and create
              </button>
            </div>
          )}
        </>
      ) : (
        hits && (
          <ul className="results">
            {hits.length === 0 && <li className="hint">No packages match.</li>}
            {hits.map((h) => (
              <li key={h.id}>
                <button onClick={() => open(h)}>
                  <span>{h.name}</span>
                  <span className="hint">
                    {h.id} · {h.version}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )
      )}
    </Dialog>
  );
}
