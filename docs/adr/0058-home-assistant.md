# ADR 0058：让 Home Assistant 直接读取

> 状态：Accepted · 日期：2027-01-01 · 补充 [ADR 0022](0022-mqtt-coverage.md) 和 [ADR 0055](0055-ai-reads-records.md)

## 背景

接入 Home Assistant 以前只能走 MQTT，要先有一台 MQTT 服务器，很多人没有。社区里另有直接连蔚来的插件，用的是抓包得到的请求，签名过期后就读不到车况。NIO Mate 每次请求都自己签名，又已经在按固定间隔读取，让 Home Assistant 来读它就够了。

## 决策

1. **Home Assistant 只读 NIO Mate，不连蔚来。** 新增 `/home-assistant/cars` 和 `/home-assistant/cars/<car_id>/picture`，默认关闭，在「设置 → 同步与设置 → Home Assistant」生成密钥后才有。车况仍按原来的间隔读取，Home Assistant 来取多少次都不会多请求蔚来。
2. **内容和 MQTT 的 `state` 是同一份**（`crates/nio-mated/src/mqtt.rs` 的 `car_state`），另加 `stopped`，说明为什么不再更新：登录失效，或这辆车暂停了记录。两种接法的实体用同样的名字结尾，同一张卡片两边都能用。
3. **密钥和「AI 查询」分开**，存在 `home-assistant.json`，规则相同：只显示一次、只存散列、不进备份、只有创建账户的人能生成。换掉一个不影响另一个。
4. **默认给位置。** AI 读到的内容会发给它的服务商，所以那边默认不给；Home Assistant 在自己家里，到家、离家的自动化就靠位置。不想给可以关。
5. **只读。** 没有控制车辆的入口，也没有“立即刷新”，免得自动化把读取变得很频繁。
6. **插件放在单独的仓库** [ha-nio-mate](https://github.com/icekale/ha-nio-mate)，因为 HACS 一个仓库只能装一个插件。卡片随插件一起提供，样子和 Mac 小组件一致。
7. **MQTT 一起补齐**：胎压、胎温、续航达成率、预计充满时间、车图，以及图标和小数位数。只增加字段，`schema_version` 不变。

## 影响

- `car_state` 增加字段，两种接法同时有；删除或改名对两边都是破坏性变更。
- 只有 Docker 版能直接连接。Mac 应用只回答本机，要接入时用 MQTT。
- 没有实车图的车显示车型图，两种接法都一样。
- MQTT 的实体名称没有改，仍叫「标准续航」「实际续航」；插件里和页面一致，叫「CLTC 续航」「实估续航」。
