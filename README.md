# 武汉麻将 · 口口番

四人单副规则引擎，提供 Rust 库和标准输入输出上的 JSON Lines 协议。支持玩家分视角操作、指定种子或牌墙、回放分支和不完全信息分析。对局进程由可信上层程序控制，玩家界面和网络服务由上层实现。

[引擎设计](docs/引擎设计.md) · [协议与示例](docs/JSON-Lines-协议.md) · [规则用例 v0.4](武汉麻将口口番-规则用例.md)

## 快速试用

在仓库根目录用支持 Rust 2024 edition 和 let chains 的工具链（Rust 1.88 或以上）运行。

```sh
cargo build --locked --release
./target/release/wuhan-mahjong play < examples/play.jsonl
./target/release/wuhan-mahjong study < examples/study.jsonl
```

- [对战示例](examples/play.jsonl) 用种子 `"42"` 开局。A 首打 `4w`，三家过，B 摸到 `3z`。对比最后两行响应，公开事件隐藏新摸到的牌，B 的视角显示它。
- [研究示例](examples/study.jsonl) 无需开局。依次演示皮癞映射、下雨信息不足、统计未见牌、分来源听牌、杠上花判和、内置用例。请求 `a2` 中 A 听 `4t`，B 点炮时对 D 只有 5 番，D 点炮时三家都达到 6 番。

交互调用可直接运行 `cargo run --quiet --locked -- study`，每次输入一行 JSON，按回车读取响应。例如下面两行分别查询翻红中的映射、运行五个已收录的用例。

```jsonl
{"v":1,"id":"1","method":"rules.tiles","params":{"indicator":"5z"}}
{"v":1,"id":"2","method":"case.run","params":{"ids":["M01","M02","B12","T03","T04"]}}
```

也可以在 Rust 中用 `wuhan_mahjong::Engine::play()` 或 `Engine::study()` 创建进程内实例，调用 `request(serde_json::Value)` 或 `line(&[u8])`。

## 上层如何驱动一副牌

1. 每副创建独立的 `play` 实例，调用 `game.create`。真人对战建议用 `{"kind":"random"}`，固定种子和指定牌墙适合研究。
2. 用 `game.view` 读取每个座位的 `position` 和 `legal_actions`，绑定玩家身份后只发送对应视角。禁止玩家直接访问进程。上层决定是否用同一份 `position` 请求算牌辅助。
3. 单人阶段用 `game.act`。舍牌或加杠后的响应阶段收集另外三家意图，用 `game.resolve` 一次提交。无响应填 `pass`。需要补位时可以先查询 `game.random_action`。
4. 每次写入使用最新的 `expect_rev`，同一命令重试时保持相同的 `id` 和内容。终局从 `outcome` 读取四家净分、下一庄和上一副金顶信息。分值保留分子分母。
5. 上层负责持久化。完整牌谱含手牌、种子和牌墙，只有研究进程或已终局的可信上层能导出。在新的 `study` 进程中调用 `replay.load`，指定 `until_rev` 可从该版本继续推演。

## 规则回归

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

`case.list` 收录的 **225 个编号均可执行**，共 304 个子例。[首批数据](cases/regression.jsonl) 覆盖 128 个编号，[新增数据](cases/scenarios.jsonl) 覆盖另 97 个编号。同一编号下的所有子例都通过才算通过。见[核对记录与已确认裁定](cases/规则核对.md)。

| 已接入的编号 | 检查内容 |
| --- | --- |
| P01–P34 | 34 种指示牌映射 |
| F01–F07、K01–K24 | 发牌、首打、吃碰杠、补牌与开口 |
| L01–L17 | 癞子的替代范围、面子和 258 将 |
| H01–H20、B01–B18、G01–G13 | 整手判和、软硬、大和、将牌及全求人牌型 |
| S01–S23、T01–T07 | 起和门槛、逐家番数和分值 |
| M01–M17 | 番数明细、倍数、金顶、七皮十杠、推金和三阳 |
| W01–W14 | 同时响应、截和、抢杠、过牌与误报 |
| R01–R22 | 下雨、承包、陪包、全将豁免和精确分摊 |
| E01–E09 | 海底、荒庄、轮庄与下一副开局 |

在 `study` 模式按编号复查，或运行 `cargo test --locked --test protocol built_in_cases` 检查整个目录。

```jsonl
{"v":1,"id":"review","method":"case.run","params":{"ids":["K22","W04","M16","E02"]}}
```

每行数据含 `id/method/params/expect`。局部题可指定对手暗杠组数补足番数。需要真实行牌的题在独立牌局里执行。内置数据随程序编译，临时研究也可以直接调用 `case.run` 传入只读内联用例。

## 首版边界

- 未知牌不自动补全。未见张数是牌墙可用张数的上界。局面与历史检验只覆盖可核实的局部条件，不能证明所有隐藏牌都存在一致的分配。
- 下雨、全求人豁免等责任需要当时的手牌或行牌记录。独立分析缺少依据时保留 `missing` 和空结算。推金计入庄家番，不计硬和。全桌每两家都满 6 番后才解除义务。轮到出牌时始终可以打特殊牌不补，墙余 13 张时不得补牌。承包和陪包另行判定，见设计第 7 节。
- 单副为单位。跨副累计分、超时及改报策略、裁判处罚由上层负责。当前没有图形客户端、联网服务或策略 AI。
