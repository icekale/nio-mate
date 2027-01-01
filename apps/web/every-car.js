/* 选车栏有没有选「所有车」。记在这台设备上，网页和 Mac 应用共用；只看单台的页面不看它，所以换页不会丢 */
const KEY = 'nio-every-car';
let every;
export function wantsEvery() {
  try { every ??= localStorage.getItem(KEY) === '1'; } catch { /* 这次打开仍然能选 */ }
  return every ?? false;
}
export function keepEvery(value) {
  every = value;
  try { localStorage.setItem(KEY, value ? '1' : ''); } catch { /* 同上 */ }
}
