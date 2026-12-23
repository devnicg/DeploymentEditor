import {
  AppWindow,
  ArrowLeftRight,
  CircleStop,
  Code2,
  Copy,
  Download,
  Pencil,
  Play,
  Search,
  SquareCheck,
  SquarePlus,
  SquareTerminal,
  SquareX,
  Trash2,
  type LucideIcon,
} from 'lucide-react';

const BY_VERB: Record<string, LucideIcon> = {
  Get: Search,
  Set: Pencil,
  Update: Pencil,
  New: SquarePlus,
  Add: SquarePlus,
  Remove: Trash2,
  Clear: Trash2,
  Uninstall: Trash2,
  Unregister: Trash2,
  Start: Play,
  Invoke: Play,
  Stop: CircleStop,
  Block: CircleStop,
  Disable: CircleStop,
  Show: AppWindow,
  Close: SquareX,
  Copy: Copy,
  Test: SquareCheck,
  Install: Download,
  Register: Download,
  Enable: Download,
  Convert: ArrowLeftRight,
  ConvertTo: ArrowLeftRight,
};

export const CUSTOM = '#CustomScript';

export function CommandIcon({ command }: { command: string }) {
  const Icon = command === CUSTOM ? Code2 : (BY_VERB[command.split('-')[0] ?? ''] ?? SquareTerminal);
  return <Icon className="command-icon" aria-hidden="true" />;
}
