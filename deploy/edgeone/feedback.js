// 主页「反馈问题」的接收函数，在 EdgeOne 的边缘函数里运行。设置步骤见同目录的 README.md
// 每条反馈在私有仓库里开一个 issue，截图存进同一个仓库。更新页的三个彩蛋各有几个人看完也由它来数
const REPO = 'icekale/nio-mate-feedback';
const SITES = ['https://niomate.net', 'http://niomate.net'];
const HOURLY = 20; // 一小时最多收几条，所有人合计，防止有人用脚本灌满仓库
const GATHERED = 200; // 每个彩蛋一小时最多数几位
const EGGS = ['fireflies', 'swaps', 'packs']; // 萤火虫「关灯」、蔚来「换电」、乐道「装车」
const FIELDS = [['type', '类型'], ['app', '安装方式'], ['version', '版本号'], ['car', '品牌车型'], ['contact', '联系方式']];

addEventListener('fetch', event => {
  const egg = /\/api\/fireflies(?:\?of=(.*))?$/.exec(event.request.url);
  event.respondWith(egg ? gather(event.request, egg[1] ?? EGGS[0]) : receive(event.request));
});

function replier(origin) {
  return (status, body) => new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json; charset=utf-8', 'cache-control': 'no-store', ...SITES.includes(origin) && { 'access-control-allow-origin': origin, vary: 'origin' } } });
}

// 又有一位看完了，答复是第几位。哪个彩蛋写在 ?of= 后面，没写就是萤火虫。都走同一个地址，控制台里的触发规则和限流不用跟着加。
// 只存一个总数，不记是谁。数字在 count 分支里，每个彩蛋一个文件，写的时候带上刚读到的版本，两个人同时到时 GitHub 会拒绝晚到的，重读再写
async function gather(request, egg) {
  const origin = request.headers.get('origin'), answer = replier(origin);
  if (request.method !== 'POST' || !SITES.includes(origin) || !EGGS.includes(egg)) return answer(403, {});
  try {
    for (let tries = 0; tries < 5; tries++) {
      const { content, sha } = await github('GET', `contents/${egg}.json?ref=count`), old = JSON.parse(atob(content.replace(/\s/g, '')));
      const hour = Math.floor(Date.now() / 3600e3), total = old.total + 1, recent = old.hour === hour ? old.recent + 1 : 1;
      if (recent > GATHERED) return answer(429, {});
      try {
        await github('PUT', `contents/${egg}.json`, { message: `第 ${total} 位`, branch: 'count', sha, content: btoa(JSON.stringify({ total, hour, recent })) });
        return answer(200, { total });
      } catch (error) { if (!error.message.endsWith(' 409')) throw error; }
    }
  } catch (error) { console.error(error.message); }
  return answer(502, {});
}

async function receive(request) {
  const origin = request.headers.get('origin'), answer = replier(origin);
  if (request.method !== 'POST' || !SITES.includes(origin)) return answer(403, { error: '请从反馈页面提交。' });

  let form;
  try { form = JSON.parse(await request.text()); } catch { return answer(400, { error: '内容没有传完整，请再试一次。' }); }
  const field = (name, most) => typeof form?.[name] === 'string' ? form[name].trim().slice(0, most) : '';
  const text = field('text', 5000);
  // trap 在页面上看不见，只有自动填表的脚本会填
  if (!text || field('trap', 1)) return answer(400, { error: '请先写下遇到的问题。' });
  const shots = (Array.isArray(form.shots) ? form.shots : []).slice(0, 3).filter(shot => typeof shot === 'string' && /^\/9j\/[\w+/]+={0,2}$/.test(shot)); // 只收 JPEG，页面上已经转好

  try {
    const recent = await github('GET', `issues?state=all&sort=created&direction=desc&per_page=${HOURLY}`);
    if (recent.length === HOURLY && Date.now() - Date.parse(recent[HOURLY - 1].created_at) < 3600e3) return answer(429, { error: '这一小时收到的反馈太多了，请晚一点再提交。' });

    const now = Date.now(), month = new Date(now + 8 * 3600e3).toISOString().slice(0, 7), saved = [];
    // 一张一张传：同时提交到一个分支会互相冲突。传不上去的不影响文字
    for (let i = 0; i < shots.length; i++) {
      const path = `shots/${month}/${now}-${i + 1}.jpg`;
      try { await github('PUT', `contents/${path}`, { message: '反馈截图', content: shots[i] }); saved.push(path); } catch (error) { console.error(error.message); }
    }
    const lost = shots.length - saved.length;
    const body = [
      plain(text),
      FIELDS.map(([name, label]) => `- ${label}：${plain(field(name, 100).replace(/\s+/g, ' ')) || '没有填'}`).join('\n'),
      ...saved.map(path => `![截图](https://github.com/${REPO}/blob/main/${path}?raw=true)`),
      ...lost ? [`另有 ${lost} 张截图没有保存成功。`] : [],
    ].join('\n\n');
    const { number } = await github('POST', 'issues', { title: text.split('\n')[0].slice(0, 60), body });
    return answer(200, { number, lost });
  } catch (error) {
    console.error(error.message);
    return answer(502, { error: '' });
  }
}

// 正文是陌生人写的：标点全部转义，按原样显示，不会变成链接、图片，也不会提到别人
function plain(text) {
  return text.replace(/[!-/:-@[-`{-~]/g, '\\$&').replace(/[@#]/g, '$&\u200b');
}

async function github(method, path, body) {
  const response = await fetch(`https://api.github.com/repos/${REPO}/${path}`, {
    method, body: body && JSON.stringify(body),
    headers: { authorization: `Bearer ${env.githubToken}`, accept: 'application/vnd.github+json', 'content-type': 'application/json', 'user-agent': 'niomate.net', 'x-github-api-version': '2022-11-28' },
  });
  if (!response.ok) throw new Error(`GitHub ${method} ${path.split('?')[0]} ${response.status}`);
  return response.json();
}
