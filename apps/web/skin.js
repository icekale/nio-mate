/* 网页和 Mac 窗口共用的皮肤，颜色和造型在 skins.css。选择存在这台设备上，
   同一网站的其他页面（外壳、内嵌页面、别的标签页）收到 storage 事件后一起换。 */
export const skins = [
  { id: 'nio', label: '默认', bar: '#ffffff' },
  { id: 'onvo', label: '乐道', bar: '#ffffff' },
  { id: 'firefly', label: '萤火虫', bar: '#2d3f81' },
];
const KEY = 'nio-skin';

export function readSkin() {
  try {
    const saved = localStorage.getItem(KEY);
    return skins.some(skin => skin.id === saved) ? saved : 'nio';
  } catch { return 'nio'; }
}

export function showSkin(id = readSkin()) {
  document.documentElement.dataset.skin = id;
  // 手机浏览器状态栏的颜色
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', skins.find(skin => skin.id === id).bar);
}

export function chooseSkin(id) {
  try { localStorage.setItem(KEY, id); } catch { /* 这次打开仍然生效 */ }
  showSkin(id);
}

if (typeof document !== 'undefined') {
  showSkin();
  window.addEventListener('storage', event => { if (event.key === KEY || event.key === null) showSkin(); });
}
