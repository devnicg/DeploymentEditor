import { ArrowLeft, FileCode2, FileText, FolderOpen, ListChecks, Play, Redo2, Settings, ShieldCheck, Undo2, CloudUpload, Command } from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { api } from '../api/client';
import type { Action } from '../api/types/Action';
import type { CatalogView } from '../api/types/CatalogView';
import type { DeploymentType } from '../api/types/DeploymentType';
import type { FileEntry } from '../api/types/FileEntry';
import type { Operation } from '../api/types/Operation';
import type { ProjectState } from '../api/types/ProjectState';
import type { RemoteOptions } from '../api/types/RemoteOptions';
import { go } from '../main';
import { failed, Menu, notify } from '../ui';
import { CUSTOM } from './icons';
import { Inspector } from './inspector';
import { IntunePanel, type IntuneConnection } from './intune';
import { Library } from './library';
import { Palette, type PaletteItem } from './palette';
import { ChecksPanel, DetectionPanel, DocsPanel, FilesPanel, RunPanel, ScriptPanel, SettingsPanel } from './panels';
import { Sequence } from './sequence';

type Panel = 'settings' | 'detection' | 'files' | 'script' | 'checks' | 'run' | 'intune' | 'docs' | 'palette';
interface Prefs {
  remote?: RemoteOptions;
  intune?: IntuneConnection;
}

const TABS: [DeploymentType, keyof ProjectState['sequences'], string][] = [
  ['Installation', 'installation', 'Install'],
  ['Uninstall', 'uninstall', 'Uninstall'],
  ['Repair', 'repair', 'Repair'],
];

