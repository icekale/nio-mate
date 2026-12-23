import { app, BrowserWindow, Menu, Notification, screen, shell } from "electron";
import fs from "node:fs";
import path from "node:path";
import { installAccount } from "./nio-account.js";
import { activeSession } from "../scripts/nio-session.js";
import { getDataDir } from "../scripts/paths.js";
import { isFetchRunning, waitForFetches } from "../scripts/fetch-server.js";
import { isStockWatchRunning } from "../scripts/fetch-log.js";
import { setTimeout as delay } from "node:timers/promises";
import { currentCheckin } from "../scripts/fetch-checkin.js";
import { currentWelfare } from "../scripts/fetch-welfare.js";
import { startAppServer } from "../scripts/app-server.js";
import { setStockWatchAlertHandler } from "../scripts/stock-watch.js";
import { setVehicleAlertHandler } from "../scripts/vehicle-alerts.js";
import { clampWindowBounds, parseWindowBounds, type WindowBounds, type WindowPlacement } from "../src/lib/window-state.js";
import { createTrayController, type TrayController } from "./tray.js";
import { createTrayPanelController, type TrayPanelController } from "./tray-panel.js";

/** macOS 26 + Electron 35 上 GPU 进程易崩溃（exit_code=15），禁用硬件加速 */
if (process.env.NIO_DISABLE_GPU !== "0") {
  app.disableHardwareAcceleration();
  for (const sw of [
    "disable-gpu",
    "disable-gpu-compositing",
    "disable-accelerated-2d-canvas",
    "disable-accelerated-video-decode",
  ]) {
    app.commandLine.appendSwitch(sw);
  }
}

let mainWindow: BrowserWindow | null = null;
let serverHandle: Awaited<ReturnType<typeof startAppServer>> | null = null;
let trayController: TrayController | null = null;
let trayPanelController: TrayPanelController | null = null;
let isQuitting = false;
let serverPort = 0;
let account: ReturnType<typeof installAccount> | undefined;
let userEnvFile = "";
let trayHiddenNotified = false;

function notifyHiddenToTray(): void {
  if (trayHiddenNotified) return;
  trayHiddenNotified = true;
  if (!Notification.isSupported()) return;
  const notification = new Notification({
    title: "NIO Mate",
    body: "窗口已隐藏，应用仍在菜单栏运行。点击菜单栏图标可重新打开。",
  });
  notification.show();
}

const LEGACY_USER_DATA_FILES = [
  "config.env",
  "nio-session.enc",
  "session.key",
  "login-device.json",
  "window-state.json",
  "data",
  "profiles",
];

/** 从旧版 NIO-Dash Plus 的用户目录一次性复制配置、会话与历史数据 */
function migrateLegacyUserData(userData: string): void {
  if (process.env.NIO_SKIP_LEGACY_MIGRATION === "1") return;
  try {
    const legacy = path.join(path.dirname(userData), "nio-dash-plus");
    if (path.resolve(legacy) === path.resolve(userData)) return;
    if (!fs.existsSync(legacy) || fs.existsSync(path.join(userData, "config.env"))) return;
    fs.mkdirSync(userData, { recursive: true });
    for (const name of LEGACY_USER_DATA_FILES) {
      const from = path.join(legacy, name);
      const to = path.join(userData, name);
      if (!fs.existsSync(from) || fs.existsSync(to)) continue;
      fs.cpSync(from, to, { recursive: true });
    }
  } catch (err) {
    console.warn("[legacy-migration] 复制旧数据失败", err instanceof Error ? err.message : err);
  }
}

function getUserPaths() {
  const userData = app.getPath("userData");
  migrateLegacyUserData(userData);
  return {
    userData,
    dataDir: path.join(userData, "data"),
    envFile: path.join(userData, "config.env"),
  };
}

let windowStateTimer: ReturnType<typeof setTimeout> | null = null;

function windowStateFile(): string {
  return path.join(app.getPath("userData"), "window-state.json");
}

function readWindowState(): WindowBounds | null {
  try {
    return parseWindowBounds(JSON.parse(fs.readFileSync(windowStateFile(), "utf8")));
  } catch {
    return null;
  }
}

/** 按当前显示器工作区校验上次保存的窗口位置，确保不会打开在屏幕外 */
function initialWindowPlacement(): WindowPlacement {
  const saved = readWindowState();
  const areas = screen.getAllDisplays().map((display) => display.workArea);
  return clampWindowBounds(saved, areas);
}

function saveWindowState(win: BrowserWindow): void {
  if (win.isDestroyed() || win.isMinimized()) return;
  try {
    const bounds = win.getNormalBounds();
    if (bounds.width <= 0 || bounds.height <= 0) return;
    const file = windowStateFile();
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, JSON.stringify(bounds), "utf8");
  } catch (err) {
    console.warn("[window-state] 保存窗口位置失败", err instanceof Error ? err.message : err);
  }
}

