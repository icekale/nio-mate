// 各页共用：配色和复制按钮。放在 <head> 里直接运行，页面出现时就是选好的配色
const skins = ['nio', 'onvo', 'firefly'];
const root = document.documentElement;
// 英文页在 en/ 里，共用这个文件和上一级的图片
const english = root.lang === 'en', img = english ? '../img/' : 'img/';
// 中文页：浏览器的语言里没有中文、时区也不在中国，就换成对应的英文页。点图标换回中文的人记在这台设备上，以后不再换；
// 读不了记录的浏览器不换，否则回不到中文。搜索引擎用英文浏览器读网页，也不换，否则中文页会从搜索结果里消失
if (!english) try {
  const chinese = navigator.languages.some(lang => /^zh\b/i.test(lang)) || /^Asia\/(Shanghai|Urumqi)$/.test(Intl.DateTimeFormat().resolvedOptions().timeZone);
  if (!chinese && localStorage.getItem('lang') !== 'zh-CN' && !/bot|crawl|spider/i.test(navigator.userAgent)) location.replace('en/' + location.pathname.split('/').pop() + location.search + location.hash);
} catch {}
function wear(skin, save) {
  if (!skins.includes(skin)) return;
  root.dataset.skin = skin;
  document.querySelectorAll('[data-shot]').forEach(i => { i[i.tagName === 'SOURCE' ? 'srcset' : 'src'] = img + i.dataset.shot.replace('$', skin); });
  document.querySelectorAll('[data-pick]').forEach(b => b.setAttribute('aria-pressed', b.dataset.pick === skin));
  if (save) try { localStorage.setItem('skin', skin); } catch {}
}
// 点按钮换配色：先把看得见的截图读好再一起淡过去，不会闪一下空白。最多等半秒
async function change(skin) {
  const near = [...document.querySelectorAll('img[data-shot]')].filter(i => { const box = i.getBoundingClientRect(); return box.width && box.bottom > 0 && box.top < innerHeight; });
  const ready = near.map(i => Object.assign(new Image(), { src: img + i.dataset.shot.replace('$', skin) }).decode().catch(() => {}));
  await Promise.race([Promise.all(ready), new Promise(done => setTimeout(done, 500))]);
  if (document.startViewTransition && !matchMedia('(prefers-reduced-motion: reduce)').matches) document.startViewTransition(() => wear(skin, true));
  else wear(skin, true);
}
// 链接带 #onvo 或 #firefly 时直接用对应配色，方便分享给不同车主
let start = location.hash.slice(1);
if (!skins.includes(start)) try { start = localStorage.getItem('skin'); } catch {}
wear(start = skins.includes(start) ? start : 'nio', skins.includes(location.hash.slice(1)));
addEventListener('hashchange', () => { wear(location.hash.slice(1), true); choose(location.hash.slice(1), true); });

// 文档里的分段选择：显示选中的一段，嵌套时连外层一起打开。没有脚本时全部显示
function choose(id, go) {
  for (let part = document.getElementById(id); part; part = part.parentElement) {
    const tab = part.id && document.querySelector(`.tabs a[href="#${part.id}"]`);
    if (tab) for (const a of tab.parentElement.children) { a.setAttribute('aria-current', a === tab); document.getElementById(a.hash.slice(1)).hidden = a !== tab; }
  }
  const target = document.getElementById(id);
  if (target?.closest('[hidden]')) clearFilter();
  if (target?.tagName === 'DETAILS') target.open = true;
  if (go) target?.scrollIntoView();
}

// 功能说明和常见问题的筛选：分类按钮和数量按页面里的分组生成。没有脚本时筛选框不显示，内容照常全部能看
let clearFilter = () => {};
// 把搜到的字标出来，不改动页面内容。旧浏览器不标
function mark(words, items) {
  if (!globalThis.CSS?.highlights) return;
  const hits = [];
  for (const item of words.length ? items : []) {
    const walk = document.createTreeWalker(item, NodeFilter.SHOW_TEXT);
    while (walk.nextNode()) {
      const text = walk.currentNode.data.toLowerCase();
      for (const word of words) for (let at = text.indexOf(word); at >= 0; at = text.indexOf(word, at + word.length)) {
        const hit = new Range(); hit.setStart(walk.currentNode, at); hit.setEnd(walk.currentNode, at + word.length); hits.push(hit);
      }
    }
  }
  CSS.highlights.set('hit', new Highlight(...hits));
}
function setUpFilter(form) {
  const box = form.querySelector('input'), chips = form.querySelector('.chips'), index = document.querySelector('.index');
  const groups = [...document.querySelectorAll('[data-group]')].map(part => ({ part, name: part.dataset.group, items: [...part.querySelectorAll('.item')] }));
  const text = new Map(groups.flatMap(g => g.items.map(item => [item, `${g.name} ${item.textContent} ${item.dataset.words ?? ''}`.toLowerCase()])));
  let picked = '';
  const show = () => {
    const words = box.value.toLowerCase().split(/\s+/).filter(Boolean), active = Boolean(picked || words.length);
    let found = 0;
    for (const { part, name, items } of groups) {
      for (const item of items) { item.hidden = (picked && name !== picked) || !words.every(word => text.get(item).includes(word)); found += !item.hidden; }
      part.hidden = items.every(item => item.hidden);
    }
    if (index) index.hidden = active;
    for (const chip of chips.children) chip.setAttribute('aria-pressed', chip.dataset.name === picked);
    const shown = groups.flatMap(g => g.items).filter(item => !item.hidden);
    if (words.length && found === 1 && shown[0].tagName === 'DETAILS') shown[0].open = true;
    mark(words, shown);
    form.querySelector('[role=status]').textContent = !active ? '' : english ? (found ? `${found} found` : 'Nothing found. Try another word.') : found ? `找到 ${found} 条` : '没有找到，换个词试试。';
  };
  for (const [name, count] of [['', text.size], ...groups.map(g => [g.name, g.items.length])]) {
    const chip = Object.assign(document.createElement('button'), { type: 'button', textContent: `${name || (english ? 'All' : '全部')} ${count}`, onclick: () => { picked = name; show(); } });
    chip.dataset.name = name; chips.append(chip);
  }
  box.addEventListener('input', show);
  form.addEventListener('submit', e => e.preventDefault());
  // 按 / 直接搜，按 Esc 清空
  document.addEventListener('keydown', e => { if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !e.target.closest('input, textarea, select')) { e.preventDefault(); box.focus(); } });
  box.addEventListener('keydown', e => { if (e.key === 'Escape' && !e.isComposing) { e.preventDefault(); clearFilter(); } });
  clearFilter = () => { picked = box.value = ''; show(); };
  form.hidden = false; show();
}

