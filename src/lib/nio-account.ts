import type { Brand } from "../../apps/web/nav.js";
import type { RadioShown } from "./radio";
export interface NioCar {
  id: string;
  name: string;
  model?: string;
  /** 蔚来返回的实车图，由本机服务提供 */
  image?: string;
  /** 车主暂停了这辆车的自动读取 */
  paused?: boolean;
}

export interface AccountStatus {
  loggedIn: boolean;
  expiresAt: number | null;
  lastRenewedAt: number | null;
  message: string;
  cars: NioCar[];
  vehicleId: string | null;
  vehicleError: string;
  brand?: Brand;
}

export interface NioCaptcha {
  id: string;
  ticket: string;
  type?: string;
}

export interface NioCodeResult {
  ok: boolean;
  requireCaptcha: boolean;
  captchaId?: string;
  message: string;
}

export type NioLoginMode = "sms" | "password";

export interface NioNativeLoginInput {
  mode: NioLoginMode;
  mobile: string;
  countryCode?: string;
  code?: string;
  password?: string;
  captcha?: NioCaptcha;
}

export interface AccountBridge {
  onCommand(callback: (command: string, selection?: AccountStatus) => void): () => void;
  onDataUpdated(callback: () => void): () => void;
  status(): Promise<AccountStatus>;
  login(): Promise<AccountStatus>;
  refresh(): Promise<AccountStatus>;
  vehicles(): Promise<AccountStatus>;
  select(id: string): Promise<AccountStatus>;
  logout(): Promise<AccountStatus>;
  /** 原生登录：发送短信验证码 */
  sendLoginCode(input: { mobile: string; countryCode?: string; captcha?: NioCaptcha }): Promise<NioCodeResult>;
  /** 原生登录：验证码或密码登录 */
  nativeLogin(input: NioNativeLoginInput): Promise<AccountStatus>;
  /** NIO Radio 显示在哪里；带参数时先改再返回 */
  radioShown(place?: keyof RadioShown, on?: boolean): Promise<RadioShown>;
}

declare global {
  interface Window {
    nioAccount?: AccountBridge;
  }
}
