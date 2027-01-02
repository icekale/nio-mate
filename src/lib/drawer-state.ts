export const PATH_DRAWER_KEY = "nio_path_drawer_open";

/** 记住这一栏是展开还是收起 */
export function saveDrawerOpen(key: string, open: boolean): void {
  try { localStorage.setItem(key, String(Number(open))); } catch { /* 下次按默认的显示 */ }
}
