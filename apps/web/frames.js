import { readLevel } from './access.js';
import { labelOf, modulePages } from './nav.js';

/**
 * 在 container 里显示一个页面。页面分属两套程序：同一套内只换地址，换到另一套或换车时先在后台载入，
 * 载入好再替换，中间不闪白。换地址用 replace，不多记一条历史，后退一次就回到上一个页面。
 * 页面载入好以后交给 ready，外壳在里面加上页脚。until 只有老伙伴才有，见 access.js。every 为把所有车合在一起看。
 * part 是页面里的哪一项，见 nav.js 的 partFromHash。
 */
export function showPage(container, key, page, ready, until, every, part) {
  const base = (modulePages.includes(page) ? '/modules/index.html' : '/react/index.html') + '?vehicle=' + encodeURIComponent(key) + (until ? '&until=' + until : '') + (every ? '&cars=all' : '');
  const url = base + '#' + page + (part ? '/' + part : '');
  for (const other of [...container.children].slice(1)) if (other.dataset.base !== base) other.remove();
  let frame = [...container.children].find(item => item.dataset.base === base);
  if (!frame) {
    frame = document.createElement('iframe');
    frame.dataset.base = base;
    frame.src = url;
    frame.onload = () => { ready(frame.contentDocument); while (container.firstElementChild !== frame) container.firstElementChild.remove(); };
    container.append(frame);
  } else if (frame.dataset.url !== url) {
    frame.contentWindow.location.replace(url);
  }
  frame.dataset.url = url;
  frame.title = labelOf(page, readLevel());
}
