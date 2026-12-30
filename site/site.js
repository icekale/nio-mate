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
  if (go) document.getElementById(id)?.scrollIntoView();
}

addEventListener('DOMContentLoaded', () => {
  wear(start);
  document.querySelectorAll('[data-pick]').forEach(b => b.addEventListener('click', () => wear(b.dataset.pick, true)));
  [...document.querySelectorAll('.tabs')].reverse().forEach(tabs => choose(tabs.firstElementChild.hash.slice(1))); // 先里层后外层，最后停在第一项
  if (location.hash) choose(location.hash.slice(1), true);
  document.querySelectorAll('.tabs a').forEach(a => a.addEventListener('click', e => { e.preventDefault(); history.replaceState(null, '', a.hash); choose(a.hash.slice(1)); }));
  // 给 AI 的说明只写在 install.txt 里，页面打开时读进来
  document.querySelectorAll('[data-src]').forEach(async box => { try { const r = await fetch(box.dataset.src); if (r.ok) { box.textContent = await r.text(); box.dataset.ready = ''; } } catch {} });
  document.querySelectorAll('[data-copy]').forEach(button => button.addEventListener('click', async () => {
    const label = button.dataset.label ??= button.textContent, text = document.getElementById(button.dataset.copy);
    if (text.dataset.src && !('ready' in text.dataset)) { location.href = text.dataset.src; return; }
    try { await navigator.clipboard.writeText(text.textContent.trim()); button.textContent = '已复制'; }
    catch { const box = text.closest('details'); if (box) box.open = true; getSelection().selectAllChildren(text); button.textContent = '已选中，请按 ⌘C 或 Ctrl+C'; }
    setTimeout(() => { button.textContent = label; }, 2400);
  }));
});
