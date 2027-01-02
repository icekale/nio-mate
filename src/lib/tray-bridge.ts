import type { RadioCommand, RadioNow, RadioShown } from "./radio";
import type { SystemWidgetBoard, TrayDashboard } from "./tray-panel";

export interface TrayActionResult {
  ok: boolean;
  error?: string;
}

export interface WidgetChoice {
  id: string;
  label: string;
  checked: boolean;
  disabled?: boolean;
}

export interface TrayBridge {
  close(): void;
  open(page?: string): void;
  refresh(): Promise<TrayActionResult>;
  /** 不指定账号时，是当前车辆对应的蔚来账号 */
  checkin(account?: string): Promise<TrayActionResult>;
  welfare(account?: string): Promise<TrayActionResult>;
  selectCar(id: string): Promise<TrayActionResult>;
  quit(): void;
  resize(height: number): void;
  onRefresh(callback: () => void): () => void;
  /** 记住面板显示一辆还是全部车辆 */
  showAll(all: boolean): void;
  /** 小组件控制面板里的播放器 */
  radio(command: RadioCommand): void;
  /** 面板的播放器告诉小组件现在的节目 */
  radioState(now: RadioNow): void;
  /** 系统小组件显示的内容；没有变化时壳层不会重新加载它们 */
  systemWidget(board: SystemWidgetBoard): void;
  /** 在浏览器里打开 NIO Radio 完整版 */
  radioOpen(): void;
  /** 以下只有桌面小组件使用 */
  widgetSize(width: number, height: number): void;
  widgetDrag(): void;
  /** 右键菜单：显示什么，和小组件的大小（small、medium），两组分开列 */
  widgetMenu(shows: WidgetChoice[], sizes?: WidgetChoice[]): void;
  /** 与在右键菜单里选一项相同：由壳层记住，再调用 nioWidgetShow */
  widgetShow(id: string): void;
}

declare global {
  interface Window {
    nioTray?: TrayBridge;
    /** 面板打开时是否显示全部车辆，由壳层保存 */
    nioTrayAll?: boolean;
    /** 小组件打开时显示什么，由壳层保存：哪辆车，或电台的 list（带节目单）和 player */
    nioWidgetShows?: string | null;
    /** 小组件打开时，单独一辆车是不是中号，由壳层保存 */
    nioWidgetMedium?: boolean;
    /** 小组件右键菜单选了显示什么或大小；两项都会给出 */
    nioWidgetShow?: (shows: string | null, medium: boolean) => void;
    /** 电台显示在哪里，由壳层保存；改动时调用 nioRadioShow */
    nioRadioShown?: RadioShown;
    nioRadioShow?: (shown: RadioShown) => void;
    nioRadioDo?: (command: RadioCommand) => void;
    /** 小组件显示的节目；改动时调用 nioRadioTell */
    nioRadioNow?: RadioNow | null;
    nioRadioTell?: (now: RadioNow) => void;
  }
}

export type { TrayDashboard };
