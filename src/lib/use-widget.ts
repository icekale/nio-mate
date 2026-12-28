import { useEffect, useRef, type PointerEvent } from "react";
import type { TrayBridge } from "./tray-bridge";

/** 桌面小组件的窗口：大小随内容变化，按住移动可以换位置 */
export function useWidget(bridge: TrayBridge) {
  const box = useRef<HTMLDivElement>(null);
  const pressed = useRef<{ x: number; y: number } | null>(null);
  const dragged = useRef(false);

  useEffect(() => {
    const el = box.current!;
    const observer = new ResizeObserver(() => bridge.widgetSize(el.offsetWidth, el.offsetHeight));
    observer.observe(el);
    return () => observer.disconnect();
  }, [bridge]);

  /** 按住移动才算拖动；窗口由系统移动，松手时页面仍会收到一次点击，要忽略 */
  const move = (event: PointerEvent) => {
    const from = pressed.current;
    if (!from || Math.hypot(event.screenX - from.x, event.screenY - from.y) < 4) return;
    pressed.current = null;
    dragged.current = true;
    bridge.widgetDrag();
  };

  return {
    ref: box,
    onPointerDown: (event: PointerEvent) => { dragged.current = false; pressed.current = event.button === 0 ? { x: event.screenX, y: event.screenY } : null; },
    onClickCapture: (event: { stopPropagation(): void }) => { if (dragged.current) event.stopPropagation(); },
    onPointerMove: move,
    onPointerUp: () => { pressed.current = null; },
  };
}
