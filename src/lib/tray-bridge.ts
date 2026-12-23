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
}

declare global {
  interface Window {
    nioTray?: TrayBridge;
  }
}

export type { TrayDashboard };
