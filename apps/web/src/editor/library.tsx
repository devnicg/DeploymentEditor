import { Search } from 'lucide-react';
import { useMemo, useState } from 'react';
import type { CatalogView } from '../api/types/CatalogView';
import { CommandIcon, CUSTOM } from './icons';

export const COMMON = [
  'Start-ADTProcess',
  'Start-ADTMsiProcess',
  'Uninstall-ADTApplication',
  'Show-ADTInstallationWelcome',
  'Show-ADTInstallationProgress',
  'Show-ADTInstallationPrompt',
  'Copy-ADTFile',
  'Remove-ADTFile',
  'New-ADTShortcut',
  'Set-ADTRegistryKey',
  'Remove-ADTRegistryKey',
  'Get-ADTApplication',
];

export interface Insert {
  label: string;
  command: string;
  values: [string, string][];
}

export const TEMPLATES: Insert[] = [
  { label: 'Run EXE', command: 'Start-ADTProcess', values: [['FilePath', 'setup.exe'], ['ArgumentList', '/S']] },
  { label: 'Install MSI', command: 'Start-ADTMsiProcess', values: [['Action', 'Install'], ['FilePath', 'setup.msi']] },
  { label: 'Uninstall application', command: 'Uninstall-ADTApplication', values: [['Name', '']] },
  { label: 'Create shortcut', command: 'New-ADTShortcut', values: [['LiteralPath', '$envCommonDesktop\\App.lnk'], ['TargetPath', '']] },
  { label: 'Set registry value', command: 'Set-ADTRegistryKey', values: [['LiteralPath', 'HKEY_LOCAL_MACHINE\\SOFTWARE\\'], ['Name', ''], ['Value', '']] },
  { label: 'Copy files', command: 'Copy-ADTFile', values: [['Path', '$adtSession.DirFiles\\'], ['Destination', '']] },
  { label: 'Create folder', command: 'New-ADTFolder', values: [['LiteralPath', '']] },
  { label: 'Remove file', command: 'Remove-ADTFile', values: [['LiteralPath', '']] },
  { label: 'Show welcome, close apps', command: 'Show-ADTInstallationWelcome', values: [] },
  { label: 'Show progress', command: 'Show-ADTInstallationProgress', values: [] },
  { label: 'Show prompt', command: 'Show-ADTInstallationPrompt', values: [['Message', ''], ['ButtonRightText', 'OK']] },
  { label: 'Ask for restart', command: 'Show-ADTInstallationRestartPrompt', values: [] },
];

export function Library(props: { catalog: CatalogView; add: (command: string, values?: [string, string][]) => void }) {
  const [query, setQuery] = useState('');
  const groups = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const all = props.catalog.commands.filter(
      (c) => !needle || `${c.name} ${c.command} ${c.description}`.toLowerCase().includes(needle),
    );
    if (needle) return [['Matches', all] as const];
    const common = COMMON.flatMap((name) => all.filter((c) => c.command === name));
    return [
      ['Frequently used', common] as const,
      ['All commands', all] as const,
    ];
  }, [props.catalog, query]);

  const item = (command: string, title: string, description?: string, values?: [string, string][]) => (
    <li key={`${command}${title}`}>
      <button onClick={() => props.add(command, values)} title={description || command}>
        <CommandIcon command={command} />
        <span>
          {title}
          {command !== CUSTOM && <small>{command}</small>}
        </span>
      </button>
    </li>
  );

  return (
    <nav className="library" aria-label="Command library">
      <div className="search">
        <Search aria-hidden="true" />
        <input type="search" placeholder="Search commands" aria-label="Search commands" value={query} onChange={(e) => setQuery(e.target.value)} />
      </div>
      <div className="scroll">
        {!query && (
          <>
            <ul>{item(CUSTOM, 'Custom script')}</ul>
            <details>
              <summary>Quick inserts</summary>
              <ul>{TEMPLATES.map((t) => item(t.command, t.label, undefined, t.values))}</ul>
            </details>
          </>
        )}
        {groups.map(([title, commands]) => (
          <details key={title} open={title !== 'All commands'}>
            <summary>
              {title} <span className="count">{commands.length}</span>
            </summary>
            <ul>{commands.map((c) => item(c.command, c.name, c.description))}</ul>
          </details>
        ))}
      </div>
    </nav>
  );
}
