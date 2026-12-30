# ADR 0015：采样明细随位置长期保存

> 状态：Accepted · 日期：2026-12-27

## 背景

充电电压、电流和守卫模式等读数只在 `vehicle_snapshots` 的原始 JSON 里。快照 7 天后每天只留一条，90 天后删除，之后无法补回（[ADR 0031](0031-keep-raw-snapshots.md) 起删除前先归档）。`positions` 不清理，但没有对应的列。

## 决策

1. `positions` 增加可空列 `details TEXT`，存一份只含所需读数的 JSON。以后要多保存一项时直接加键，不再改表。
2. 旧库打开时用 `ALTER TABLE … ADD COLUMN` 补列，与 `geofence_rules.notify` 相同；`user_version` 保持 1。已有的行为 NULL，不从快照回填。
3. 行程和补能的计算不读该列；停车记录用其中的 `defender` 显示守卫模式。

## 影响

- 旧版程序写入时显式列出列名，能继续使用新库，写入的行 `details` 为 NULL。
- 新版备份包含该列。旧版恢复新备份时会因列名未知拒绝，不写入任何数据；新版可以恢复旧备份。
