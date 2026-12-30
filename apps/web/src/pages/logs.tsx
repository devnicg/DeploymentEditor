import { ArrowLeft } from 'lucide-react';
import { useEffect, useState } from 'react';
import { api } from '../api/client';
import type { LogSeverity } from '../api/types/LogSeverity';
import type { LogView } from '../api/types/LogView';
import { go } from '../main';
import { Check, failed } from '../ui';

const SHOWN = 2000;

export function LogsPage() {
  const [view, setView] = useState<LogView | null>(null);
  const [busy, setBusy] = useState(false);
  const [query, setQuery] = useState('');
  const [levels, setLevels] = useState<Record<LogSeverity, boolean>>({ Error: true, Warning: true, Info: true });
  useEffect(() => {
    document.title = 'Log reader · Deployment Editor';
  }, []);

  const open = async (files: FileList) => {
    setBusy(true);
    try {
      const uploads = [];
      for (const file of files) uploads.push(await api.upload(file));
      setView(await api.post<LogView>('/api/logs', { uploads }));
    } catch (e) {
      failed(e);
    } finally {
      setBusy(false);
    }
  };

  const needle = query.toLowerCase();
  const matches =
    view?.entries.filter(
      (e) => levels[e.severity] && (!needle || `${e.component} ${e.message}`.toLowerCase().includes(needle)),
    ) ?? [];

  return (
    <div className="page">
      <header className="appbar">
        <button onClick={() => go('/')}>
          <ArrowLeft /> Projects
        </button>
        <h1>Log reader</h1>
      </header>
      <main className="logs">
        <div className="row wrap">
          <label className="file">
            Open log files
            <input type="file" multiple accept=".log,.txt" onChange={(e) => e.target.files?.length && open(e.target.files)} />
          </label>
          {view && (
            <>
              <input type="search" aria-label="Search messages" placeholder="Search messages" value={query} onChange={(e) => setQuery(e.target.value)} />
              {(['Error', 'Warning', 'Info'] as const).map((level) => (
                <Check key={level} label={level} checked={levels[level]} onChange={(v) => setLevels({ ...levels, [level]: v })} />
              ))}
            </>
          )}
        </div>
        {busy && <p role="status">Reading…</p>}
        {!view ? (
          <p className="hint">
            Choose PSADT or CMTrace logs. On a managed device they are usually in C:\Windows\Logs\Software. Files are read
            once and not stored.
          </p>
        ) : (
          <>
            <p className="hint" role="status">
              {matches.length} of {view.entries.length} lines
              {matches.length > SHOWN && `, showing the first ${SHOWN}. Narrow the search to see the rest.`}
            </p>
            <table className="list log">
              <thead>
                <tr>
                  <th scope="col">Time</th>
                  <th scope="col">Level</th>
                  <th scope="col">Component</th>
                  <th scope="col">Message</th>
                </tr>
              </thead>
              <tbody>
                {matches.slice(0, SHOWN).map((e, i) => (
                  <tr key={i} className={e.severity.toLowerCase()}>
                    <td title={view.files[e.file]}>
                      {e.date} {e.time}
                    </td>
                    <td>{e.severity}</td>
                    <td>{e.component}</td>
                    <td className="mono">{e.message}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </>
        )}
      </main>
    </div>
  );
}
