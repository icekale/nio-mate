/* 界面语言。源代码里写中文，用 t`…` 包起来，英文界面按原文换成 lang/ 里的译文。
   语言由 lang/pick.js 在页面程序之前选好，换语言后重新载入页面。
   同一个词在英文里要分开译时，在后面写 ‖ 和说明，例如 t`已开启‖空调`，说明不会显示。
   译文里可以写：{0} 第几个值；{0#trip|trips} 值是 1 时用前一个；{0:mon} 月份的英文缩写；{0:th} 第几日；{0:low} 首字母小写；{0:wan} 乘一万。 */
export const languages = [
  { id: 'auto', label: '' },
  { id: 'zh', label: '中文' },
  { id: 'en', label: 'English' },
];
const CHOICE = 'nio-lang';

export function readLanguage() {
  try {
    const saved = localStorage.getItem(CHOICE);
    return saved === 'zh' || saved === 'en' ? saved : 'auto';
  } catch { return 'auto'; }
}

/* lang/pick.js 已经选好语言，英文的译文在 nioWords 里；没有页面的测试用中文 */
const found = globalThis.nioWords;
export const english = Boolean(found);
export const language = english ? 'en' : 'zh';
/** 写日期和数字用的地区。英文也用 24 小时制，和图上的刻度一致 */
export const locale = english ? 'en-US-u-hc-h23' : 'zh-CN';

const words = new Map(Object.entries(found ?? {}));

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
function written(value, kind, rule) {
  if (kind === '#') return rule.split('|')[String(value) === '1' ? 0 : 1];
  if (rule === 'mon') return MONTHS[Number(value) - 1] ?? value;
  if (rule === 'low') return String(value).replace(/^[A-Z](?=[a-z ])/, first => first.toLowerCase());
  if (rule === 'th') return value + (/1[1-3]$/.test(value) ? 'th' : { 1: 'st', 2: 'nd', 3: 'rd' }[Number(value) % 10] ?? 'th');
  if (rule === 'wan') return (Number(value) * 10_000).toLocaleString(locale);
  return value;
}

/** 译文拆成一段段文字和值 */
function pieces(text, values) {
  const list = [];
  let at = 0;
  for (const match of text.matchAll(/\{(\d+)(?:([:#])([^}]*))?\}/g)) {
    if (match.index > at) list.push(text.slice(at, match.index));
    list.push(written(values[match[1]], match[2], match[3]));
    at = match.index + match[0].length;
  }
  if (at < text.length) list.push(text.slice(at));
  return list;
}

const keyOf = parts => typeof parts === 'string' ? parts : parts.reduce((text, part, i) => text + '{' + (i - 1) + '}' + part);

/** 一句话里夹着页面元素时用，返回一段段的文字和元素 */
export function tParts(parts, ...values) {
  const key = keyOf(parts);
  const [shown] = key.split('‖');
  return pieces((english ? words.get(key) ?? words.get(shown) : undefined) ?? shown, values);
}

/** 界面上的一句话。没有译文时照写中文 */
export function t(parts, ...values) {
  return tParts(parts, ...values).join('');
}

const HAN = /[\u4e00-\u9fff]/;
const server = new Map(Object.entries(globalThis.nioServerWords ?? {}));
let patterns;
/** 服务器写好的一句话（报错、运行日志、任务状态）。先找整句，再找带值的句子，再拆成几段分别找；找不到的照写 */
export function fromServer(text) {
  if (!english || typeof text !== 'string' || !HAN.test(text)) return text;
  if (text.includes('\n')) return text.split('\n').map(fromServer).join('\n');
  const whole = server.get(text) ?? words.get(text);
  if (whole !== undefined) return whole;
  // 先要求值里没有逗号句号，免得把两句连着的话当成一句
  patterns ??= ['[^，；。]+?', '.+?'].map(value => [...server].filter(([source]) => source.includes('{0}')).sort(([a], [b]) => b.length - a.length)
    .map(([source, found]) => [new RegExp('^' + source.split(/\{\d\}/).map(part => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('(' + value + ')') + '$'), found]));
  const byPattern = list => {
    for (const [rule, found] of list) {
      const match = rule.exec(text);
      if (match) return pieces(found, match.slice(1).map(fromServer)).join('');
    }
  };
  const plain = byPattern(patterns[0]);
  if (plain !== undefined) return plain;
  // 并列的几个短语，每一个都认识才拆开
  if (text.includes('，')) {
    const parts = text.split('，').map(fromServer);
    if (!parts.some(part => HAN.test(part))) return parts.join(', ');
  }
  const loose = byPattern(patterns[1]);
  if (loose !== undefined) return loose;
  for (const [mark, shown] of [['；', '. '], [' · ', ' · '], ['：', ': '], [': ', ': '], ['。', '. '], ['，', ', '], ['、', ', ']]) {
    if (text.includes(mark)) return text.split(mark).map(fromServer).join(shown).trim();
  }
  return text;
}

/* 服务器的回答里哪几项是写给人看的。别的不动：名称、备注和地点是用户或蔚来写的，还会原样存回去 */
const SHOWN = new Set(['error', 'notice', 'evidence', 'detectedText', 'statusLabel', 'lastAction', 'plan', 'reason']);
const BRANDS = new Set(['蔚来', '乐道', '萤火虫']);
function translated(value) {
  if (Array.isArray(value)) { if (value.length < 500) value.forEach(translated); return value; }
  if (!value || typeof value !== 'object') return value;
  for (const [key, item] of Object.entries(value)) {
    if (typeof item !== 'string') translated(item);
    else if (SHOWN.has(key) || (key === 'title' && BRANDS.has(item))) value[key] = fromServer(item);
  }
  return value;
}
if (english && typeof window !== 'undefined') {
  const ask = window.fetch.bind(window);
  window.fetch = async (...request) => {
    const response = await ask(...request);
    response.json = async () => translated(await Response.prototype.json.call(response));
    return response;
  };
}

/** 写在 HTML 里的文字，打开页面时换一次 */
export function translatePage(root = document) {
  if (!english) return;
  const walker = root.createTreeWalker(root.documentElement ?? root, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode;
    const text = node.data.trim();
    const found = text && words.get(text);
    if (found) node.data = node.data.replace(text, () => found);
  }
  for (const name of ['aria-label', 'placeholder', 'title', 'alt', 'href']) {
    for (const element of root.querySelectorAll('[' + name + ']')) {
      const found = words.get(element.getAttribute(name));
      if (found) element.setAttribute(name, found);
    }
  }
}

/** 换语言。所有窗口和内嵌页面都要重新载入；登录页由服务器写好，所以也记在 cookie 里 */
export function chooseLanguage(choice) {
  try {
    if (choice === 'auto') localStorage.removeItem(CHOICE);
    else localStorage.setItem(CHOICE, choice);
  } catch { return; }
  document.cookie = CHOICE + '=' + (choice === 'auto' ? '; Max-Age=0' : choice + '; Max-Age=31536000') + '; Path=/; SameSite=Lax';
  (window.top ?? window).location.reload();
}

if (typeof document !== 'undefined') {
  window.addEventListener('storage', event => {
    if ((event.key === CHOICE || event.key === null) && window.top === window) location.reload();
  });
}
