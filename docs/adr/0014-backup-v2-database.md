# ADR 0014：备份包 v2 包含数据库

> 状态：Accepted · 日期：2026-12-26 · 取代 [ADR 0006](0006-d10-backup-scope.md) 决策 1、2 中“SQLite 不进备份包”的部分

## 背景

行程、充电、围栏与电价、行程标签、旅途和车位记录只存在 `nio-mate.db`。v1 备份包只有 JSON 文件，换机恢复后这些内容全部丢失，界面上也看不出来。

## 决策

1. `GET /api/backup` 返回 `version: 2`，在原有 `files` 之外增加 `database`：

   ```json
   {"profile": "…", "vehicleId": "…", "tables": {"positions": {"columns": ["sampled_at", "…"], "rows": [[0]]}}}
   ```

   只含当前账号和车辆的行，`profile`、`vehicle_id` 两列不重复写入。行程、车辆状态和软件版本可由 `positions` 重建，不导出；`notifications` 与 `energy_backfill_state` 也不导出。
2. 恢复时先写数据库，在一个事务里全部成功或全部放弃。同一主键的行以备份为准，其余保留。账号或车辆与备份不同、列名未知、行长度不符时返回 400，不写任何文件。
3. v1 备份包没有 `database`，照旧恢复。
4. 请求体上限从 20 MB 改为 64 MB，2026-12-31 起为 256 MB：记录三年的车约 10 MB，往后每年增加，以前约五年后导出的备份会恢复不了。
5. 登录会话、密钥、`config.env` 和车辆照片仍不进备份包，整机迁移按 [files.md](../contracts/files.md) §8 复制目录。
