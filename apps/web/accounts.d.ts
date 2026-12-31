export interface AccountInfo {
  key: string;
  title: string;
  name: string | null;
  brand: "nio" | "onvo" | "firefly";
  result: string;
  /** 主人解除了绑定：不再读取，记录照常查看。旧版服务器没有 */
  unbound?: boolean;
  /** 它的车在另一个账号里也有 */
  overlaps?: boolean;
  expiresAt?: number | null;
  checkedAt?: number | null;
  cars: number;
  ordered?: string[];
  /** 有没有福利任务；旧版服务器没有这一项，只有蔚来账号有 */
  tasks?: boolean;
  /** 能不能看它的积分和福利；旧版服务器没有这一项 */
  shared?: boolean;
}
export function taskAccounts(accounts: AccountInfo[]): AccountInfo[];
/** 解除绑定和从列表移除之前要问的话 */
export function leaveQuestion(account: AccountInfo): string;
export function accountLines(account: AccountInfo, time: (at: number) => string): string[];
