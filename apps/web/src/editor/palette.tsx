import { useState } from 'react';
import { Dialog } from '../ui';

export interface PaletteItem {
  label: string;
  hint?: string;
  run: () => void;
}

export function Palette({ items, onClose }: { items: PaletteItem[]; onClose: () => void }) {
  const [query, setQuery] = useState('');
  const [at, setAt] = useState(0);
  const needle = query.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = items.filter((i) => needle.every((n) => `${i.label} ${i.hint ?? ''}`.toLowerCase().includes(n))).slice(0, 40);
  const choose = (item?: PaletteItem) => {
    if (!item) return;
    onClose();
    item.run();
  };
  return (
    <Dialog title="Go to a command" onClose={onClose}>
      <input
        type="search"
        role="combobox"
        aria-expanded="true"
        aria-controls="palette-list"
        aria-activedescendant={shown[at] ? `palette-${at}` : undefined}
        aria-label="Command"
        value={query}
        // eslint-disable-next-line jsx-a11y/no-autofocus
        autoFocus
        onChange={(e) => {
          setQuery(e.target.value);
          setAt(0);
        }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown') setAt(Math.min(at + 1, shown.length - 1));
          else if (e.key === 'ArrowUp') setAt(Math.max(at - 1, 0));
          else if (e.key === 'Enter') choose(shown[at]);
          else return;
          e.preventDefault();
          requestAnimationFrame(() => document.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' }));
        }}
      />
      <ul id="palette-list" role="listbox" aria-label="Matching commands" className="palette">
        {shown.map((item, i) => (
          // Keyboard selection is handled by the input (combobox pattern).
          // eslint-disable-next-line jsx-a11y/click-events-have-key-events
          <li key={item.label + item.hint} id={`palette-${i}`} role="option" aria-selected={i === at} onClick={() => choose(item)} onPointerMove={() => setAt(i)}>
            <span>{item.label}</span>
            {item.hint && <span className="hint">{item.hint}</span>}
          </li>
        ))}
      </ul>
    </Dialog>
  );
}
