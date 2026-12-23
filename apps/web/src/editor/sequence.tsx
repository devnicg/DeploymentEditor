import { closestCenter, DndContext, KeyboardSensor, PointerSensor, useSensor, useSensors } from '@dnd-kit/core';
import { SortableContext, sortableKeyboardCoordinates, useSortable, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { CircleAlert, GripVertical, Lightbulb, TriangleAlert } from 'lucide-react';
import { useEffect, useRef } from 'react';
import type { Action } from '../api/types/Action';
import type { Issue } from '../api/types/Issue';
import { CommandIcon } from './icons';

export function SeverityIcon({ severity }: { severity: Issue['severity'] }) {
  const Icon = severity === 'Error' ? CircleAlert : severity === 'Warning' ? TriangleAlert : Lightbulb;
  return <Icon className={`severity ${severity.toLowerCase()}`} role="img" aria-label={severity} />;
}

/** The value that says most about a step, shown under its name. */
function summary(a: Action) {
  const preferred = ['FilePath', 'Name', 'LiteralPath', 'Path', 'ProductCode', 'Message', 'Script'];
  const value = preferred.map((p) => a.values.find(([n, v]) => n === p && v)?.[1]).find(Boolean);
  return value?.split(/\r?\n/).find((l) => l.trim()) ?? '';
}

function Row(props: { action: Action; index: number; selected: boolean; worst?: Issue; select: () => void }) {
  const { action } = props;
  const sortable = useSortable({ id: action.id });
  const ref = useRef<HTMLLIElement | null>(null);
  useEffect(() => {
    if (props.selected) ref.current?.scrollIntoView({ block: 'nearest' });
  }, [props.selected]);
  return (
    <li
      ref={(node) => {
        ref.current = node;
        sortable.setNodeRef(node);
      }}
      style={{ transform: CSS.Transform.toString(sortable.transform), transition: sortable.transition }}
      className={['step', props.selected && 'selected', action.disabled && 'disabled', sortable.isDragging && 'dragging']
        .filter(Boolean)
        .join(' ')}
    >
      <button className="grip" aria-label={`Reorder ${action.name}`} {...sortable.attributes} {...sortable.listeners}>
        <GripVertical />
      </button>
      <button className="body" aria-current={props.selected || undefined} onClick={props.select}>
        <span className="number">{props.index + 1}</span>
        <CommandIcon command={action.command} />
        <span className="text">
          <span className="name">{action.name || action.command}</span>
          <small>{summary(action)}</small>
        </span>
        {action.conditions && <span className="tag">conditional</span>}
        {action.disabled && <span className="tag">disabled</span>}
        {props.worst && <SeverityIcon severity={props.worst.severity} />}
      </button>
    </li>
  );
}

export function Sequence(props: {
  actions: Action[];
  issues: Issue[];
  selected: number | null;
  select: (id: number) => void;
  move: (id: number, index: number) => void;
}) {
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );
  if (!props.actions.length) {
    return (
      <div className="empty">
        <p>This sequence has no steps.</p>
        <p className="hint">Pick a command from the library, press Ctrl+K, or drop an installer here.</p>
      </div>
    );
  }
  const order = ['Error', 'Warning', 'Hint'];
  return (
    <DndContext
      sensors={sensors}
      collisionDetection={closestCenter}
      onDragEnd={({ active, over }) => {
        if (over && active.id !== over.id) {
          props.move(Number(active.id), props.actions.findIndex((a) => a.id === over.id));
        }
      }}
    >
      <SortableContext items={props.actions.map((a) => a.id)} strategy={verticalListSortingStrategy}>
        <ol className="steps">
          {props.actions.map((a, i) => (
            <Row
              key={a.id}
              action={a}
              index={i}
              selected={a.id === props.selected}
              worst={props.issues
                .filter((x) => x.action_id === a.id)
                .sort((x, y) => order.indexOf(x.severity) - order.indexOf(y.severity))[0]}
              select={() => props.select(a.id)}
            />
          ))}
        </ol>
      </SortableContext>
    </DndContext>
  );
}
