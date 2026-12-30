# 项目主页

纯静态页面，不需要构建：直接打开 `index.html` 就能看，发布时原样上传这个目录。

- 首屏和皮肤截图有蔚来、乐道、萤火虫三套，文件名以 `nio-`、`onvo-`、`firefly-` 开头，页面里用 `$` 代表。地址后面加 `#onvo` 或 `#firefly` 直接打开对应配色。
- 截图都用虚构的数据和路线，行程地图的底图是示意图。更换截图时不要用真实账号。
- 安装命令和给 AI 的说明要与根目录 README 一致，`scripts/site.test.ts` 会检查。

## 上线

用 EdgeOne Pages（现名 EdgeOne Makers）托管，域名是 `niomate.net`。项目从 GitHub 导入本仓库，构建设置：

| 设置 | 值 |
|---|---|
| 生产分支 | `main` |
| 框架预设 | 不使用框架 |
| 根目录 | `site` |
| 输出目录 | `./` |
| 构建命令、安装命令 | 留空 |
| 加速区域 | 全球可用区（不含中国大陆），域名完成备案后再改 |

根目录一定要填 `site`，否则会构建应用自己的网页界面。`main` 有新提交时 EdgeOne 会自动部署，绑定域名后合并就等于公开。

## 发布新版本时

更新 `index.html` 里的「最近更新」和 Mac 版的版本号，并去掉已经发布的「随下一版发布」「下一版开始测试」。

## 标题字体

标题用 [Resource Han Rounded CN](https://github.com/CyanoHao/Resource-Han-Rounded) v1.910（SIL OFL 1.1，见 `font/OFL.txt`），只保留标题用到的字。改了标题后，用 fonttools 和 brotli 重新生成，缺字时会显示成系统字体：

```bash
python3 - ResourceHanRoundedCN-VF.otf <<'PY'
import re, sys
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer
page = open('site/index.html', encoding='utf-8').read()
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
