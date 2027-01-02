import { t } from "../../apps/web/i18n.js";
import { closestCenter, DndContext, KeyboardSensor, PointerSensor, useSensor, useSensors, type DragEndEvent } from "@dnd-kit/core";
import { arrayMove, rectSortingStrategy, SortableContext, sortableKeyboardCoordinates, useSortable } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import type { ReactNode } from "react";
import type { CardLayoutState } from "../lib/card-layout";
import { IconGrip } from "./icons";

type Draw = (id: string, handle: ReactNode) => ReactNode;

function Place({ id, className, draw }: { id: string; className: string; draw: Draw }) {
  const { attributes, listeners, setNodeRef, setActivatorNodeRef, transform, transition, isDragging } = useSortable({ id });
  const handle = <button type="button" className="card-tool-btn card-drag-btn needs-operate" ref={setActivatorNodeRef}
    title={t`拖拽排序`} {...attributes} {...listeners} aria-label={t`拖拽排序`}><IconGrip /></button>;
  return <div ref={setNodeRef} className={className} data-card={id}
    style={{ transform: CSS.Transform.toString(transform), transition, opacity: isDragging ? 0.55 : 1, zIndex: isDragging ? 2 : undefined }}>{draw(id, handle)}</div>;
}

/** 可以拖动排序的卡片。按住手柄拖，也可以用键盘；`shown` 是列出来的几张，没有列出的保留原来的位置 */
export function SortableCards({ layout, onLayout, shown, className, placeClass, children }: {
  layout: CardLayoutState;
  onLayout: (next: CardLayoutState) => void;
  shown: string[];
  className: string;
  placeClass: string;
  children: Draw;
}) {
  // 移动几个像素才算拖，不然点一下手柄也会动
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 6 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }));
  const drop = ({ active, over }: DragEndEvent) => {
    const from = layout.order.indexOf(String(active.id)), to = layout.order.indexOf(String(over?.id));
    if (from >= 0 && to >= 0 && from !== to) onLayout({ ...layout, order: arrayMove(layout.order, from, to) });
  };
  return <DndContext sensors={sensors} collisionDetection={closestCenter} onDragEnd={drop}>
    <SortableContext items={shown} strategy={rectSortingStrategy}>
      <div className={className}>{shown.map(id => <Place key={id} id={id} className={placeClass} draw={children} />)}</div>
    </SortableContext>
  </DndContext>;
}

/** 页面上的卡片；设置里收起的和 `skip` 里的不列 */
export function CardGrid({ layout, onLayout, skip = [], className = "dash-grid", children }: {
  layout: CardLayoutState;
  onLayout: (next: CardLayoutState) => void;
  skip?: string[];
  className?: string;
  children: Draw;
}) {
  const shown = layout.order.filter(id => !layout.hidden.includes(id) && !skip.includes(id));
  if (!shown.length) return <p className="muted card-grid-empty">{t`当前没有显示的卡片，请在「外观与卡片」中开启。`}</p>;
  return <SortableCards layout={layout} onLayout={onLayout} shown={shown} className={className} placeClass="sortable-card-item">{children}</SortableCards>;
}
