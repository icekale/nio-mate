// 各页共用：配色和复制按钮。放在 <head> 里直接运行，页面出现时就是选好的配色
const skins = ['nio', 'onvo', 'firefly'];
const root = document.documentElement;
function wear(skin, save) {
  if (!skins.includes(skin)) return;
  root.dataset.skin = skin;
  document.querySelectorAll('[data-shot]').forEach(i => { i[i.tagName === 'SOURCE' ? 'srcset' : 'src'] = 'img/' + i.dataset.shot.replace('$', skin); });
  document.querySelectorAll('[data-pick]').forEach(b => b.setAttribute('aria-pressed', b.dataset.pick === skin));
  if (save) try { localStorage.setItem('skin', skin); } catch {}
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
    form.querySelector('[role=status]').textContent = !active ? '' : found ? `找到 ${found} 条` : '没有找到，换个词试试。';
  };
  for (const [name, count] of [['', text.size], ...groups.map(g => [g.name, g.items.length])]) {
    const chip = Object.assign(document.createElement('button'), { type: 'button', textContent: `${name || '全部'} ${count}`, onclick: () => { picked = name; show(); } });
    chip.dataset.name = name; chips.append(chip);
  }
  box.addEventListener('input', show);
  form.addEventListener('submit', e => e.preventDefault());
  clearFilter = () => { picked = box.value = ''; show(); };
  form.hidden = false; show();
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
  document.querySelectorAll('[data-pick]').forEach(b => b.addEventListener('click', () => wear(b.dataset.pick, true)));
  [...document.querySelectorAll('.tabs')].reverse().forEach(tabs => choose(tabs.firstElementChild.hash.slice(1))); // 先里层后外层，最后停在第一项
  document.querySelectorAll('.filter').forEach(setUpFilter);
  if (location.hash) choose(location.hash.slice(1), true);
  document.querySelectorAll('.tabs a').forEach(a => a.addEventListener('click', e => { e.preventDefault(); history.replaceState(null, '', a.hash); choose(a.hash.slice(1)); }));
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
    try { await navigator.clipboard.writeText(plain(text)); button.textContent = '已复制'; }
    catch { const box = text.closest('details'); if (box) box.open = true; getSelection().selectAllChildren(text); button.textContent = '已选中，请按 ⌘C 或 Ctrl+C'; }
    setTimeout(() => { button.textContent = label; }, 2400);
  }));
});
