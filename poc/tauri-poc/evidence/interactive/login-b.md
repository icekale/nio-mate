# Login B — 交互证据（Store B 登录与 A/B 隔离）

- 时间：2026-12-25 09:32 CST（outcome at `2026-12-25T01:32:37.268Z`）
- 机器/二进制/端口：同 `login-a.md`（macOS 27.0 arm64；`./target/debug/nio-mate-tauri-poc` PID 82474；`127.0.0.1:17659`；未设置 `POC_OPEN_DEVTOOLS` / `POC_HOLD_OPEN`，默认路径）
- Store：A = `79792360-8720-5926-ae16-02009e82ee7a`；B = `2b95be6d-e324-5849-a95d-f0608c4c837b`
- 读取方式：控制 UI（2026-12-25 09:49/09:57 CST 截图读取，脱敏记录）+ 解析 `~/Library/WebKit/nio-mate-tauri-poc/WebsiteDataStore/<B>/Cookies/Cookies.binarycookies`（未打印完整值）

## 观测结果

- 控制 UI `Captured logins` → `Last outcome — account B`：
  - `result: ok`，`method: cookie-change`，`error: —`
  - `elapsed_ms: 24337.155792`，`at: 2026-12-25T01:32:37.268Z`
  - `user_id`: `[redacted: 9 chars, sha256:af4c4515d856c704]`
  - `expires: 2027-01-01T01:32:37Z`，`token: 4.0P…[redacted:91 chars]`
- 控制 UI `Page load diagnostics`：`login-b` started `01:32:15.210Z`，finished `01:32:17.884Z`（`https://www.nio.cn/`）
- Store B `nio-account-info`（磁盘解析）：
  - domain `.nio.cn`，path `/`，`secure=true`，`http_only=false`
  - created `2026-12-25T01:32:37Z`；expires `2027-01-01T01:32:37Z`（7 天）
  - value：`[redacted: 515 chars, sha256:e05544150bf7a7a4]`
  - JSON keys：`access_token`, `account_id`, `avatar`, `brand`, `name`, `nike_name`, `token_type`, `type`
  - token：`4.0P…[redacted:91 chars]`，长度 91，sha256 `eb75ce5f7d7ced0c`，通过 token 正则
  - `token_type=Bearer`，`type=login`，`brand=nio`；user_id `[redacted: 9 chars, sha256:af4c4515d856c704]`
- 隔离检查（登录 B 后，Store A 未变）：Store A 的 `nio-account-info` 仍为 created `01:24:11Z`、expires `2027-01-01T01:24:11Z`、value `[redacted: 408 chars, sha256:1de753f8b6232d86]`、token sha256 `95814f86792f7a32`；Store B 的 cookie 只在 Store B；两边 user_id 哈希不同（两个不同账号）
- 说明：POC **未实现轮换事务**（登录前清空新 store、commit 顺序、`SavedLogin.partition`、失败回滚均缺失，R4/R8 仍 FAIL）。本证据只覆盖 R3 的可执行隔离子项与 L2（B）；R3 整体仍 FAIL/部分

## 未记录

- B 的交互细节（短信/密码方式、是否出现滑块、页面报错原文）未单独口述；outcome `error` 为空
- 未据此修改 `evidence/results.json` 任何行；待 §6.7–§6.9 完成后统一回填（§6.13）
