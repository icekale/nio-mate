import { BrowserWindow, ipcMain, screen, type IpcMainInvokeEvent } from "electron";
import path from "node:path";

export interface TrayPanelOptions {
  /** 应用服务端口；服务尚未启动时返回 0，面板会等待端口就绪 */
  port: () => number;
  onShowWindow: (page?: string) => void;
  onQuit: () => void;
  onSelectCar: (id: string) => Promise<void>;
}

export interface TrayPanelController {
  toggle: (bounds: Electron.Rectangle) => void;
  hide: () => void;
  isVisible: () => boolean;
  notify: () => void;
  destroy: () => void;
}

const PANEL_WIDTH = 342;
const DEFAULT_HEIGHT = 470;
const GAP = 6;

export function createTrayPanelController(opts: TrayPanelOptions): TrayPanelController {
  let win: BrowserWindow | null = null;
  let anchor: Electron.Rectangle | null = null;
  let lastHiddenAt = 0;

  const origin = () => `http://127.0.0.1:${opts.port()}`;
  const isFromPanel = (event: { sender: Electron.WebContents; senderFrame: Electron.WebFrameMain | null }) => {
    if (!win || win.isDestroyed()) return false;
    const sender = win.webContents;
    return event.sender === sender && event.senderFrame === sender.mainFrame && new URL(sender.getURL()).origin === origin();
  };

  async function waitForPort(): Promise<number> {
    for (let i = 0; i < 60; i++) {
      const port = opts.port();
      if (port > 0) return port;
      await new Promise(resolve => setTimeout(resolve, 100));
    }
    throw new Error("本地服务尚未启动");
  }

  async function ensureWindow(): Promise<BrowserWindow> {
    await waitForPort();
    if (win && !win.isDestroyed()) return win;
    win = new BrowserWindow({
      width: PANEL_WIDTH,
      height: DEFAULT_HEIGHT,
      show: false,
      frame: false,
      transparent: true,
      backgroundColor: "#00000000",
      resizable: false,
      movable: false,
      minimizable: false,
      maximizable: false,
      fullscreenable: false,
      skipTaskbar: true,
      alwaysOnTop: true,
      hasShadow: false,
      roundedCorners: false,
      title: "NIO-Dash Plus",
      webPreferences: {
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: true,
        preload: path.join(__dirname, "tray-preload.cjs"),
        backgroundThrottling: true,
      },
    });
    win.setAlwaysOnTop(true, "pop-up-menu");
    win.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
    win.on("blur", () => {
      if (!win || win.isDestroyed()) return;
      if (win.webContents.isDevToolsOpened()) return;
      hide();
    });
    win.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
    win.webContents.on("will-navigate", (event, target) => {
      if (new URL(target).origin !== origin()) event.preventDefault();
    });
    try {
      await win.loadURL(`${origin()}/tray.html`);
    } catch (err) {
      console.error("[tray-panel] 无法加载面板页面", err);
      win.destroy();
      win = null;
      throw err;
    }
    return win;
  }

  function place(bounds: Electron.Rectangle): void {
    if (!win || win.isDestroyed()) return;
    anchor = bounds;
    const display = screen.getDisplayMatching(bounds);
    const area = display.workArea;
    const [width, height] = win.getSize();
    let x = Math.round(bounds.x + bounds.width / 2 - width / 2);
    x = Math.max(area.x + 8, Math.min(x, area.x + area.width - width - 8));
    let y = Math.round(bounds.y + bounds.height + GAP);
    const maxHeight = Math.max(240, area.y + area.height - y - 8);
    if (height > maxHeight) {
      win.setBounds({ x, y, width, height: maxHeight });
    } else {
      win.setBounds({ x, y, width, height });
    }
  }

  const show = async (bounds: Electron.Rectangle) => {
    const panel = await ensureWindow();
    anchor = bounds;
    place(bounds);
    panel.show();
    panel.focus();
    panel.webContents.send("nio:tray:refresh");
  };

  const hide = () => {
    if (win && !win.isDestroyed() && win.isVisible()) {
      lastHiddenAt = Date.now();
      win.hide();
    }
  };

  const toggle = (bounds: Electron.Rectangle) => {
    if (win && !win.isDestroyed() && win.isVisible()) {
      hide();
      return;
    }
    // 点击状态栏图标时窗口可能先因失焦收起；短时间内视为同一次点击，不再重新弹出。
    if (Date.now() - lastHiddenAt < 350) return;
    void show(bounds).catch((err) => console.error("[tray-panel] show failed", err));
  };

  const runJson = async (route: string, init?: RequestInit) => {
    try {
      const res = await fetch(`${origin()}${route}`, init);
      const body = (await res.json().catch(() => ({}))) as { ok?: boolean; error?: string };
      if (!res.ok || body.ok === false) return { ok: false, error: body.error ?? `请求失败 (${res.status})` };
      return { ok: true };
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : "请求失败" };
    }
  };

  const onInvoke = async (event: IpcMainInvokeEvent, action: string, payload?: unknown) => {
    if (!isFromPanel(event)) throw new Error("请从状态栏面板操作");
    if (action === "refresh") {
      const result = await runJson("/api/fetch-now", { method: "POST" });
      win?.webContents.send("nio:tray:refresh");
      return result;
    }
    if (action === "checkin") {
      const result = await runJson("/api/fetch-checkin", { method: "POST", headers: { "X-NIO-Checkin": "submit" } });
      win?.webContents.send("nio:tray:refresh");
      return result;
    }
    if (action === "welfare") {
      const result = await runJson("/api/welfare/refresh", { method: "POST" });
      win?.webContents.send("nio:tray:refresh");
      return result;
    }
    if (action === "select") {
      if (typeof payload !== "string") return { ok: false, error: "车辆参数无效" };
      try {
        await opts.onSelectCar(payload);
        win?.webContents.send("nio:tray:refresh");
        return { ok: true };
      } catch (err) {
        return { ok: false, error: err instanceof Error ? err.message : "切换车辆失败" };
      }
    }
    return { ok: false, error: "未知操作" };
  };

  const onMessage = (event: Electron.IpcMainEvent, action: string, payload?: unknown) => {
    if (!isFromPanel(event)) return;
    if (action === "close") hide();
    else if (action === "open") {
      hide();
      opts.onShowWindow(typeof payload === "string" ? payload : undefined);
    } else if (action === "quit") opts.onQuit();
    else if (action === "resize") {
      if (!win || win.isDestroyed() || typeof payload !== "number" || !Number.isFinite(payload)) return;
      const area = screen.getDisplayMatching(anchor ?? win.getBounds()).workArea;
      const top = win.getBounds().y;
      const maxHeight = Math.max(240, area.y + area.height - top - 8);
      const height = Math.max(220, Math.min(Math.ceil(payload), maxHeight));
      const [width] = win.getSize();
      win.setBounds({ x: win.getBounds().x, y: top, width, height });
    }
  };

  ipcMain.handle("nio:tray", onInvoke);
  ipcMain.on("nio:tray", onMessage);

  return {
    toggle,
    hide,
    isVisible: () => Boolean(win && !win.isDestroyed() && win.isVisible()),
    notify: () => {
      if (win && !win.isDestroyed() && win.isVisible()) win.webContents.send("nio:tray:refresh");
    },
    destroy: () => {
      ipcMain.removeHandler("nio:tray");
      ipcMain.removeListener("nio:tray", onMessage);
      if (win && !win.isDestroyed()) win.destroy();
      win = null;
    },
  };
}