function scheduleWindowStateSave(win: BrowserWindow): void {
  if (windowStateTimer) clearTimeout(windowStateTimer);
  windowStateTimer = setTimeout(() => {
    windowStateTimer = null;
    saveWindowState(win);
  }, 500);
}

function sanitizeConfigPlaceholders(envFile: string): void {
  if (!fs.existsSync(envFile)) return;
  const content = fs.readFileSync(envFile, "utf8");
  const next = content
    .replace(/NIO_VEHICLE_ACCESS_TOKEN=你的BearerToken/g, "NIO_VEHICLE_ACCESS_TOKEN=")
    .replace(/NIO_CHANGE_ACCESS_TOKEN=你的BearerToken/g, "NIO_CHANGE_ACCESS_TOKEN=")
    .replace(/NIO_CHANGE_COOKIE=tgw_l7_route=你的cookie/g, "NIO_CHANGE_COOKIE=");
  if (next !== content) {
    fs.writeFileSync(envFile, next, "utf8");
  }
}

function ensureConfigFile(envFile: string): boolean {
  if (fs.existsSync(envFile)) return false;

  const candidates = [
    path.join(process.resourcesPath, "config.env.example"),
    path.join(app.getAppPath(), "deploy", ".env.example"),
    path.join(app.getAppPath(), "config.env.example"),
  ];

  for (const src of candidates) {
    if (fs.existsSync(src)) {
      fs.mkdirSync(path.dirname(envFile), { recursive: true });
      fs.copyFileSync(src, envFile);
      return true;
    }
  }

  fs.mkdirSync(path.dirname(envFile), { recursive: true });
  fs.writeFileSync(
    envFile,
    [
      "# 蔚来看板 Mac 版配置",
      "NIO_VEHICLE_API_URL=",
      "NIO_VEHICLE_POLL_DRIVING_SEC=900",
      "NIO_VEHICLE_POLL_DAY_SEC=1800",
      "NIO_VEHICLE_POLL_NIGHT_SEC=3600",
      "NIO_CHANGE_POLL_INTERVAL=86400",
      "NIO_CHECKIN_AUTO=1",
      "NIO_CHECKIN_RANDOM=0",
      "NIO_RADIO_CHECKIN_AUTO=0",
      "NIO_WELFARE_AUTO_COMPENSATE=0",
      "NIO_WELFARE_AUTO_CLAIM=0",
      "NIO_WELFARE_AUTO_CLAIM_CENTER=0",
      "NIO_WELFARE_AUTO_BROWSE=0",
      "NIO_MYSTERY_BOX_AUTO_OPEN=0",
      "NIO_LANDING_BOX_AUTO_OPEN=0",
      "NIO_GROUP_BOX_AUTO_RECEIVE=0",
      "NIO_ACTIVITY_AUTO_CHECKIN=0",
      "NIO_TRAY_DISPLAY=soc,range",
      "NIO_VEHICLE_ACCESS_TOKEN=",
      "NIO_CHANGE_ACCESS_TOKEN=",
      "",
    ].join("\n"),
    "utf8",
  );
  return true;
}

function resolveStaticDir(): string {
  const candidates = [
    path.join(app.getAppPath(), "dist"),
    path.join(process.resourcesPath, "dist"),
    path.join(__dirname, "../dist"),
  ];
  for (const dir of candidates) {
    if (fs.existsSync(path.join(dir, "index.html"))) return dir;
  }
  throw new Error("找不到前端 dist 目录，请先运行 npm run build");
}

function showMainWindow(page?: string): void {
  const navigate = () => {
    if (page && mainWindow && !mainWindow.isDestroyed()) {
      mainWindow.webContents.send("nio:command", page);
    }
  };
  if (mainWindow) {
    if (mainWindow.isMinimized()) mainWindow.restore();
    mainWindow.show();
    mainWindow.focus();
    navigate();
    return;
  }
  if (serverPort) {
    void createWindow(serverPort, false).then(navigate);
  }
}

async function triggerRefreshAll(): Promise<void> {
  if (!serverPort) return;
  const res = await fetch(`http://127.0.0.1:${serverPort}/api/fetch-now`, { method: "POST" });
  if (!res.ok) {
    const body = (await res.json().catch(() => ({}))) as { error?: string };
    throw new Error(body.error ?? `刷新失败 (${res.status})`);
  }
}

