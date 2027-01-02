# 接收主页的反馈

[niomate.net/feedback.html](https://niomate.net/feedback.html) 是静态页面，提交的内容由 `feedback.js` 接收。它运行在 EdgeOne 的[边缘函数](https://edgeone.ai/zh/document/53372)里，主页前面本来就有 EdgeOne，不需要另外的服务器。

每条反馈在私有仓库 `icekale/nio-mate-feedback` 里开一个 issue，截图存在同一个仓库的 `shots/`。应用本身不会用到它。

[更新页](https://niomate.net/updates.html)三个彩蛋各有多少人看完也由它来数，地址是 `/api/fireflies`（萤火虫「关灯」）、`/api/fireflies?of=swaps`（蔚来「换电」）和 `/api/fireflies?of=packs`（乐道「装车」）。数字存在同一个仓库 `count` 分支的 `fireflies.json`、`swaps.json` 和 `packs.json` 里，只有总数，不记是谁。数不到时页面不显示这一句，别的都照常。

## 设置

1. **GitHub 密钥**：在 [Fine-grained tokens](https://github.com/settings/personal-access-tokens/new) 新建一个，Repository access 选 Only select repositories，只勾 `nio-mate-feedback`；Permissions 里 Issues 和 Contents 都选 Read and write。密钥到期后反馈会提交失败，到期前换一个。
2. **函数**：EdgeOne 控制台 → 服务总览 → 站点 `niomate.net` → 边缘函数 → 函数管理，新建函数，粘贴 `feedback.js` 的全部内容并部署。
3. **环境变量**：在这个函数页面底部的「环境变量与密钥」里添加 `githubToken`，类型选 Secret，值是第 1 步的密钥，再点部署。
4. **触发规则**：边缘函数 → 触发配置，HOST 等于 `niomate.net`，并且 URL Path 等于 `/api/feedback` 或 `/api/fireflies`，执行这个函数。
5. **限流**：安全防护 → Web 防护 → 速率限制，请求路径等于 `/api/feedback` 或 `/api/fireflies`，同一个客户端 IP 10 秒内超过 5 次就拦截 120 秒。
6. **彩蛋的人数**：在 `nio-mate-feedback` 里新建 `count` 分支，放 `fireflies.json`、`swaps.json` 和 `packs.json`，内容都是 `{"total":0}`。

先设置好函数，再运行「发布主页」，不然页面上线后提交不了。

改了 `feedback.js` 要到控制台重新粘贴并部署，合并到 `main` 不会自动更新。

## 防止滥用

- 所有人合计一小时最多收 20 条，超过后请对方晚点再来。有人故意灌满时，别人在这一小时内也提交不了，页面会请他到 GitHub 提交。每个彩蛋一小时最多数 200 位。
- 只接受从 niomate.net 发来的请求，另有一个人看不见的输入框，填了的不收。这两项只能挡住普通的脚本。
- 正文里的标点全部转义，按原样显示，不会变成链接、图片，也不会提到别人。截图只收 JPEG，页面会先转好并去掉拍摄位置。
