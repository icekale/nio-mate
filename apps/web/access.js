/* 这台设备登录的身份能做到哪一级。没有权限的内容在页面上只是不显示，真正的检查在服务器。
   标了 needs-all、needs-operate、needs-admin 的元素由 tokens.css 隐藏。
   级别记在这台设备上，内嵌页面不用再问一次；外壳每次读到会话都会更新它。 */
export const levels = ['status', 'all', 'operate', 'admin'];
const KEY = 'nio-access';

/** 登录的身份本来的级别，不管正在看哪辆车 */
export function ownLevel() {
  try {
    const saved = localStorage.getItem(KEY);
    return levels.includes(saved) ? saved : 'admin';
  } catch { return 'admin'; }
}

/* 正在看老伙伴（已经不在账号里的车）时，是它最后一条记录的时间。这时只能看，页面上的「今天」也停在那一天。
   内嵌页面从地址里的 until 得知，Mac 应用的主窗口用 lookBack 切换。 */
let until = typeof location === 'undefined' ? 0 : Number(new URLSearchParams(location.search).get('until')) || 0;
export const lookingBack = () => until > 0;
export const clock = () => until || Date.now();
export function lookBack(at) {
  until = at || 0;
  show();
}

export function readLevel() {
  const level = ownLevel();
  return lookingBack() && reaches(level, 'all') ? 'all' : level;
}

export const reaches = (level, need) => levels.indexOf(level) >= levels.indexOf(need);
export const may = need => reaches(readLevel(), need);

/** 旧版服务器不返回权限，那里只有管理员 */
export function keepLevel(level = 'admin') {
  try { if (ownLevel() !== level) localStorage.setItem(KEY, level); } catch { /* 服务器仍会拒绝 */ }
  document.documentElement.dataset.access = lookingBack() && reaches(level, 'all') ? 'all' : level;
}

function show() { if (typeof document !== 'undefined') document.documentElement.dataset.access = readLevel(); }
if (typeof document !== 'undefined') {
  show();
  window.addEventListener('storage', event => { if (event.key === KEY || event.key === null) show(); });
}
