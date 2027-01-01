import { t } from "../../apps/web/i18n.js";
import {
  ORDER_CARDS,
  VEHICLE_CARDS,
  cardLabel,
  resetCardLayout,
  toggleCardVisibility,
  type CardDef,
  type CardSection,
} from "../lib/card-layout";
import { useCardLayout } from "../hooks/useCardLayout";
import { IconGrip } from "./icons";
import {
  DndContext,
  KeyboardSensor,
  PointerSensor,
  closestCenter,
  useSensor,
  useSensors,
  type DragEndEvent,
} from "@dnd-kit/core";
import {
  SortableContext,
  arrayMove,
  rectSortingStrategy,
  sortableKeyboardCoordinates,
  useSortable,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";

function SortableCardRow({
  id,
  label,
  description,
  visible,
  onToggle,
}: {
  id: string;
  label: string;
  description?: string;
  visible: boolean;
  onToggle: () => void;
}) {
  const { attributes, listeners, setNodeRef, setActivatorNodeRef, transform, transition, isDragging } =
    useSortable({ id });

  const style = {
    transform: CSS.Transform.toString(transform),
    transition,
    opacity: isDragging ? 0.6 : 1,
  };

  return (
    <div ref={setNodeRef} style={style} className="card-manager-row">
      <button
        type="button"
        className="card-tool-btn card-drag-btn"
        title={t`拖拽排序`}
        aria-label={t`拖拽排序`}
        ref={setActivatorNodeRef}
        {...attributes}
        {...listeners}
      >
        <IconGrip />
      </button>
      <label className="card-manager-label">
        <input type="checkbox" checked={visible} onChange={onToggle} />
        <span>
          <strong>{label}</strong>
          {description && <span className="muted card-manager-desc">{description}</span>}
        </span>
      </label>
    </div>
  );
}

function CardSectionManager({
  section,
  defs,
  title,
  twoColumn = false,
}: {
  section: CardSection;
  defs: CardDef[];
  title: string;
  twoColumn?: boolean;
}) {
  const [layout, updateLayout] = useCardLayout(section, defs);
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 6 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );

  const onDragEnd = (event: DragEndEvent) => {
    const { active, over } = event;
    if (!over || active.id === over.id) return;

    const activeId = String(active.id);
    const overId = String(over.id);
    const oldIndex = layout.order.indexOf(activeId);
    const newIndex = layout.order.indexOf(overId);
    if (oldIndex < 0 || newIndex < 0) return;

    updateLayout({
      ...layout,
      order: arrayMove(layout.order, oldIndex, newIndex),
    });
  };

  const toggleVisible = (id: string) => {
    updateLayout(toggleCardVisibility(layout, id));
  };

  const handleReset = () => {
    const next = resetCardLayout(section);
    updateLayout(next);
  };

  return (
    <details className="setting-more">
      <summary>{layout.hidden.length ? t`${title}，隐藏了 ${layout.hidden.length} 张` : t`${title}，${defs.length} 张都显示`}</summary>
      <div className="card-manager-head">
        <p className="muted api-hint">{t`勾选要显示的，拖拽调整顺序。看的时候也可以用卡片右上角的按钮隐藏。`}</p>
        <button type="button" className="btn ghost btn-sm" onClick={handleReset}>{t`恢复默认`}</button>
      </div>
      <DndContext
        sensors={sensors}
        collisionDetection={closestCenter}
        onDragEnd={onDragEnd}
      >
        <SortableContext
          items={layout.order}
          strategy={twoColumn ? rectSortingStrategy : verticalListSortingStrategy}
        >
          <div className={`card-manager-list${twoColumn ? " card-manager-list-cols2" : ""}`}>
            {layout.order.map((id) => (
              <SortableCardRow
                key={id}
                id={id}
                label={cardLabel(defs, id)}
                description={defs.find((d) => d.id === id)?.description}
                visible={!layout.hidden.includes(id)}
                onToggle={() => toggleVisible(id)}
              />
            ))}
          </div>
        </SortableContext>
      </DndContext>
    </details>
  );
}

export function CardLayoutSettings() {
  return <>
    <CardSectionManager section="vehicle" defs={VEHICLE_CARDS} title={t`车况卡片`} twoColumn />
    <CardSectionManager section="orders" defs={ORDER_CARDS} title={t`服务订单卡片`} twoColumn />
  </>;
}
