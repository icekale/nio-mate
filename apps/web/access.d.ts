export type Level = "status" | "all" | "operate" | "admin";
export interface Access {
  level: Level;
  /** 访客的名字；用管理员的密码登录时没有 */
  name?: string | null;
  /** 设置了访问密码，可以添加访客 */
  protected: boolean;
}
export const levels: Level[];
export function readLevel(): Level;
export function reaches(level: Level, need: Level): boolean;
export function may(need: Level): boolean;
export function keepLevel(level?: Level): void;
