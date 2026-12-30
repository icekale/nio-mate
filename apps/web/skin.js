/* 网页、Mac 窗口、菜单栏面板和小组件共用的皮肤，颜色和造型在 skins.css。选择存在这台设备上，
   同一网站的其他页面（外壳、内嵌页面、别的窗口）收到 storage 事件后一起换。 */
export const skins = [
  { id: 'auto', label: '跟随车辆' },
  { id: 'nio', label: '蔚来', bar: '#ffffff' },
  { id: 'onvo', label: '乐道', bar: '#ffffff' },
  { id: 'firefly', label: '萤火虫', bar: '#2d3f81' },
];
const CHOICE = 'nio-skin';
/* 上次看的车的品牌，打开页面时不用等账号读完再换 */
const BRAND = 'nio-skin-brand';

function read(key, fallback) {
  try {
    const saved = localStorage.getItem(key);
    return skins.some(skin => skin.id === saved) ? saved : fallback;
  } catch { return fallback; }
}
function keep(key, id) {
  try { localStorage.setItem(key, id); } catch { /* 这次打开仍然生效 */ }
}

export const readChoice = () => read(CHOICE, 'auto');

export function showSkin(choice = readChoice(), brand = read(BRAND, 'nio')) {
  const id = choice === 'auto' ? brand : choice;
  document.documentElement.dataset.skin = id;
  // 手机浏览器和安卓应用状态栏的颜色
  const { bar } = skins.find(skin => skin.id === id);
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', bar);
  globalThis.nioApp?.setBar?.(bar);
}

export function chooseSkin(choice) {
  keep(CHOICE, choice);
  showSkin(choice);
}

/** 正在看的车属于哪个品牌；选了「跟随车辆」时换成它的皮肤 */
export function followBrand(brand) {
  if (read(BRAND, 'nio') === brand) return;
  keep(BRAND, brand);
  showSkin(readChoice(), brand);
}

if (typeof document !== 'undefined') {
  showSkin();
  window.addEventListener('storage', event => { if ([CHOICE, BRAND, null].includes(event.key)) showSkin(); });
}