// 目录跟着滚动标出正在看的一段：最后一个已经到达屏幕上部的标题，滚到底时算最后一段
function follow(links) {
  const parts = links.map(a => [a, document.getElementById(a.hash.slice(1))]).filter(([, part]) => part);
  if (!parts.length) return;
  let waiting = false;
  const update = () => {
    waiting = false;
    const seen = parts.filter(([, part]) => part.offsetParent && part.getBoundingClientRect().top < innerHeight * .3);
    const end = innerHeight + scrollY > document.documentElement.scrollHeight - 4;
    const now = end ? parts.at(-1) : seen.at(-1);
    for (const [a] of parts) if (a === now?.[0]) a.setAttribute('aria-current', 'true'); else a.removeAttribute('aria-current');
  };
  addEventListener('scroll', () => { if (!waiting) { waiting = true; requestAnimationFrame(update); } }, { passive: true });
  addEventListener('resize', update);
  update();
}

// 复制整段说明时，标题、编号和分行也带上；只有一句话或一条命令时原样复制
function plain(box) {
  const lines = [...box.querySelectorAll('h3, p, li, pre')].map(e => {
    const list = e.parentElement, mark = e.tagName === 'H3' ? '\n## ' : e.tagName !== 'LI' ? '' : list.tagName === 'OL' ? `${[...list.children].indexOf(e) + 1}. ` : '- ';
    return mark + e.textContent.trim();
  });
  return (lines.length ? lines.join('\n') : box.textContent).trim();
}

addEventListener('DOMContentLoaded', () => {
  wear(start);
  document.querySelectorAll('[data-pick]').forEach(b => b.addEventListener('click', () => change(b.dataset.pick)));
  [...document.querySelectorAll('.tabs')].reverse().forEach(tabs => choose(tabs.firstElementChild.hash.slice(1))); // 先里层后外层，最后停在第一项
  document.querySelectorAll('.filter').forEach(setUpFilter);
  if (location.hash) choose(location.hash.slice(1), true);
  document.querySelectorAll('.tabs a').forEach(a => a.addEventListener('click', e => { e.preventDefault(); history.replaceState(null, '', a.hash); choose(a.hash.slice(1)); }));
  follow([...document.querySelectorAll('.side .more a[href^="#"], .jump a')]);
  // 换语言时停在同一处，反馈页带来的版本号也留着，并记住选了哪种
  document.querySelectorAll('.lang').forEach(link => link.addEventListener('click', () => { link.search = location.search; link.hash = location.hash; try { localStorage.setItem('lang', link.hreflang); } catch {} }));
  // 点开一个问题时，地址栏换成这个问题的链接，方便发给别人
  document.querySelectorAll('details[id] > summary').forEach(line => line.addEventListener('click', () => { if (!line.parentElement.open) history.replaceState(null, '', '#' + line.parentElement.id); }));
  // 宣传片：点了封面才放进视频，打开页面时不下载，手机上放竖屏版；没有脚本时直接打开视频文件
  document.querySelectorAll('[data-film]').forEach(link => link.addEventListener('click', e => {
    if (e.metaKey || e.ctrlKey || e.shiftKey) return;
    e.preventDefault();
    const tall = matchMedia('(max-width: 600px)').matches && link.dataset.tall;
    const film = Object.assign(document.createElement('video'), { className: tall ? 'film tall' : 'film', src: tall || link.href, controls: true, playsInline: true });
    const play = () => film.play().catch(() => {});
    // 线上还没有缓存时，第一次读取偶尔会中断，浏览器不会自己再读。隔一秒重试，两次都不行就换回封面
    let retries = 2;
    film.addEventListener('error', () => { if (retries-- > 0) setTimeout(() => { film.load(); play(); }, 1000); else film.replaceWith(link); });
    link.replaceWith(film);
    film.focus();
    play();
  }));
  document.querySelectorAll('[data-copy]').forEach(button => button.addEventListener('click', async () => {
    const label = button.dataset.label ??= button.textContent, text = document.getElementById(button.dataset.copy);
    try { await navigator.clipboard.writeText(plain(text)); button.textContent = english ? 'Copied' : '已复制'; }
    catch { const box = text.closest('details'); if (box) box.open = true; getSelection().selectAllChildren(text); button.textContent = english ? 'Selected. Press ⌘C or Ctrl+C' : '已选中，请按 ⌘C 或 Ctrl+C'; }
    setTimeout(() => { button.textContent = label; }, 2400);
  }));
});
