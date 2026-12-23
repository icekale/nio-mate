import { contextBridge, ipcRenderer } from "electron";
import type { AccountBridge, AccountStatus } from "../src/lib/nio-account.js";

const bridge: AccountBridge = {
  onCommand: callback => {
    const listener = (_event: Electron.IpcRendererEvent, command: string, selection?: AccountStatus) => callback(command, selection);
    ipcRenderer.on("nio:command", listener);
    return () => { ipcRenderer.off("nio:command", listener); };
  },
  onDataUpdated: callback => {
    const listener = () => callback();
    ipcRenderer.on("nio:data-updated", listener);
    return () => { ipcRenderer.off("nio:data-updated", listener); };
  },
  status: () => ipcRenderer.invoke("nio:account", "status"),
  login: () => ipcRenderer.invoke("nio:account", "login"),
  refresh: () => ipcRenderer.invoke("nio:account", "refresh"),
  vehicles: () => ipcRenderer.invoke("nio:account", "vehicles"),
  select: id => ipcRenderer.invoke("nio:account", "select", id),
  logout: () => ipcRenderer.invoke("nio:account", "logout"),
  sendLoginCode: input => ipcRenderer.invoke("nio:account", "send-code", input),
  nativeLogin: input => ipcRenderer.invoke("nio:account", "native-login", input),
};
contextBridge.exposeInMainWorld("nioAccount", bridge);
