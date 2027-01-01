# 代码与验收标准

下面全部满足才能合并或发版。PR 正文按[模板](../.github/pull_request_template.md)写明结果。

1. **检查全绿。** 要合并的那个提交上，CI 的每一项都通过。被取消、没分到机器都不算通过，重跑到出结果。本地至少跑与改动对应的命令：前端 `npm run typecheck && npm test && npm run build`；Rust `cargo fmt --all -- --check`、`cargo clippy --workspace --exclude nio-mate-desktop --all-targets -- -D warnings`、`cargo test --workspace --exclude nio-mate-desktop`。
2. **回退测试。** 修 bug 要带测试。把旧代码放回去，新测试必须失败，而且失败信息指向出错的行为；编译不过、被跳过不算。
3. **按报告人的场景复现。** 说“修好了”之前，在报告人用的界面（Mac 版、网页、安卓、窄屏手机）上按原样复现过问题。做不到就写明。
4. **同类问题一起修。** 一处出错，查一遍其他页面、接口、品牌和账号有没有同样的写法。
5. **真实使用。** 改蔚来、乐道接口的调用或解析，要用真实返回验证。没验证过就写“未实测”，不对用户说能用，也不在它上面接着开发。
6. **没跑的写出来。** 没做的检查列为“没跑”，不能省略。

## 不推翻已定的决定

`docs/adr/` 里的设计和维护者明确定过的界面行为，修 bug 时不顺手改。要改先问。

## 规则从哪里来

`LESSONS.md` 里同一条教训在 3 个不同日期出现后，移到本文件成为硬性规则。

## 发版

- 版本号同时改 `Cargo.toml`、`Cargo.lock`、`package.json`、`package-lock.json`、`src-tauri/tauri.conf.json`、README 徽章，并在 README 的“更新日志”写本版内容；README.en.md 的徽章和更新日志也要写。
- 打标签前，这个提交在主线上的 CI 必须跑完且全绿。刚合并、检查还在跑时不打标签；macOS 任务没分到机器或被取消，不算跑完。出处：v2.10.0（2026-12-31）、d802a72 的 v2.12.2（2027-01-01）、51014c5 的 v2.17.0（2027-01-02）。
- 两个 DMG、两个 Docker 包、安卓安装包和校验文件齐全后再公开版本。公开后确认 `dockerhub.yml` 跑成功，失败就重跑。
- 公开后运行「发布主页」，主页上的安装包和版本信息才会换成新版，连不上 GitHub 的人靠它更新。
