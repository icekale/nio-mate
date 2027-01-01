/* 网页顶栏和 Mac 边栏共用的导航。每组的第一个页面是点开分组时的默认页。 */
import { reaches } from './access.js';

export const pageLabels = {
  home: '车辆概览', companion: '老伙伴', dispatch: '车辆调度', details: '车辆详情', updates: '软件更新',
  drives: '行程记录', trips: '行程地图', timeline: '记录时间线', places: '地点与足迹', geofences: '地理围栏', journeys: '旅途',
  stations: '加电地图', orders: '服务订单', swaps: '换电档案', energy: '能源', battery: '电池与续航',
  stats: '统计总览', trends: '历史趋势', achievements: '成就与海报',
  checkin: '积分签到', tasks: '自动任务', stock: '库存提醒',
  sync: '同步与设置', settings: '车辆与电池', account: '我的账号', app: '应用更新',
};

export const navGroups = [
  { id: 'overview', label: '概览', pages: ['home', 'companion', 'dispatch', 'details', 'updates'] },
  { id: 'trips', label: '行程', pages: ['drives', 'trips', 'timeline', 'places', 'geofences', 'journeys'] },
  { id: 'energy', label: '补能', pages: ['orders', 'stations', 'swaps', 'energy', 'battery'] },
  { id: 'stats', label: '统计', pages: ['stats', 'trends', 'achievements'] },
  { id: 'rewards', label: '福利', pages: ['checkin', 'tasks', 'stock'] },
  { id: 'settings', label: '设置', pages: ['sync', 'settings', 'account', 'app'] },
];

/* 由 modules/ 提供的页面，其余是 React 页面 */
export const modulePages = ['updates', 'drives', 'geofences', 'energy', 'settings'];

export const groupOf = page => navGroups.find(group => group.pages.includes(page));

/* 已经并入别的页面的，旧链接仍能打开 */
const moved = { states: 'timeline', visitors: 'account' };
export function pageFromHash(hash) {
  const id = hash.replace(/^#/, '');
  const page = Object.hasOwn(moved, id) ? moved[id] : id;
  return Object.hasOwn(pageLabels, page) ? page : 'home';
}

/* 登录账号的品牌；读不到或不认识时按蔚来处理。 */
export const brandOf = value => (value === 'onvo' || value === 'firefly' ? value : 'nio');

/* 每个页面至少要哪一级权限，没有列出的看车况就能打开。与服务器的规则对应，见 crates/nio-api/src/access.rs。 */
const needs = {
  dispatch: 'all', drives: 'all', trips: 'all', timeline: 'all', places: 'all', geofences: 'all', journeys: 'all',
  orders: 'all', stations: 'all', swaps: 'all', energy: 'all', battery: 'all', stats: 'all', trends: 'all', achievements: 'all',
  settings: 'operate', stock: 'admin', app: 'admin',
};
/* 没有蔚来账号，或账号没有分享给这位访客时，没有积分签到和库存提醒；福利任务乐道账号也有 */
const rewardPages = new Set(['checkin', 'stock']);
/* 看现在的情况或要去问蔚来的页面，老伙伴没有 */
const presentPages = new Set(['home', 'dispatch', 'details', 'stations', 'checkin', 'tasks', 'sync', 'account']);

/**
 * seen 是这台设备看到的：rewards 有没有蔚来账号，tasks 有没有能读福利任务的账号，level 权限级别，
 * desktop 是不是 Mac 应用：连接着服务器时，更新仍是它自己的事；companion 正在看老伙伴，只有以前的记录。
 */
export function pageAllowed(page, { rewards = true, tasks = rewards, level = 'admin', desktop = false, companion = false } = {}) {
  if (companion) return !presentPages.has(page) && reaches('all', needs[page] ?? 'status');
  if (page === 'companion') return false;
  if (desktop && page === 'app') return true;
  if (page === 'tasks' && !tasks) return false;
  return reaches(level, needs[page] ?? 'status') && (rewards || !rewardPages.has(page));
}
export function navGroupsFor(seen) {
  return navGroups
    .map(group => ({ ...group, pages: group.pages.filter(page => pageAllowed(page, seen)) }))
    .filter(group => group.pages.length > 0);
}
/* 「设置」最后的「反馈问题」：打开主页的反馈页，不用登录。带上安装方式和版本号，那边先填好 */
export const feedbackUrl = (app, version) => 'https://niomate.net/feedback.html?' + new URLSearchParams({ app, version });

/* 访客的设置页只有外观 */
export const labelOf = (page, level = 'admin') => page === 'sync' && level !== 'admin' ? '外观' : pageLabels[page];
