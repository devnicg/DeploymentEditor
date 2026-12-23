import '@fontsource-variable/ibm-plex-sans/wght.css';
import '@fontsource/ibm-plex-mono/400.css';
import { StrictMode, useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { api } from './api/client';
import type { Me } from './api/types/Me';
import { EditorPage } from './editor';
import { LogsPage } from './pages/logs';
import { ProjectsPage } from './pages/projects';
import './styles.css';
import { failed, Toasts } from './ui';

export function go(path: string) {
  window.history.pushState(null, '', path);
  window.dispatchEvent(new PopStateEvent('popstate'));
}

function App() {
  const [me, setMe] = useState<Me | null>(null);
  const [path, setPath] = useState(window.location.pathname);
  useEffect(() => {
    api.me().then(setMe, failed);
    const onPop = () => setPath(window.location.pathname);
    window.addEventListener('popstate', onPop);
    return () => window.removeEventListener('popstate', onPop);
  }, []);
  const project = /^\/p\/([0-9a-f-]{36})$/.exec(path)?.[1];
  return (
    <>
      {!me ? (
        <p className="loading">Loading…</p>
      ) : project ? (
        <EditorPage key={project} id={project} />
      ) : path === '/logs' ? (
        <LogsPage />
      ) : (
        <ProjectsPage me={me} />
      )}
      <Toasts />
    </>
  );
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
