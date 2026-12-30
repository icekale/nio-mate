/* 这台设备登录的身份能做到哪一级。没有权限的内容在页面上只是不显示，真正的检查在服务器。
   标了 needs-all、needs-operate、needs-admin 的元素由 tokens.css 隐藏。
   级别记在这台设备上，内嵌页面不用再问一次；外壳每次读到会话都会更新它。 */
export const levels = ['status', 'all', 'operate', 'admin'];
const KEY = 'nio-access';

export function readLevel() {
  try {
    const saved = localStorage.getItem(KEY);
    return levels.includes(saved) ? saved : 'admin';
  } catch { return 'admin'; }
}

export const reaches = (level, need) => levels.indexOf(level) >= levels.indexOf(need);
export const may = need => reaches(readLevel(), need);

/** 旧版服务器不返回权限，那里只有管理员 */
export function keepLevel(level = 'admin') {
  document.documentElement.dataset.access = level;
  try { if (readLevel() !== level) localStorage.setItem(KEY, level); } catch { /* 服务器仍会拒绝 */ }
}

if (typeof document !== 'undefined') {
  const show = () => { document.documentElement.dataset.access = readLevel(); };
  show();
  window.addEventListener('storage', event => { if (event.key === KEY || event.key === null) show(); });
}
