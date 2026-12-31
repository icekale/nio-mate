export type Level = "status" | "all" | "operate" | "admin";
export interface Access {
  level: Level;
  /** 家庭成员的名字；用管理员的密码登录时没有 */
  name?: string | null;
  /** 创建了账户，要登录才能看，可以添加家庭成员 */
  protected: boolean;
  /** 只有主人才有：missing 还没有创建账户，unnamed 由 NIO_WEB_PASSWORD 创建、还没有名字 */
  owner?: "missing" | "unnamed";
}
export const levels: Level[];
export function readLevel(): Level;
/** 登录的身份本来的级别，不管正在看哪辆车 */
export function ownLevel(): Level;
/** 正在看老伙伴 */
export function lookingBack(): boolean;
/** 现在的时间；看老伙伴时是它最后一条记录的时间 */
export function clock(): number;
/** 传 0 回到现在 */
export function lookBack(at: number): void;
export function reaches(level: Level, need: Level): boolean;
export function may(need: Level): boolean;
export function keepLevel(level?: Level): void;
