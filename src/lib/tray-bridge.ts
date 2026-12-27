import type { TrayDashboard } from "./tray-panel";

export interface TrayActionResult {
  ok: boolean;
  error?: string;
}

export interface TrayBridge {
  close(): void;
  open(page?: string): void;
  refresh(): Promise<TrayActionResult>;
  checkin(): Promise<TrayActionResult>;
  welfare(): Promise<TrayActionResult>;
  selectCar(id: string): Promise<TrayActionResult>;
  quit(): void;
  resize(height: number): void;
  onRefresh(callback: () => void): () => void;
  /** 记住面板显示一辆还是全部车辆 */
  showAll(all: boolean): void;
  /** 以下只有桌面小组件使用 */
  widgetSize(width: number, height: number): void;
  widgetDrag(): void;
  widgetMenu(choices: { id: string; label: string; checked: boolean }[]): void;
}

declare global {
  interface Window {
    nioTray?: TrayBridge;
    /** 面板打开时是否显示全部车辆，由壳层保存 */
    nioTrayAll?: boolean;
    /** 小组件打开时显示哪辆车，由壳层保存 */
    nioWidgetShows?: string | null;
    /** 小组件右键菜单选了显示哪辆车 */
    nioWidgetShow?: (id: string) => void;
  }
}

export type { TrayDashboard };
