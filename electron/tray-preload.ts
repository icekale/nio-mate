import { contextBridge, ipcRenderer } from "electron";
import type { TrayActionResult, TrayBridge } from "../src/lib/tray-bridge.js";

const invoke = (action: string, payload?: unknown) =>
  ipcRenderer.invoke("nio:tray", action, payload) as Promise<TrayActionResult>;

const bridge: TrayBridge = {
  close: () => ipcRenderer.send("nio:tray", "close"),
  open: page => ipcRenderer.send("nio:tray", "open", page),
  refresh: () => invoke("refresh"),
  checkin: () => invoke("checkin"),
  welfare: () => invoke("welfare"),
  selectCar: id => invoke("select", id),
  quit: () => ipcRenderer.send("nio:tray", "quit"),
  resize: height => ipcRenderer.send("nio:tray", "resize", height),
  onRefresh: callback => {
    const listener = () => callback();
    ipcRenderer.on("nio:tray:refresh", listener);
    return () => { ipcRenderer.off("nio:tray:refresh", listener); };
  },
};
contextBridge.exposeInMainWorld("nioTray", bridge);
