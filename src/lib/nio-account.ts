export interface NioCar {
  id: string;
  name: string;
}

export interface AccountStatus {
  loggedIn: boolean;
  expiresAt: number | null;
  lastRenewedAt: number | null;
  message: string;
  cars: NioCar[];
  vehicleId: string | null;
  vehicleError: string;
}

export interface AccountBridge {
  onDataUpdated(callback: () => void): () => void;
  status(): Promise<AccountStatus>;
  login(): Promise<AccountStatus>;
  refresh(): Promise<AccountStatus>;
  vehicles(): Promise<AccountStatus>;
  select(id: string): Promise<AccountStatus>;
  logout(): Promise<AccountStatus>;
}

declare global {
  interface Window {
    nioAccount?: AccountBridge;
  }
}
