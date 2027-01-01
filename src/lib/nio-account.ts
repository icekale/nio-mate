import type { Access } from "../../apps/web/access.js";
import type { AccountInfo } from "../../apps/web/accounts.js";
import type { Brand } from "../../apps/web/nav.js";
import type { Companion } from "./companions";
import type { RadioShown } from "./radio";
export interface NioCar {
  id: string;
  /** 请求里用它写明是哪辆车 */
  key?: string;
  name: string;
  model?: string;
  /** 蔚来返回的实车图，由本机服务提供 */
  image?: string;
  /** 不再自动读取：车主暂停了，或登录已失效 */
  paused?: boolean;
  /** 登录已失效，只能查看以前的记录 */
  expired?: boolean;
  /** 主人解除了绑定，这时 expired 也是 true */
  unbound?: boolean;
  /** 由哪个账号读取；连接的服务器版本较旧时没有 */
  account?: string | null;
}

export interface AccountStatus {
  loggedIn: boolean;
  /** 正在看的车，账号已解除绑定 */
  unbound?: boolean;
  expiresAt: number | null;
  lastRenewedAt: number | null;
  message: string;
  cars: NioCar[];
  /** 连接的服务器版本较旧时没有 */
  companions?: Companion[];
  vehicleId: string | null;
  vehicleError: string;
  brand?: Brand;
  /** 每个登录着的账号；连接的服务器版本较旧时是空的 */
  accounts?: AccountInfo[];
  /** 有没有蔚来账号：签到、福利和库存提醒跟着它 */
  nio?: boolean;
  /** 连接着服务器时，这台 Mac 在服务器上的权限；连接的服务器版本较旧时没有 */
  access?: Access | null;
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
  brand?: Brand;
  /** 要重新登录的账号；手机号属于别的账号时不保存。不写就是添加账号 */
  account?: string;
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
  /** 不指定账号时，是当前车辆所属的账号 */
  refresh(account?: string): Promise<AccountStatus>;
  vehicles(): Promise<AccountStatus>;
  select(id: string): Promise<AccountStatus>;
  /** 解除绑定，记录照常查看；forget 是从列表移除，记录不再显示 */
  logout(account?: string, forget?: boolean): Promise<AccountStatus>;
  /** 名字留空就显示品牌 */
  rename(account: string, name: string): Promise<AccountStatus>;
  /** 原生登录：发送短信验证码 */
  sendLoginCode(input: { brand?: Brand; mobile: string; countryCode?: string; captcha?: NioCaptcha }): Promise<NioCodeResult>;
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
