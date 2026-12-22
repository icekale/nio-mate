import { contextBridge, ipcRenderer } from "electron";
import type { AccountBridge } from "../src/lib/nio-account.js";

const bridge: AccountBridge = {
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
};
contextBridge.exposeInMainWorld("nioAccount", bridge);