function setupTray(): void {
  trayController?.destroy();
  if (process.platform === "darwin") {
    trayPanelController?.destroy();
    trayPanelController = createTrayPanelController({
      port: () => serverPort,
      onShowWindow: page => showMainWindow(page),
      onQuit: () => {
        isQuitting = true;
        app.quit();
      },
      onSelectCar: async id => {
        await account?.select(id);
      },
    });
  }
  trayController = createTrayController({
    envFile: userEnvFile,
    onRefresh: triggerRefreshAll,
    onShowWindow: showMainWindow,
    onQuit: () => {
      isQuitting = true;
      app.quit();
    },
    onTogglePanel: bounds => trayPanelController?.toggle(bounds),
    isPanelVisible: () => trayPanelController?.isVisible() ?? false,
    onHidePanel: () => trayPanelController?.hide(),
  });
}

function installMenu() {
  const send = (command: string) => {
    showMainWindow();
    mainWindow?.webContents.send("nio:command", command);
  };
  const pages = ["home", "details", "trips", "trends", "orders", "checkin", "tasks"];
  const labels = ["车辆概览", "车辆详情", "行程地图", "历史趋势", "服务订单", "积分签到", "自动任务"];
  Menu.setApplicationMenu(Menu.buildFromTemplate([
    { label: app.name, submenu: [
      { role: "about" }, { type: "separator" },
      { label: "设置…", accelerator: "CmdOrCtrl+,", click: () => send("sync") },
      { label: "登录时打开", type: "checkbox", checked: app.getLoginItemSettings().openAtLogin,
        click: item => app.setLoginItemSettings({ openAtLogin: item.checked }) },
      { type: "separator" }, { role: "services" }, { type: "separator" },
      { role: "hide" }, { role: "hideOthers" }, { role: "unhide" }, { type: "separator" }, { role: "quit" },
    ] },
    { role: "fileMenu" }, { role: "editMenu" },
    { label: "显示", submenu: [
      { label: "切换边栏", accelerator: "CmdOrCtrl+Alt+S", click: () => send("sidebar") },
      { label: "刷新", accelerator: "CmdOrCtrl+R", click: () => send("refresh") },
      { type: "separator" },
      ...pages.map((page, index) => ({ label: labels[index], accelerator: "CmdOrCtrl+" + (index + 1), click: () => send(page) })),
      { type: "separator" }, { role: "resetZoom" }, { role: "zoomIn" }, { role: "zoomOut" }, { role: "togglefullscreen" },
    ] },
    { role: "windowMenu" },
  ]));
}

async function createWindow(port: number, firstRun: boolean): Promise<void> {
  const placement = initialWindowPlacement();
  mainWindow = new BrowserWindow({
    width: placement.width,
    height: placement.height,
    ...(placement.x !== undefined && placement.y !== undefined ? { x: placement.x, y: placement.y } : {}),
    show: false,
    ...(process.platform === "darwin" ? {
      titleBarStyle: "hiddenInset" as const,
      trafficLightPosition: { x: 18, y: 19 },
      vibrancy: "sidebar" as const,
      visualEffectState: "followWindow" as const,
      backgroundColor: "#00000000",
    } : {}),
    minWidth: 960,
    minHeight: 640,
    title: "NIO Mate",
    webPreferences: {
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      preload: path.join(__dirname, "preload.cjs"),
      backgroundThrottling: true,
    },
  });

  const url = new URL(`http://127.0.0.1:${port}/`);
  if (firstRun) url.searchParams.set("setup", "1");
  mainWindow.webContents.on("will-navigate", (event, target) => {
    if (new URL(target).origin !== url.origin) event.preventDefault();
  });
  mainWindow.once("ready-to-show", () => mainWindow?.show());
  await mainWindow.loadURL(url.toString());

  mainWindow.webContents.on("console-message", (_event, level, message, line, sourceId) => {
    console.log(`[renderer:${level}] ${message} (${sourceId}:${line})`);
  });
  mainWindow.webContents.on("did-fail-load", (_event, code, desc, failedUrl) => {
    console.error(`[did-fail-load] ${code} ${desc} ${failedUrl}`);
  });
  mainWindow.webContents.on("render-process-gone", (_event, details) => {
    console.error("[render-process-gone]", details);
    const port = serverPort;
    if (isQuitting || !port) return;
    const deadWindow = mainWindow;
    mainWindow = null;
    if (deadWindow && !deadWindow.isDestroyed()) {
      deadWindow.destroy();
    }
    setTimeout(() => {
      if (isQuitting || !port) return;
      void createWindow(port, false).catch((err) => {
        console.error("[window] recreate after renderer crash failed", err);
      });
    }, 400);
  });

  mainWindow.webContents.setWindowOpenHandler(({ url: target }) => {
    void shell.openExternal(target);
    return { action: "deny" };
  });

  if (!app.isPackaged && process.env.NIO_DEVTOOLS === "1") {
    mainWindow.webContents.openDevTools({ mode: "detach" });
  }

  mainWindow.on("resize", () => { if (mainWindow) scheduleWindowStateSave(mainWindow); });
  mainWindow.on("move", () => { if (mainWindow) scheduleWindowStateSave(mainWindow); });

  mainWindow.on("close", (event) => {
    if (windowStateTimer) {
      clearTimeout(windowStateTimer);
      windowStateTimer = null;
    }
    if (mainWindow) saveWindowState(mainWindow);
    if (!isQuitting) {
      event.preventDefault();
      mainWindow?.hide();
      notifyHiddenToTray();
    }
  });

  mainWindow.on("closed", () => {
    if (windowStateTimer) {
      clearTimeout(windowStateTimer);
      windowStateTimer = null;
    }
    mainWindow = null;
  });
}