export function EditorPage({ id }: { id: string }) {
  const base = `/api/projects/${id}`;
  const [project, setProject] = useState<ProjectState | null>(null);
  const [catalog, setCatalog] = useState<CatalogView | null>(null);
  const [files, setFiles] = useState<FileEntry[]>([]);
  const [prefs, setPrefs] = useState<Prefs>({});
  const [dt, setDt] = useState<DeploymentType>('Installation');
  const [selected, setSelected] = useState<number | null>(null);
  const [draft, setDraft] = useState<Action | null>(null);
  const [panel, setPanel] = useState<Panel | null>(null);
  const [saving, setSaving] = useState(false);

  // The latest values, readable from queued work and event handlers.
  const current = useRef<ProjectState | null>(null);
  const pending = useRef<Action | null>(null);
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const clipboard = useRef<Action | null>(null);

  const accept = useCallback((state: ProjectState) => {
    current.current = state;
    setProject(state);
  }, []);
  const reload = useCallback(() => api.get<ProjectState>(base).then(accept, failed), [base, accept]);
  const reloadFiles = useCallback(() => api.get<FileEntry[]>(`${base}/files`).then(setFiles, failed), [base]);

  /** Changes run one after another so each sends the current revision. */
  const enqueue = useCallback(
    (work: () => Promise<ProjectState>): Promise<ProjectState | null> => {
      const next = queue.current.then(async () => {
        setSaving(true);
        try {
          const state = await work();
          accept(state);
          return state;
        } catch (e) {
          failed(e);
          await reload();
          return null;
        } finally {
          setSaving(false);
        }
      });
      queue.current = next;
      return next;
    },
    [accept, reload],
  );

  const send = useCallback(
    (operation: Operation) =>
      enqueue(() => api.post<ProjectState>(`${base}/operations`, { revision: current.current!.revision, operation })),
    [base, enqueue],
  );

  /** Save the step being edited, if it has unsaved changes. */
  const commit = useCallback(() => {
    const action = pending.current;
    if (!action) return;
    pending.current = null;
    void send({ op: 'save', action });
  }, [send]);

  const apply = useCallback(
    async (op: Operation) => {
      commit();
      const state = await send(op);
      if (state?.added != null) setSelected(state.added);
      return state !== null;
    },
    [commit, send],
  );

  useEffect(() => {
    reload();
    reloadFiles();
    api.get<CatalogView>('/api/catalog').then(setCatalog, failed);
    api.get<Prefs>('/api/prefs').then(setPrefs, failed);
  }, [reload, reloadFiles]);
  useEffect(() => {
    document.title = `${project?.settings.project_name || 'Project'} · Deployment Editor`;
  }, [project?.settings.project_name]);

  const sequence = TABS.find(([t]) => t === dt)![1];
  const actions = project?.sequences[sequence] ?? [];
  const saved = actions.find((a) => a.id === selected) ?? null;

  // Show the stored step unless an edit is still waiting to be saved.
  useEffect(() => {
    setDraft(pending.current?.id === saved?.id && pending.current ? pending.current : saved);
  }, [saved]);
  useEffect(() => {
    if (!pending.current) return;
    const timer = setTimeout(commit, 900);
    return () => clearTimeout(timer);
  }, [draft, commit]);
  useEffect(() => {
    const warn = (e: BeforeUnloadEvent) => {
      if (pending.current || saving) e.preventDefault();
    };
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [saving]);

  const edit = (action: Action) => {
    pending.current = action;
    setDraft(action);
  };
  const select = (next: number) => {
    commit();
    setSelected(next);
  };
  const history = (which: 'undo' | 'redo') => {
    commit();
    void enqueue(() => api.post<ProjectState>(`${base}/${which}`));
  };
  const add = (command: string, values: [string, string][] = []) => {
    const at = actions.findIndex((a) => a.id === selected);
    void apply({ op: 'add', dt, command, values, index: at < 0 ? null : at + 1 });
  };
  const move = (step: number, index: number) => {
    if (index >= 0 && index < actions.length) void apply({ op: 'move', id: step, dt, index });
  };
  const show = (next: Panel) => {
    commit();
    // Panels read the saved project, so wait for the last save.
    void queue.current.then(() => {
      if (next === 'files') reloadFiles();
      setPanel(next);
    });
  };
  const savePrefs = (next: Prefs) => {
    setPrefs(next);
    api.put('/api/prefs', next).catch(failed);
  };

  const dropFiles = async (list: FileList) => {
    try {
      const paths = [];
      for (const file of list) {
        notify(`Uploading ${file.name}…`);
        const upload = await api.upload(file);
        await api.post(`${base}/files`, { path: `Files/${file.name}`, upload });
        paths.push(file.name);
      }
      if (await apply({ op: 'add_files', dt, paths })) reloadFiles();
    } catch (e) {
      failed(e);
    }
  };

  const onKey = (e: KeyboardEvent) => {
    const mod = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    if (mod && key === 'k') {
      e.preventDefault();
      show('palette');
      return;
    }
    if (panel || document.querySelector('dialog[open]')) return;
    const target = e.target as HTMLElement;
    const typing = !!target.closest('input, textarea, select, [contenteditable="true"]');
    const at = actions.findIndex((a) => a.id === selected);
    const run = (work: () => void) => {
      e.preventDefault();
      work();
    };
    if (mod && key === 's') run(commit);
    else if (mod && key === 'o') run(() => go('/'));
    else if (mod && (key === 'g' || key === 'p')) run(() => show('script'));
    else if (mod && key === 'd' && saved) run(() => void apply({ op: 'duplicate', id: saved.id }));
    else if (mod && key === 'e' && saved) run(() => void apply({ op: 'disable', id: saved.id, disabled: !saved.disabled }));
    else if (e.altKey && e.key === 'ArrowUp' && saved) run(() => move(saved.id, at - 1));
    else if (e.altKey && e.key === 'ArrowDown' && saved) run(() => move(saved.id, at + 1));
    else if (e.key === 'F5') run(() => show('run'));
    else if (e.key === 'F7') run(() => show('checks'));
    else if (e.key === 'F1' && draft) {
      const help = catalog?.commands.find((c) => c.command === draft.command)?.help_url;
      if (help) run(() => window.open(help, '_blank', 'noreferrer'));
    } else if (typing) return;
    else if (mod && ((e.shiftKey && key === 'z') || key === 'y')) run(() => history('redo'));
    else if (mod && key === 'z') run(() => history('undo'));
    else if (mod && key === 'c' && draft && !window.getSelection()?.toString()) clipboard.current = draft;
    else if (mod && key === 'v' && clipboard.current) {
      const action = clipboard.current;
      run(() => void apply({ op: 'paste', dt, action, index: at < 0 ? null : at + 1 }));
    } else if (e.key === 'Delete' && saved) run(() => void apply({ op: 'remove', id: saved.id }));
    else if ((e.key === 'ArrowUp' || e.key === 'ArrowDown') && !e.altKey && !target.closest('.grip, .menu')) {
      const next = actions[at < 0 ? 0 : Math.max(0, Math.min(actions.length - 1, at + (e.key === 'ArrowUp' ? -1 : 1)))];
      if (next) run(() => select(next.id));
    }
  };
  const keys = useRef(onKey);
  keys.current = onKey;
  useEffect(() => {
    const listen = (e: KeyboardEvent) => keys.current(e);
    window.addEventListener('keydown', listen);
    return () => window.removeEventListener('keydown', listen);
  }, []);

  if (!project || !catalog) return <p className="loading">Opening the project…</p>;

  const errors = project.issues.filter((i) => i.severity === 'Error').length;
  const panelProps = { project, apply, onClose: () => setPanel(null) };
  const paletteItems: PaletteItem[] = [
    { label: 'Test or deploy', hint: 'F5', run: () => show('run') },
    { label: 'Preview script', hint: 'Ctrl+P', run: () => show('script') },
    { label: 'Checks', hint: 'F7', run: () => show('checks') },
    { label: 'Project settings', run: () => show('settings') },
    { label: 'Project files', run: () => show('files') },
    { label: 'Detection rule', run: () => show('detection') },
    { label: 'Intune package and upload', run: () => show('intune') },
    { label: 'Documentation (PDF)', run: () => show('docs') },
    { label: 'Undo', hint: 'Ctrl+Z', run: () => history('undo') },
    { label: 'Redo', hint: 'Ctrl+Y', run: () => history('redo') },
    { label: 'All projects', hint: 'Ctrl+O', run: () => go('/') },
    { label: 'Add custom script', run: () => add(CUSTOM) },
    ...catalog.commands.map((c) => ({ label: `Add ${c.name}`, hint: c.command, run: () => add(c.command) })),
  ];

  return (
    <div className="editor">
      <header className="appbar">
        <button className="icon" aria-label="All projects" title="All projects (Ctrl+O)" onClick={() => go('/')}>
          <ArrowLeft />
        </button>
        <h1>{project.settings.project_name || 'Untitled project'}</h1>
        <span className="hint" role="status">
          {saving ? 'Saving…' : 'Saved'}
        </span>
        <button className="icon" aria-label="Undo" title={project.undo_label ? `Undo ${project.undo_label}` : 'Undo'} disabled={!project.undo_label && !draft} onClick={() => history('undo')}>
          <Undo2 />
        </button>
        <button className="icon" aria-label="Redo" title={project.redo_label ? `Redo ${project.redo_label}` : 'Redo'} disabled={!project.redo_label} onClick={() => history('redo')}>
          <Redo2 />
        </button>
        <span className="spacer" />
        <button onClick={() => show('palette')} title="All commands (Ctrl+K)">
          <Command /> <span className="label">Commands</span>
        </button>
        <Menu
          label={
            <>
              <Settings /> <span className="label">Project</span>
            </>
          }
          items={[
            ['Settings', () => show('settings'), <Settings key="i" />],
            ['Files', () => show('files'), <FolderOpen key="i" />],
            ['Detection rule', () => show('detection'), <ShieldCheck key="i" />],
            ['Documentation (PDF)', () => show('docs'), <FileText key="i" />],
          ]}
        />
        <button onClick={() => show('checks')} title="Checks (F7)">
          <ListChecks /> <span className="label">Checks</span>
          {project.issues.length > 0 && <span className={errors ? 'badge bad' : 'badge'}>{project.issues.length}</span>}
        </button>
        <button onClick={() => show('script')} title="Preview script (Ctrl+P)">
          <FileCode2 /> <span className="label">Script</span>
        </button>
        <button onClick={() => show('intune')}>
          <CloudUpload /> <span className="label">Intune</span>
        </button>
        <button className="primary" onClick={() => show('run')} title="Test or deploy (F5)">
          <Play /> <span className="label">Test</span>
        </button>
      </header>

      <Library catalog={catalog} add={add} />

      <main
        className="sequence"
        onDragOver={(e) => e.dataTransfer.types.includes('Files') && e.preventDefault()}
        onDrop={(e) => {
          if (!e.dataTransfer.files.length) return;
          e.preventDefault();
          void dropFiles(e.dataTransfer.files);
        }}
      >
        <div className="tabs" role="group" aria-label="Sequence">
          {TABS.map(([type, key, label]) => (
            <button
              key={type}
              aria-pressed={dt === type}
              onClick={() => {
                commit();
                setSelected(null);
                setDt(type);
              }}
            >
              {label} <span className="count">{project.sequences[key].length}</span>
            </button>
          ))}
        </div>
        {saved && (
          <div className="step-tools">
            <button onClick={() => void apply({ op: 'duplicate', id: saved.id })}>Duplicate</button>
            <button onClick={() => void apply({ op: 'disable', id: saved.id, disabled: !saved.disabled })}>
              {saved.disabled ? 'Enable' : 'Disable'}
            </button>
            <button onClick={() => (clipboard.current = draft)}>Copy</button>
            <button onClick={() => void apply({ op: 'remove', id: saved.id })}>Delete</button>
          </div>
        )}
        <div className="scroll">
          <Sequence actions={actions} issues={project.issues} selected={selected} select={select} move={move} />
        </div>
      </main>

      <aside className="inspector" aria-label="Step properties">
        {draft ? (
          <Inspector
            key={draft.id}
            action={draft}
            catalog={catalog}
            issues={project.issues.filter((i) => i.action_id === draft.id)}
            files={files.filter((f) => !f.dir && f.path.startsWith('Files/')).map((f) => f.path.slice(6).replace(/\//g, '\\'))}
            edit={edit}
            commit={commit}
          />
        ) : (
          <div className="empty">
            <p className="hint">Select a step to edit its parameters.</p>
          </div>
        )}
      </aside>

      {panel === 'settings' && <SettingsPanel {...panelProps} />}
      {panel === 'detection' && <DetectionPanel {...panelProps} />}
      {panel === 'files' && <FilesPanel {...panelProps} dt={dt} files={files} reload={reloadFiles} />}
      {panel === 'script' && <ScriptPanel {...panelProps} syntax={catalog.syntax_check} />}
      {panel === 'checks' && (
        <ChecksPanel
          {...panelProps}
          open={(issue) => {
            setPanel(null);
            if (issue.action_id && issue.dt) {
              setDt(issue.dt);
              setSelected(issue.action_id);
            } else {
              setPanel('settings');
            }
          }}
        />
      )}
      {panel === 'run' && <RunPanel {...panelProps} saved={prefs.remote ?? null} save={(remote) => savePrefs({ ...prefs, remote })} />}
      {panel === 'intune' && (
        <IntunePanel
          {...panelProps}
          saved={prefs.intune ?? null}
          save={(intune) => savePrefs({ ...prefs, intune })}
          editDetection={() => setPanel('detection')}
        />
      )}
      {panel === 'docs' && <DocsPanel {...panelProps} />}
      {panel === 'palette' && <Palette items={paletteItems} onClose={() => setPanel(null)} />}
    </div>
  );
}
