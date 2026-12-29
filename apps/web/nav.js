/* 网页顶栏和 Mac 边栏共用的导航。每组的第一个页面是点开分组时的默认页。 */

export const pageLabels = {
  home: '车辆概览', dispatch: '车辆调度', details: '车辆详情', updates: '软件更新',
  drives: '行程记录', trips: '行程地图', timeline: '记录时间线', places: '地点与足迹', geofences: '地理围栏', journeys: '旅途',
  orders: '服务订单', swaps: '换电档案', energy: '能源', battery: '电池与续航',
  stats: '统计总览', trends: '历史趋势', achievements: '成就与海报',
  checkin: '积分签到', tasks: '自动任务', stock: '库存提醒',
  sync: '同步与设置', settings: '车辆与电池', account: '蔚来账号', app: '应用更新',
};

export const navGroups = [
  { id: 'overview', label: '概览', pages: ['home', 'dispatch', 'details', 'updates'] },
  { id: 'trips', label: '行程', pages: ['drives', 'trips', 'timeline', 'places', 'geofences', 'journeys'] },
  { id: 'energy', label: '补能', pages: ['orders', 'swaps', 'energy', 'battery'] },
  { id: 'stats', label: '统计', pages: ['stats', 'trends', 'achievements'] },
  { id: 'rewards', label: '福利', pages: ['checkin', 'tasks', 'stock'] },
  { id: 'settings', label: '设置', pages: ['sync', 'settings', 'account', 'app'] },
];

/* 由 modules/ 提供的页面，其余是 React 页面 */
export const modulePages = ['updates', 'drives', 'geofences', 'energy', 'settings'];

export const groupOf = page => navGroups.find(group => group.pages.includes(page));

/* 网页地址里的页面。「车辆状态」已并入记录时间线；账号在网页版是弹窗，没有单独页面。 */
export function pageFromHash(hash) {
  const id = hash.replace(/^#/, '');
  const page = id === 'states' ? 'timeline' : id;
  return Object.hasOwn(pageLabels, page) && page !== 'account' ? page : 'home';
}

/* 登录账号的品牌；读不到或不认识时按蔚来处理。 */
export const brandOf = value => (value === 'onvo' || value === 'firefly' ? value : 'nio');

/* 乐道和萤火虫账号没有积分签到、福利任务、库存提醒和 NIO Radio。 */
const nioOnly = new Set(['checkin', 'tasks', 'stock']);
export function navGroupsFor(brand) {
  if (brandOf(brand) === 'nio') return navGroups;
  return navGroups
    .map(group => ({ ...group, pages: group.pages.filter(page => !nioOnly.has(page)) }))
    .filter(group => group.pages.length > 0);
}
export function pageAllowed(page, brand) {
  return brandOf(brand) === 'nio' || !nioOnly.has(page);
}