async function boot(): Promise<void> {
  process.env.NIO_APP_MODE = "electron";
  process.env.NIO_PROJECT_ROOT = app.getAppPath();

  const { userData, dataDir, envFile } = getUserPaths();
  process.env.NIO_USER_DATA = userData;
  userEnvFile = envFile;
  process.env.NIO_DATA_DIR = dataDir;
  process.env.NIO_ENV_FILE = envFile;

  const firstRun = ensureConfigFile(envFile);
  sanitizeConfigPlaceholders(envFile);
  fs.mkdirSync(dataDir, { recursive: true });
  const staticDir = resolveStaticDir();

  account = installAccount({
    userData,
    owner: () => mainWindow,
    origin: () => `http://127.0.0.1:${serverPort}`,
    beforeSwitch: async () => {
      while (isFetchRunning().all || currentCheckin() || currentWelfare() || isStockWatchRunning() || serverHandle?.isWriting()) {
        await Promise.allSettled([waitForFetches(), currentCheckin(), currentWelfare(), (isStockWatchRunning() || serverHandle?.isWriting()) && delay(100)]);
      }
    },
    onChanged: selectionChanged => {
      fs.mkdirSync(getDataDir(), { recursive: true });
      trayController?.update();
      trayPanelController?.notify();
      if (activeSession()) {
        serverHandle?.rescheduleVehicle(true);
        serverHandle?.rescheduleCheckin();
        serverHandle?.rescheduleWelfare();
        serverHandle?.armChangeSchedule();
      }
      if (selectionChanged) mainWindow?.webContents.send("nio:command", "selection", selectionChanged);
      else mainWindow?.webContents.send("nio:data-updated");
    },
  });
  setupTray();

  setStockWatchAlertHandler((items) => {
    if (!Notification.isSupported()) return;
    for (const item of items) {
      const notification = new Notification({
        title: item.name + (item.status === "in_stock" ? " 有货" : " 库存更新"),
        body: item.status !== "in_stock" ? item.label : item.goodsName ? `${item.goodsName} 现在有货了` : "监控的商品现在有货了",
      });
      notification.on("click", () => {
        if (item.url) void shell.openExternal(item.url);
        showMainWindow();
      });
      notification.show();
    }
  });

  setVehicleAlertHandler((alerts) => {
    if (!Notification.isSupported()) return;
    for (const alert of alerts) {
      const notification = new Notification({ title: alert.title, body: alert.body });
      notification.on("click", () => showMainWindow());
      notification.show();
    }
  });

  serverHandle = await startAppServer({
    host: "127.0.0.1",
    port: 17659,
    staticDir,
    dataDir,
    envFile,
    enableScheduler: true,
    deferInitialTick: true,
    onDataUpdated: () => {
      trayController?.update();
      trayPanelController?.notify();
      mainWindow?.webContents.send("nio:data-updated");
    },
  });

  serverPort = serverHandle.port;
  account.start();
  serverHandle.rescheduleVehicle(true);
  serverHandle.armChangeSchedule();

  console.log(`蔚来看板 · http://127.0.0.1:${serverHandle.port}`);
  console.log(`配置: ${envFile}`);
  console.log(`数据: ${dataDir}`);

  if (process.platform === "darwin") installMenu();
  await createWindow(serverHandle.port, firstRun);
}

const gotSingleInstanceLock = app.requestSingleInstanceLock();
if (!gotSingleInstanceLock) {
  app.quit();
} else {
  app.on("second-instance", () => {
    showMainWindow();
  });

  app.whenReady().then(() => {
    void boot().catch((err) => {
      console.error(err);
      app.quit();
    });
  });
}

app.on("window-all-closed", () => {
  // 保留托盘常驻，关闭窗口不退出
});

app.on("activate", () => {
  showMainWindow();
});

app.on("before-quit", () => {
  isQuitting = true;
  if (windowStateTimer) {
    clearTimeout(windowStateTimer);
    windowStateTimer = null;
  }
  if (mainWindow) saveWindowState(mainWindow);
  trayController?.destroy();
  trayPanelController?.destroy();
  account?.stop();
  void serverHandle?.close();
});
