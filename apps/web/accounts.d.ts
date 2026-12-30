export interface AccountInfo {
  key: string;
  title: string;
  name: string | null;
  brand: "nio" | "onvo" | "firefly";
  result: string;
  expiresAt?: number | null;
  checkedAt?: number | null;
  cars: number;
  ordered?: string[];
  /** 能不能看它的积分和福利；旧版服务器没有这一项 */
  shared?: boolean;
}
export function accountLines(account: AccountInfo, time: (at: number) => string): string[];
