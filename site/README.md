# 项目主页

纯静态页面，不需要构建，发布时原样上传这个目录。

| 文件 | 内容 |
|---|---|
| `index.html` | 主页：首屏、宣传片、可以拖动的行程、花费、提醒、隐私和安装入口 |
| `features.html`、`cars.html`、`updates.html` | 功能、支持车型、更新 |
| `docs.html`、`install.html` | 文档：快速开始、安装 |
| `guide.html`、`faq.html` | 文档：功能说明、常见问题，筛选按钮和数量由 `site.js` 按分组生成 |
| `ai.html` | 文档：让 AI 带你装，也是给 AI 看的完整说明 |
| `feedback.html` | 反馈问题，不用登录。提交到 `/api/feedback`，由 EdgeOne 上的函数存进私有仓库，见 [`deploy/edgeone`](../deploy/edgeone/README.md) |
| `en/` | 英文版，文件名、结构和 `id` 与上面的页面一一对应，共用上一级的样式、脚本、图片和宣传片 |
| `site.css`、`site.js` | 各页共用的配色、导航、页脚、复制按钮和选择器。只有一页用到的样式写在那一页里 |
| `desk.css`、`desk.js` | 首屏能点的演示桌面，只有中英文主页用 |
| `drive.css`、`drive.js` | 更新页顶上会动的公路，只有中英文更新页用 |
| `egg-nio.js`、`egg-onvo.js`、`egg-firefly.js` | 更新页的三个彩蛋，按下才加载 |
| `film.mp4`、`film-tall.mp4` | 首屏下面的宣传片，点封面才下载。屏幕宽度不超过 600 px 时用竖屏的 `film-tall.mp4`，封面是 `img/film.webp` 和 `img/film-tall.webp`。都是原片，21 MB 和 23 MB，没有压缩，每换一版仓库会永久多出一份；换片时文件名也要换，前面的缓存会把新旧两版混在一起。配乐是 Mixkit 的 “Classical 4”（Jonny S.），按 [Mixkit 免费许可](https://mixkit.co/license/#musicFree) 使用，不属于本仓库的 AGPL 授权 |

直接打开 `index.html` 就能看，不需要本地服务器。反馈页只有在 niomate.net 上才能提交。

- 反馈页版本号的提示从 `updates.html` 的列表里读，发新版不用改；出新车型时在 `feedback.html` 里加一项。
- 导航和页尾在每个页面里各写一份，改的时候每个页面都要改，`scripts/site.test.ts` 会检查有没有漏。
- 主页以前是一整页，发出去的 `#install`、`#faq` 这类链接由 `index.html` 开头的一小段脚本转到现在的页面，不要删。
- 首屏和皮肤截图有蔚来、乐道、萤火虫三套，文件名以 `nio-`、`onvo-`、`firefly-` 开头，页面里用 `$` 代表。地址后面加 `#onvo` 或 `#firefly` 直接打开对应配色。
- 首屏的「我开的是」在电脑上放在演示桌面下面，文字和桌面上下排时（900 px 以下）放到桌面上面，改首屏时要保证中文页在手机上打开不用滑动就能看到。英文页文字更长，宽度 360 px 左右及更窄的手机还要往下滑一点。
- 首屏的桌面能点：换车、全部、刷新、检查福利、四种车况和主窗口，代码在 `desk.js`、样式在 `desk.css`，中英文主页共用，照着 `src/TrayPanel.tsx`、`src/components/TrayCar.tsx` 和 `src/Desktop.tsx` 做，应用的面板改了要一起改。两种语言的字写在 `desk.js` 开头，英文照抄应用的译文，测试会逐条核对。车图是 `img/car-*.webp`，由 `apps/web/cars` 缩小得到。没有脚本时显示蔚来的截图。
- 更新页顶上的公路是 `drive.js` 用画布现画的，画风照首页的公路插画。版本、时刻和条数都从页面的列表里读：每个版本一块路牌，天色、太阳和月相按 `<time>` 里的发布时刻算，跨年前后有烟花。没有脚本时就是普通的列表，系统设了减少动态效果时画面不动。
- 更新页按配色各有一个彩蛋：看一条更新收一样东西，全部看完有一个结尾，可以领一张和屏幕比例一样的 4K 壁纸（PNG），在电脑和平板上还能换成手机的，并写明是第几位看完的。代码各在一个 `egg-*.js` 里，地址写在页面引用 `drive.js` 的那一行，按下才加载；共用的画布、按钮、壁纸弹窗和计数在 `drive.js`。画的东西都没有用官方标志和图片。
  - 蔚来「换电」：天色退回凌晨，看一条亮一节电芯，天跟着亮；看完后十颗螺栓依次拧紧，左右各两段日行灯亮起来，排法照实车。
  - 乐道「装车」：看一条掉一件行李进前备箱，能用鼠标抓起来扔，手指点一下会蹦；看完后关盖子出发。
  - 萤火虫「关灯」：整页变黑，每条更新前面的圆点变成一只萤火虫，跟着鼠标或手指照着看；看完后排成车头的六个圆灯。
- 看完的人数由 `/api/fireflies` 来数，见 [`deploy/edgeone`](../deploy/edgeone/README.md)，本地打开时不数。手机壁纸固定画挑好的一段路，改了路的弯法（`way`、`ground`）要重新挑。两种语言的字写在各自文件的开头。
- 主页可以拖动的行程是虚构的，底图是 `img/trip-map.svg`，每分钟一个点写在 `data-points` 里，依次是地图上的横纵坐标、车速、里程和电量，路线和曲线与它一致，改的时候要一起改。
- 标题直接写这一段讲什么，不写口号。有先后的才编号，成组的入口用一行一条的列表，不做成一格格卡片。
- 截图都用虚构的数据和路线，行程地图的底图是示意图。更换截图时不要用真实账号。
- `*-android-*` 是安卓应用的真实通知和小组件，在模拟器里截图后裁成透明圆角，叠在公路插画上。不要放整个手机桌面，里面有别家应用的图标。
- 安装命令、Compose 配置和给 AI 的说明要与根目录 README 一致，`scripts/site.test.ts` 会检查，也会检查页面之间的链接，以及功能说明里的入口和应用菜单。
- `ai.html` 的网址写在复制给 AI 的那句话里，不要改名。说明不能靠脚本生成，AI 读网页时不运行脚本；网址要直接写出来，复制成文字后才看得到。
- `install.txt` 是以前的地址，只留一句话指向 `ai.html`。

## 英文版

- 改中文页时，同名的英文页一起改。`scripts/site.test.ts` 会检查两边的页面、`id`、命令、版本和语言链接是否对应，以及有没有漏译。
- 菜单和按钮的英文照抄 `apps/web/lang/en.js`，改了译文也要改这里，测试会检查。
- 每页右上角的语言链接指向另一种语言的同一页，不按浏览器语言自动跳转。
- `site.js` 里的字按页面的 `lang` 选中文或英文。
- 英文截图放在 `img/en/`，文件名不变。三套配色的都放好后，把英文页里的 `data-shot="$-web.webp" src="../img/nio-web.webp"` 改成 `data-shot="en/$-web.webp" src="../img/en/nio-web.webp"`。还没有英文截图的，先用中文的。
- 反馈页提交的字段、类型和安装方式的值与中文页相同，不要翻译。接收函数的报错是中文，英文页按状态码显示自己的说明。

## 上线

放在 GitHub Pages，域名是 `niomate.net`，前面用 EdgeOne 加速。合并到 `main` 不会自动更新，要在 Actions 里手动运行「发布主页」。

- 发布时 `scripts/stamp-site.mjs` 会把 `site.css`、`site.js`、`desk.css`、`desk.js` 和标题字体换成带内容版本的文件名，并放上最近几版。页面会缓存十分钟，刚发布时有人拿到的还是旧页面，它要的旧样式必须还在，否则导航会错位。仓库里的页面不带版本。新增共用文件时，要加进脚本的 `shared`。
- 发布时 `scripts/mirror-release.mjs` 会把最近三个正式版的安装包和最新的版本信息 `latest.json` 放进 `download/`，应用从这里查新版本和下载，连不上 GitHub 也能更新（[ADR 0060](../docs/adr/0060-update-copies.md)）。仓库里没有这个目录，所以发完新版要运行一次「发布主页」，否则只有连得上 GitHub 的人能看到新版本。安装页的下载链接用不带版本的名字，不用每版改。
- 域名在仓库的 Settings → Pages 里设置，不需要 `CNAME` 文件。
- EdgeOne 的源站填 `icekale.github.io`，回源协议用 HTTPS，回源 HOST 头用加速域名。HOST 用源站域名会返回 404。
- 域名解析指向 EdgeOne，GitHub 申请不到证书，访客看到的证书由 EdgeOne 提供，所以 Pages 的 Enforce HTTPS 保持关闭。

## 发布新版本时

以下每一处，`en/` 里的同名页面也要改。在 `updates.html` 最上面加一条，链接到这一版的发布页，写上发布页的时刻（北京时间，`<time>` 里外都要写），乐道和萤火虫的进展有变化时改 `cars.html`。菜单名和 `NIO_BRAND` 的说明改了的话，`docs.html`、`install.html`、`guide.html`、`faq.html` 和 `ai.html` 也要改，功能说明的「下一版会有的」移到对应功能里。合并后手动运行「发布主页」。

## 标题字体

标题用 [Resource Han Rounded CN](https://github.com/CyanoHao/Resource-Han-Rounded) v1.910（SIL OFL 1.1，见 `font/OFL.txt`），只保留中文标题用到的字，英文页的标题用系统字体。改了中文标题后，用 fonttools 和 brotli 重新生成，缺字时会显示成系统字体：

```bash
python3 - ResourceHanRoundedCN-VF.otf <<'PY'
import glob, re, sys
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
page = ''.join(open(p, encoding='utf-8').read() for p in glob.glob('site/*.html'))
text = ''.join(re.sub(r'<[^>]+>', '', m[1]) for m in re.findall(r'(?s)<(h[1-3])\b[^>]*>(.*?)</\1>', page))
font = TTFont(sys.argv[1])
cut = subset.Subsetter(subset.Options(layout_features=['kern', 'palt'], notdef_outline=True))
cut.populate(text=text)
cut.subset(font)
font = instancer.instantiateVariableFont(font, {'wght': 700, 'ROND': 100})
font.flavor = 'woff2'
font.save('site/font/heading.woff2')
PY
```
