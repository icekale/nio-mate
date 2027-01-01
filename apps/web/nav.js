/* 网页顶栏和 Mac 边栏共用的导航。每组的第一个页面是点开分组时的默认页。 */
import { english, t } from './i18n.js';
import { reaches } from './access.js';

export const pageLabels = {
  home: t`车辆概览`, companion: t`老伙伴`, dispatch: t`车辆调度`, updates: t`软件更新`,
  drives: t`行程记录`, trips: t`行程地图`, timeline: t`记录时间线`, places: t`地点与足迹`, geofences: t`地理围栏`, journeys: t`旅途`, camping: t`露营记录`,
  stations: t`加电地图`, orders: t`服务订单`, swaps: t`换电档案`, energy: t`能源`, battery: t`电池与续航`,
  stats: t`统计总览`, trends: t`历史趋势`, achievements: t`成就与海报`,
  checkin: t`积分签到`, tasks: t`自动任务`, stock: t`库存提醒`,
  sync: t`同步与设置`, settings: t`车辆与电池`, account: t`我的账号`, app: t`应用更新`,
};

export const navGroups = [
  { id: 'overview', label: t`概览`, pages: ['home', 'companion', 'dispatch', 'updates'] },
  { id: 'trips', label: t`行程`, pages: ['drives', 'trips', 'timeline', 'places', 'geofences', 'journeys', 'camping'] },
  { id: 'energy', label: t`补能‖导航`, pages: ['orders', 'stations', 'swaps', 'energy', 'battery'] },
  { id: 'stats', label: t`统计`, pages: ['stats', 'trends', 'achievements'] },
  { id: 'rewards', label: t`福利`, pages: ['checkin', 'tasks', 'stock'] },
  { id: 'settings', label: t`设置`, pages: ['sync', 'settings', 'account', 'app'] },
];

/* 由 modules/ 提供的页面，其余是 React 页面 */
export const modulePages = ['updates', 'drives', 'geofences', 'energy', 'settings'];

export const groupOf = page => navGroups.find(group => group.pages.includes(page));

/* 已经并入别的页面的，旧链接仍能打开 */
const moved = { states: 'timeline', visitors: 'account', details: 'home' };
export function pageFromHash(hash) {
  const id = hash.replace(/^#/, '').split('/')[0];
  const page = Object.hasOwn(moved, id) ? moved[id] : id;
  return Object.hasOwn(pageLabels, page) ? page : 'home';
}

/* 「同步与设置」里的每一项有自己的地址，例如 #sync/alerts；没有写是哪一项时是空的 */
export const partFromHash = hash => (pageFromHash(hash) === 'sync' && hash.split('/')[1]) || '';

/* 登录账号的品牌；读不到或不认识时按蔚来处理。 */
export const brandOf = value => (value === 'onvo' || value === 'firefly' ? value : 'nio');

/* 每个页面至少要哪一级权限，没有列出的看车况就能打开。与服务器的规则对应，见 crates/nio-api/src/access.rs。 */
const needs = {
  dispatch: 'all', drives: 'all', trips: 'all', timeline: 'all', places: 'all', geofences: 'all', journeys: 'all', camping: 'all',
  orders: 'all', stations: 'all', swaps: 'all', energy: 'all', battery: 'all', stats: 'all', trends: 'all', achievements: 'all',
  settings: 'operate', stock: 'admin', app: 'admin',
};
/* 没有蔚来账号，或账号没有分享给这位访客时，没有积分签到和库存提醒；福利任务乐道账号也有 */
const rewardPages = new Set(['checkin', 'stock']);
/* 选车栏选了「所有车」时，把几辆车合在一起看的页面；其余的仍看上次选的那辆 */
export const everyCarPages = new Set(['stats', 'orders']);
/* 看现在的情况或要去问蔚来的页面，老伙伴没有 */
const presentPages = new Set(['home', 'dispatch', 'stations', 'checkin', 'tasks', 'sync', 'account']);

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
export const feedbackPage = `https://niomate.net/${english ? 'en/' : ''}feedback.html`;
export const feedbackUrl = (app, version) => feedbackPage + '?' + new URLSearchParams({ app, version });

/* 访客的设置页只有外观 */
export const labelOf = (page, level = 'admin') => page === 'sync' && level !== 'admin' ? t`外观` : pageLabels[page];
