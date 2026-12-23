# 武汉麻将口口番 · JSON Lines 协议

**实现版 v0.1.0** · 协议版本 `v=1` · 规则集 `wuhan-2025-v0.4`

[引擎设计](引擎设计.md) · [规则用例](武汉麻将口口番-规则用例.md)

真人对战从第 3、4 节开始。手工录入一副打到一半的牌，可以直接看第 5、6 节，不需要先启动对局。下文以 `jsonl` 标记实际逐行报文，请求在前、响应在后。表格中的 `?` 表示字段可省略，实际字段名不带问号。

## 1. 通信约定

- 进程从 stdin 读请求，向 stdout 写响应。UTF-8，每行一个 JSON 对象，输出以 LF 结束并立即刷新。日志只写 stderr，日志不打印种子、牌墙和手牌。收到 EOF 后退出。
- 一次请求恰有一次响应，按输入顺序处理。首版不主动推送。上层在成功操作后用 `game.view` 或 `game.events` 读取各自视角。
- 请求含 `v`、`id`、`method`、`params`。版本为整数，`id` 为进程内唯一的非空字符串，`params` 为对象。响应回显 `v`、`id`，并且只含 `result` 或 `error` 之一。行无法解析时用 `id:null`，下一行仍可处理。
- 未声明的请求字段、重复键、非法枚举按输入错误处理。客户端应容忍新增的响应字段。改变已有字段含义须升协议版本。规则版本、洗牌版本和牌谱版本独立保存。
- 同一进程中改变对局的请求按 `id` 去重，先查缓存。原样重发直接返回原响应，不再检查版本。复用同一写请求编号但更换内容返回 `ID_CONFLICT`。更正错误或刷新局面后用新编号。重启后用牌谱恢复，不能依赖原进程的缓存。

### 1.1 角色和状态

一个进程接受一名可信上层调用方。启动时选定 `play`（默认）或 `study`，不能用请求切换。上层认证玩家、绑定座位、决定展示哪些辅助结果。不要把 stdin 或未过滤的响应直接转发给玩家。

| 方法 | 用途 | 可用范围 |
| --- | --- | --- |
| `engine.info`、`rules.defaults`、`rules.tiles` | 协议能力、默认规则、牌面映射 | 两种模式，无需对局 |
| `game.create`、`game.view`、`game.events` | 开局、按视角读取 | 两种模式 |
| `game.act`、`game.resolve` | 单人行动、一次裁决三家响应 | 两种模式，仅上层写入 |
| `game.random_action` | 为指定座位抽取一个合法动作，供补位和测试 | 两种模式，只读该座位的动作列表 |
| [`ai.decide`、`ai.evaluate`](#ai) | 取策略动作或查看候选分布，支持 L0 至 L5 | 两种模式，只读。独立评估无需开局 |
| [`ai.simulate`](#simulation) | 从本人视角采样未知牌，按配对模拟的平均净分排序 | 仅研究模式，只读。可用独立局面 |
| `validate.position`、`validate.history` | 校验局面或事件 | 两种模式，只读请求内的数据 |
| `analysis.counts`、`analysis.waits`、`analysis.discards`、`analysis.hu`、`analysis.shanten` | 算牌、分来源听牌、舍牌比较、判和解释、向听数与进张 | 两种模式，只读请求内的数据 |
| `replay.export` | 导出指定视角的记录 | 完整记录只允许运行在研究模式或已终局的可信上层取得 |
| `replay.load`、`case.list`、`case.run` | 还原、分支和回归测试 | 仅研究模式 |
| [`arena.decide`](#arena) | 复算已知对手等级的离线候选 | 仅研究模式，只读 |
| [`research.payoffs`、`research.self_play`、`research.branch`、`research.defense`](#research) | 条件结算、L5 内战和同局面配对分支 | 仅研究模式，无需开局，只读 |
| [`arena.run`](#arena) | 四家 AI 单副或一风配对评测 | 仅研究模式，无需开局，保持当前对局不变 |

```jsonl
{"v":1,"id":"i1","method":"engine.info","params":{}}
{"v":1,"id":"i1","result":{"mode":"study","protocol":1,"rulesets":["wuhan-2025-v0.4"],"shuffle":["chacha20-fy-v1"],"replay_version":6}}
{"v":1,"id":"r1","method":"rules.defaults","params":{}}
{"id":"r1","result":{"rules":{"closed_by_openings_only":false,"dealer_continues":false,"gang_shang_hua_zi_mo":true,"guo_shui":"all","hai_di_zi_mo":true,"interim_multiplier":"none","lai_allow_over_four":false,"peng_peng_all_wait":"shape","pi_fan":1,"qi_pi_red":true,"qiang_gang_fan":"dian_pao","quan_qiu_ren_da_hu":true,"stack_multipliers":true,"tui_jin_dealer":true,"tui_jin_liability":"any_retained","tui_jin_repair":true,"tui_jin_stop_hu":false,"xia_yu_duration":"every_turn","xia_yu_tiles":"ordinary"},"ruleset":"wuhan-2025-v0.4"},"v":1}
```

### 1.2 并发与重试

`game_id` 是上层给一副牌分配的非空字符串。创建成功时 `rev=0`。每条成功的 `game.act` 或 `game.resolve` 使 `rev` 加 1，包括自动摸牌和结算在内。写请求必须带 `game_id`、`expect_rev`。不匹配时返回 `STALE_REV` 并给出当前版本。读请求和错误不推进状态。

一个进程仅创建或加载一副。新副、分支用新进程和新 `game_id`。上层应串行提交写操作，响应窗口内保留三家意图直到一并送交引擎。不能用 B 的提交改变 C 正在响应的局面。

## 2. 牌码与术语

### 2.1 牌面

每张实牌用一个区分大小写的双字符字符串表示。正则为 `^(?:[1-9][wbt]|[1-7]z)$`。多张牌用数组，允许重复。按万、饼、条、字，各组数字升序排列，牌墙、舍牌和历史事件保留原顺序。

| 花色 | 牌码 | 含义 |
| --- | --- | --- |
| 万子 | `1w`–`9w` | 一万至九万 |
| 饼子（筒子） | `1b`–`9b` | 一饼至九饼 |
| 条子 | `1t`–`9t` | 一条至九条 |
| 字牌 | `1z`、`2z`、`3z`、`4z`、`5z`、`6z`、`7z` | **东、南、西、北、中、发、白** |

不要沿用日麻字牌顺序。`5z` 永远表示红中。手牌和动作均传本来的牌码。举例来说，癞子 `5b` 代 `8w` 时手牌仍写 `"5b"`，代牌解释另记 `{"tile":"5b","as":"8w"}`。不接受 `123w`、`0b`、`8z`、`pi`、`lai`、`?` 作为单张牌。

### 2.2 皮、癞、番、口

| 字段 | 类型 | 解释 |
| --- | --- | --- |
| `indicator` | 牌码 | 单独亮出的癞子指示牌，计入已见实牌一次 |
| `pi` | 牌码数组 | 本副所有皮子**牌面**，包含固定皮子红中。按牌码顺序排列，不能据数组长度推算实牌张数 |
| `lai` | 牌码 | 本副唯一癞子牌面 |
| `fan` | 非负整数 | 一笔番数。逐家合计用 `fan_by_seat`，未乘倍数 |
| `opened` | 布尔值 | 是否已开口。仅有暗杠或单张杠时为 `false` |
| `open_meld_count` | 非负整数 | 开口组数。吃、碰、点杠各增加一组。加杠沿用原碰，暗杠和单张杠不增加组数 |

“口”保留术语 `kou`，本版协议不单独传输口数。研究时可根据牌组和动作记录区分点杠、碰后加杠和暗杠。前两者均为 1 口 2 番，暗杠为 0 口 2 番。起和门槛按逐家 `fan` 判断。

`rules.tiles` 只需要 `indicator`。数牌按同花色 1 至 9 循环。字牌定皮癞按东、南、西、北、发、白循环，翻中与翻北的映射相同。映射不改变顺子的合法范围。

```jsonl
{"v":1,"id":"p04","method":"rules.tiles","params":{"indicator":"4b"}}
{"v":1,"id":"p04","result":{"indicator":"4b","pi":["3b","4b","5z"],"lai":"5b"}}
{"v":1,"id":"p10","method":"rules.tiles","params":{"indicator":"1w"}}
{"v":1,"id":"p10","result":{"indicator":"1w","pi":["1w","9w","5z"],"lai":"2w"}}
{"v":1,"id":"p31","method":"rules.tiles","params":{"indicator":"4z"}}
{"v":1,"id":"p31","result":{"indicator":"4z","pi":["3z","4z","5z"],"lai":"6z"}}
{"v":1,"id":"p34","method":"rules.tiles","params":{"indicator":"5z"}}
{"v":1,"id":"p34","result":{"indicator":"5z","pi":["3z","4z","5z"],"lai":"6z"}}
```

P31 中北风可用 3 张、红中 4 张。P34 中北风可用 4 张、红中 3 张。两个结果的 `pi` 一样，被指示牌占用的实牌不同。

### 2.3 和牌与其他术语

通用操作用英文，麻将专用词优先用不带声调的拼音，多音节用下划线分词。和牌的“和”读 hú，协议统一写作 `hu`，包括动作、方法、返回字段、番种和终局类型。中文规则说明沿用“和牌、点炮、开口”。

| 含义 | 协议表示 |
| --- | --- |
| 座位、庄家 | `seat`、`dealer`，取 `A`、`B`、`C`、`D`，逆时针循环。座位和字牌分别编码 |
| 和牌、普通自摸、点炮、抢杠 | 动作 `hu`，来源 `zi_mo`、`dian_pao`、`qiang_gang` |
| 杠后补牌自摸、海底自摸 | 来源 `gang_shang_hua`、`hai_di`，默认各另计自摸 1 番，分别受 `gang_shang_hua_zi_mo`、`hai_di_zi_mo` 控制 |
| 小和、大和、硬和、软和 | `size` 为 `xiao_hu` 或 `da_hu`，`hard` 为布尔值 |
| 番种 | `patterns` 数组，可取 `peng_peng_hu`、`qing_yi_se`、`feng_yi_se`、`jiang_yi_se`、`qiang_gang`、`gang_shang_hua`、`hai_di` |
| 金顶、承包、陪包、下雨、推金 | `jin_ding`、`cheng_bao`、`pei_bao`、`xia_yu`、`tui_jin` |
| 七皮、十杠、荒庄 | `qi_pi`、`shi_gang`、`huang_zhuang` |

## 3. 创建一副牌

`game.create` 必填 `game_id`、`ruleset`、`dealer`、`setup`。可选 `previous_jin_ding` 为上一副金顶和牌者的座位，首副或上副无金顶和牌者时为 `null`，创建时默认 `null`。累计分由上层维护。

可选 `params.rules` 用具名字段覆盖本副默认值。`rules.defaults` 返回全部 19 项及规则集标识。完整取值见[规则配置](规则配置.md)。配置在创建时确定，后续动作不能修改。`game.view` 会在所有视角的 `position.rules` 中返回完整配置。

| `setup.kind` | 附加字段 | 语义 |
| --- | --- | --- |
| `random` | 无 | 引擎生成私有种子，按所选规则集的默认算法开局 |
| `seeded` | `seed`、`shuffle` | 固定种子。种子使用无前导零的十进制字符串，含 `"0"`，范围为无符号 256 位，避免 JSON 数值精度丢失 |
| `wall` | `wall`、`dice` | 136 张逻辑牌序，每种正好 4 张。骰子为两个 1 至 6 的整数，记录开牌信息，不再切牌 |

发完 53 张起始手牌（庄家 14 张，闲家各 13 张）后立即亮出第 54 张牌。`game.create` 在 `rev=0` 返回 `indicator,pi,lai`，四家及公开视角同时可见。此时庄家直接进入 `turn`，无需先出牌或额外摸牌。

**一条固定种子请求**。响应不回传种子。

```jsonl
{"v":1,"id":"s1","method":"game.create","params":{"game_id":"experiment-42","ruleset":"wuhan-2025-v0.4","dealer":"A","rules":{"guo_shui":"same_tile","pi_fan":0},"setup":{"kind":"seeded","seed":"42","shuffle":"chacha20-fy-v1"}}}
{"v":1,"id":"s1","result":{"game_id":"experiment-42","rev":0,"phase":"turn","actor":"A","wall_left":82,"indicator":"7z","pi":["5z","6z","7z"],"lai":"1z"}}
```

### 3.1 复现约定

`chacha20-fy-v1` 把种子写为 32 字节小端密钥，用 ChaCha20 生成字节流，96 位 nonce 全零，初始块计数器为 0。按小端顺序读无符号 32 位数。取小于 `n` 的均匀整数时，丢弃所有不小于 `floor(2^32 / n) × n` 的值，首次接受的值对 `n` 取余。

先取两次 `n=6` 各加 1 作为骰子。按第 2 节牌序，每种连续四张，构成初始数组。对 `i=135` 递减至 `1`，用 `n=i+1` 取下标 `j`，交换 `i,j`。洗牌结果直接作为**从开牌点起算的逻辑牌墙**。首版不模拟四面物理码墩，骰子用于记录和展示。测试中固定了两组完整牌墙。种子 `"0"` 的骰子为 1、1，指示牌为 `1t`。种子 `"42"` 的骰子为 6、2，指示牌为 `7z`。

下标从 0 开始，座位从庄家起逆时针编号 0–3。

| 下标 | 用途 |
| --- | --- |
| 0–47 | 每轮各家依序取 4 张，共 3 轮 |
| 48、52 | 庄家再取两张 |
| 49、50、51 | 下家、对家、上家各取一张 |
| 53 | 癞子指示牌，发完起始手牌立即公开，单独计入已见牌 |
| 54–135 | 余 82 张。正常摸牌从 54 递增，补牌从 135 递减，海底按 E01–E06 停止 |

### 3.2 读取局面和事件

`game.view` 传 `game_id` 和 `viewer`。后者取 `public` 或一个座位。结果含 `game_id`、`rev`、`position`（第 5 节），座位视角另含 `legal_actions` 数组，仅列本人的合法动作。无行动权返回空数组。公开视角没有此字段。原始手牌和动作列表只发给对应玩家。

`game.random_action` 传 `game_id,expect_rev,seat,bot_seed`。补位种子与牌墙种子格式相同，但必须独立生成。返回 `{rev,action}`，无行动权时 `action:null`。同版本、同座位、同补位种子的结果固定。由上层把动作交给 `game.act` 或并入 `game.resolve`，单独查询不改变状态。

`game.events` 传 `game_id`、`viewer`、`after_rev`，返回 `{game_id,rev,events}`。取版本严格大于 `after_rev` 的可见事件，传 `-1` 从开局读取。每个事件有 `rev`、`type`，同版本内按数组顺序执行。调用方保存响应的 `rev` 作游标。重复读取不推进牌局。

| 主要事件 `type` | 附带信息 |
| --- | --- |
| `started` | `dealer,dice,wall_left`，座位视角另有自己的 `hand` |
| `indicator` | `indicator,pi,lai`，紧随 `started`，同为 `rev=0`，每副只产生一次 |
| `draw` | `seat,source,wall_left`，来源为 `normal`、`replacement`、`hai_di`，仅本人另见 `tile` |
| `discard`、`jia_gang_pending` | `seat,tile`，后者暂未升级原碰 |
| `meld`、`dan_gang` | `seat,meld` 或 `seat,tile,replace`。加杠更新原碰，暗杠按视角隐藏牌面 |
| `window_closed` | `chosen` 为胜出的 `{seat,action}` 或 `null`，不公开落选意图 |
| `settled`、`ended` | 分别携带 `entry` 和 `outcome`，终局另含各家亮出的 `hands` |

<a id="ai"></a>
### 3.3 策略决策和评价

[完整调用示例](../examples/ai.jsonl) 可在 `play` 或 `study` 中运行。两个方法都不修改牌局或牌谱。候选和理由属于指定座位的私有信息，响应窗口内由可信上层分别查询，再按第 4 节统一提交。

| 方法 | 必填字段 | 可选字段 | 返回 |
| --- | --- | --- | --- |
| `ai.decide` | `game_id,expect_rev,seat,profile,bot_seed` | `explain` 默认 false，`wind` | `rev,seat,action`，开启解释时附 `evaluation` |
| `ai.evaluate` 对局 | 同上 | `wind` | 全部合法动作的评价，`scope:"all"` |
| `ai.evaluate` 独立 | `position,actions,profile,bot_seed` | `rev` 默认 0、本人可见的 `events`、`wind` | 仅比较给定动作，`scope:"subset"`，不抽取动作 |

`profile` 传 `{"level":0}` 选择完全随机，传 `{"level":1}` 选择基础随机，传 `{"level":2}` 选择初级 AI，传 `{"level":3}` 选择中级 AI，传 `{"level":4}` 选择高级 AI，传 `{"level":5}` 选择对手建模。可选的 `strategy` 对 L0 为 `uniform`，L1 为 `basic`，L2 和 L3 均为 `heuristic`，L4 为 `monte_carlo`，L5 为 `personalized`。L0 至 L3 的 `version` 为 1，L5 支持 1 至 5，默认 1。L4 支持 1 至 9。L4 省略版本时使用第 4 版，第 5 至 9 版的分家模拟需要显式指定版本。不支持的策略、参数或组合返回 `INVALID_PARAMS`。`bot_seed` 与 `game.random_action` 的十进制种子格式一致。L0 在同一局面、座位和种子下与它选择相同。L0 至 L3 评价时只校验种子。L4、L5 按机器人种子、座位和 `rev` 派生采样流。相同输入下，先查评价或开关解释都不改变决策。

**本人风格**由 `profile.style` 指定，默认均衡 `balanced`。L3 至 L5 还支持进攻 `aggressive`、防守 `defensive`、做大牌 `big_hand`。它作用于本人的候选评分、吃碰后续舍牌和搜索入围顺序。吃碰意愿的额外分值用 `CLAIM_PREFERENCE` 标明。每家可分别设置，存档保留完整配置。L5 第 2 至 5 版在模拟中按公开证据估计他家的风格，不能用实局对手的预设代替推断。参见[风格对照请求](../examples/l5-styles.jsonl)。

全求人计番与承包分别处理。四组明开、单钓点炮和时默认在 `patterns` 和 `items` 中列出 `quan_qiu_ren`。按自摸计的抢杠及其他自摸没有全求人。关闭 `quan_qiu_ren_da_hu` 只取消该番种。全求人本身不放宽将牌限制。仅点炮张为二五八时检查出牌前全将豁免，按点炮算的抢杠同理。若独立分析缺少当时手牌，`missing` 中的 `quan_qiu_ren_exemption` 表示豁免未知。这个名称仅用于缺失提示和旧谱兼容，新局不接受该配置。抢杠和全求人同时触发时，`liability` 同一座位可有两条原因，实际按一人分摊。详见[规则配置](规则配置.md)。

第 6 版起，清一色第四口仍同色，履行当次下雨义务的普通二五八点炮时，和牌结算项增加 `rain_exempt`，值为点炮座位。该座位不列入本次 `quan_qiu_ren` 承包，其他责任和计番不变。第三口供牌者、时限已过或加杠被抢均不适用。L3 至 L5 的 `RAIN_EXEMPTION` 表示对相应清一色单钓者的全求人承包可豁免，仍可能点炮。

**一风积分**通过可选的 `wind` 对象传入。独立评估与实局决策都使用**当前决策时刻**的积分。参见[相同手牌的三组请求](../examples/l4-placement.jsonl)。

- `rotations` 是已交庄次数，整数 0 至 15。连庄不增加，末庄填 15。
- `scores` 是 A、B、C、D 四家的累计净分，包含本副已结算的七皮与十杠。每项为 `{num,den}`，分母为 1、2、3 或 6，四家之和为零。每家绝对值最多 10¹² 个六分之一分。格式或范围错误返回 `INVALID_PARAMS`。
- L4 第 6 至 9 版和 L5 可选 `wind.form`。其 `hands` 为已记录的副数，取 1 至 1000000。另一个必填字段 `logits` 为 A、B、C、D 顺序的四个整数对，每对分别记录相对 L3 的 L1、L2 对数几率，按 16 倍缩放，取 −96 至 96。可选 `logits_v8` 使用相同格式和范围，L4 第 8、9 版和 L5 读取。两份历史分别累积，相同时省略 `logits_v8`。缺少该字段时L4 第 8、9 版和 L5 沿用 `logits`。只能依据本风此前已结束各副的公开行为生成，具体算法见[行为摘要](AI设计.md#strength-results)。整风评测与 Web 自动维护。独立复算可直接使用 `first_difference.wind`，省略摘要时只参考本副。L4 前 5 版和无法记住完整牌河前缀的配置忽略摘要。
- L5 可额外读取 `wind.form.personal`，结构为 `{hands,seats}`。其中 `hands` 为有个人记录的副数，取 1 至 `form.hands`。旧档中未记录的副不计入。按 A、B、C、D 顺序给出四项 `seats`，每项必填五个非负整数。吃记为 `chi`，碰、点杠和加杠合计为 `peng`，一组只计一次。未被认领的牌河张数为 `discards`，其中幺九和字牌合计为 `outer`，二五八为 `jiang`。每家 `chi + peng ≤ 4 × hands`，`outer + jiang ≤ discards ≤ 136 × hands`。不得混入实际等级、手牌或响应意向。
- `wind` 只供这一次决策使用，不写入牌局。独立牌谱没有整风历史，复算时应提供同一版本的公开积分。L4 第 4 至 9 版和 L5 缺少 `wind` 时不做名次评价。前 3 版忽略合法的积分输入。该字段不改变合法动作、暗手采样和实际结算。

**感知设置**通过 `profile.perception` 传入。`{"level":2,"perception":{"level":1}}` 表示 L2 策略、M1 感知。内层 `level` 支持整数 0 至 4，见[感知预设](AI设计.md#perception)。也可以省略内层 `level`，按下表自定义，未提供的维度采用 M4。预设与自定义字段不能混用。

| 自定义字段 | 可选值与计算方式 |
| --- | --- |
| `discard_count` | `exact` 准确统计，`recent` 每家仅最近一张，`approximate` 每家最近三张加上更早弃牌全桌每种一张，`none` 忽略历史弃牌 |
| `discard_owner_memory` | 每家最近多少张仍知归属。设为 0 且准确统计时，全桌弃牌进入匿名池 |
| `discard_order_memory` | 已保留归属的牌中，每家最近多少张仍知先后 |
| `meld_source_memory` | 每家最近多少次开口仍知供牌者 |
| `wall` | `{"mode":"exact"}`、`{"mode":"bucket","size":10}`、`{"mode":"stage"}` 或 `{"mode":"unknown"}`。分档宽度为 2 至 82 的整数 |

三个记忆窗口均接受 0 至 255 的整数或 `null`（无限）。完整感知省略 `perception`，保持旧协议和存档格式。有限感知将配置展开，评价附带 `observation`。其中 `rivers` 按座位分别列出无序的 `unordered` 和有序的 `recent`，`anonymous` 为失去归属的牌，三部分互不重复计数。`meld_sources` 按各家开口顺序列出来源，遗忘或缺失记作 `null`。`wall` 给出精确 `left`、分档 `min,max`（含两端）、阶段 `stage`（`early,middle,late,last`）或 `mode:"unknown"`。

候选验证使用过滤前的证据。有限感知下，`unseen_total` 和补牌估值按记住的实牌计算，非精确墙余时 `replacement.wall_after` 为 `null`。参见[三种记忆的同局面对照](../examples/perception.jsonl)。

评价含 `rev,seat,profile,scope,status,candidates`，其中 `profile` 是完整生效配置。正常时 `status:"ok"`。候选按输入顺序保留原 `action`、选中概率 `probability`、原因码数组 `reasons` 和评分 `score`。随机策略和无需评分的决策返回 `score:null`。非空集合中概率之和为 1。没有行动权时返回空数组，决策为 `null`。只有过可选时决策为 `{"type":"pass"}`。对局版本过期返回 `STALE_REV`。

- L0 全部等概率，理由为 `UNIFORM`。
- L1 唯一选项为 `ONLY_ACTION`。多选时有和必和，报和为 `WIN`，被排除的动作为 `SKIP_FOR_WIN`。不能和时，响应窗口按 `RANDOM_RESPONSE` 等概率选择。
- L1 行牌按 `REPLACE_PI` 补皮、`PUSH_PI` 推金、`RAIN` 下雨、`PLAY_PI` 打皮、`ORDINARY` 普通动作、`KEEP_LAI` 尽量留癞的顺序，取最优一档等概率选择，其余概率为零。
- L2 有和必和，`WIN` 候选附带 `win` 判和解释，其余记作 `SKIP_FOR_WIN`。只能过时记作 `ONLY_ACTION`。其他局面按[评分规则](AI设计.md#l2)比较，入选项按权重抽取，落选项保留评分并标记 `BELOW_CUTOFF`。选中概率仅描述策略抽样。
- L3 同样优先和牌，只有过时直接过。评分后选择第一项最高分动作，概率为 1。其他动作概率为 0，保留解释。详见 [L3 评分与攻防](AI设计.md#l3)和[可执行示例](../examples/l3.jsonl)。
- [L4 和 L5](#l4) 先按 L3 评分筛选，再用配对模拟决定是否改选。最终选择的概率为 1。

L2 至 L5 有评分时还会返回以下字段，见[可执行示例](../examples/ai.jsonl)。

| 字段 | 含义 |
| --- | --- |
| `terms[]` | 每项含 `code,value,weight,points`。原始量乘权重后四舍五入，贡献值之和为 `score` |
| `facts.shanten,special_shanten,openings,fixed_fan` | 舍牌后、补牌前或过牌保留原手牌时的普通及特殊向听数、开口数与公开番数 |
| `facts.improvements,unseen_total,live_waits` | 普通进张中仍未见的牌面与张数 `{tile,unseen}`、张数总和、至少一种普通来源可和的未见张数。末项只在零向听且能确定时返回数值 |
| `facts.follow_up` | 吃碰生效后用于估值的最佳后续动作，其余为 `null`。实际行动需重新决策 |
| `facts.replacement` | 需要补牌时含未见总数 `pool`、可缩短普通正向听数的张数 `improving`、可立即杠上花的张数 `winning`（未知为 `null`）、补后墙余 `wall_after`。两类张数可能重叠，未见总数包含他家暗牌。其余动作此字段为 `null` |
| `facts.missing` | 未提供或不完整的公开信息。按已知信息统计，未见张数仅为上界 |
| `facts.tactics.routes` | L3 至 L5。与向听分析相同的 258 将、碰碰和、清一色等路线距离 |
| `facts.tactics.waits[]` | L3 至 L5。普通零向听时，每种未见进张一项，含 `tile,unseen,by_source`。每个来源按判和器给出 `can_hu`、可判定的番种和逐家番数。能计番时附 `shortfall_by_seat`，即各家距 6 番的缺口。可和时附和牌所得 `win_gain`，结算依据不足为 `null`。补牌估计另见 `replacement` |
| `facts.tactics.hard_draw_shortfall` | L3 至 L5。假设为小和硬自摸，各对手距 6 番的缺口，无法计算的项为 `null`。实际来牌看分来源判断 |
| `facts.tactics.stance,threats` | L3 至 L5。攻防取向 `attack,balanced,defend`。按已开口对手给出同门信号、记得的同牌弃牌、第三口供牌风险、全求人承包风险、帮对手补番及 `risk_points`。四口明示且有舍牌或加杠时，`possible_win:false` 表示已排除该家和这张牌，`true` 表示仍有可能，未检查为 `null`。风险评分不代表真实过水状态、概率或扣款 |

独立评估用 `position.viewer` 指定本人，按当前阶段填写 `actor` 或 `pending`，手牌与牌组要求见第 5 节。`actions` 是非空、无重复的动作列表，仅在其中归一化。禁止混入对局参数、他家暗杠牌面、私有摸牌和未公开的响应。可见历史以当前局面为终点，显式传 `rev` 时不接受之后的事件。当前策略可使用局面、候选与显式传入的比赛摘要，不从事件历史补全未知信息。非法候选返回 `INVALID_PARAMS`，局面矛盾按校验接口报错。缺少关键证据时返回 `status:"unknown"`、`missing` 和空候选列表。例如准备补牌时需要 `wall_left`，L2 至 L5 在吃碰后可补牌或留皮责任取决于墙余时也需要该字段。

<a id="l4"></a>
#### L4 与 L5 的预算与决策依据

L5 v1 和 v2 沿用 L4 第 9 版的预算、候选、持牌推断、分家模拟、攻防复核和比赛评价。下文第 9 版的字段及限制均适用于 L5，另增加 [个人打法](AI设计.md#personal)。[六个请求示例](../examples/l5.jsonl)可复算两处决策分歧。

L5 v3 继承 v2 的对手估计，另用[武汉策略](AI设计.md#wuhan)决定初选、入围动作和本人续局。下文第 9 版的攻防、改选复核与名次评价在 v3 至 v5 中均以 `search.baseline` 为初选。涉及首次开口、投皮或打癞的配对比较跑满组数。存在能履行推金和下雨义务的动作时，标有 `RETAIN_PI_RISK` 或 `MISS_RAIN` 的动作仍列在候选中，但不参与模拟。筛选后只剩一项时直接选取，`search.candidates=1`，组数和分支数均为 0，无收益估计。见[同局面示例](../examples/l5-wuhan.jsonl)。

L5 v4 在 v3 的初筛上比较[大和路线](AI设计.md#routes)。吃碰按 `facts.follow_up` 的计划推演，保留原 L3 分数和候选动作。若路线调整改变了初选，配对比较跑满组数。新增的初筛分只影响排序，模拟仍按实际结算计算净分。见[十二个单步请求](../examples/l5-routes.jsonl)。

L5 v5 在 v4 初选为普通舍牌时对同向听候选比较[门子与二阶进张](AI设计.md#efficiency)。用[东家两次舍牌](../examples/l5-efficiency.jsonl)复算。初筛分不改变原有 `score`、进张明细和模拟净分。

L4 和 L5 接受可选的 `profile.budget` 对象。传 `{"level":4,"budget":{"samples":4}}` 只改组数，其余字段采用默认值。响应和牌桌存档会展开预算。三项均为整数，乘积不得超过 32768。

| 字段 | 默认 | 范围 | 含义 |
| --- | ---: | --- | --- |
| `candidates` | 3 | 2 至 5 | 模拟动作数上限。默认按 L3 分数入围。多选响应始终保留「过」作为对照 |
| `samples` | 8 | 2 至 64 | 配对样本组数，第 7 至 9 版为组数上限。每组用相同的假设起点试完各动作 |
| `max_steps` | 256 | 1 至 256 | 每个分支的步数上限，含指定的第一步 |

有和必和，只有一个动作时直接选择。这些情况和没有行动权时省略 `search`。其他情况下，评价在 L3 字段之外增加以下信息。

| 字段 | 含义 |
| --- | --- |
| `search.baseline,leader,compared_to` | 初选动作、模拟平均净分最高的动作和它的比较对象。优先与初选比较，第一名就是初选时与第二名比较。除 L5 v3 至 v5 外初选为 L3 首选 |
| `search.l3_baseline?` | L5 v3 至 v5 建好采样器后提供，保留未经武汉策略调整的 L3 首选，步数耗尽回退到该动作 |
| `search.v3_baseline?` | L5 v4、v5 在调整大和路线之前的 v3 初选，v3 完成模拟后可能另有选择 |
| `search.v4_baseline?` | v5 保留的 v4 初选，尚未比较门子质量或进行模拟 |
| `candidates[].wuhan?` | L5 v3 至 v5 进行初筛时提供。`route` 为 `draw_pi,stop_pi,hold_pi`（投皮补、不补、扣皮）、`draw_lai,stop_lai,hold_lai`（打癞补、不补、留癞）或 `open,claim,pass,kong,discard`。`pi_left,lai_left` 为处理后的皮子、癞子数量，吃碰计入 `facts.follow_up`，尚未补牌 |
| `wuhan.thresholds` | 假设普通小和，`hard_draw,soft_draw` 分别为硬、软自摸逐家番数，`six_gap,gold_gap` 为硬自摸最低一家的六番与十番缺口。`hard_discard_sources,soft_discard_sources` 列出由哪家点炮时三家均够六番。只看番数，不能据此确认可和 |
| `wuhan.exposure` | 按已开口对手分组。假设该家硬自摸小和，本人应付分数有变化时列出 `before,after`。未达起和线记 0，计公开倍率，未考虑承包转移 |
| `wuhan.priority` | 初筛分，等于原 `score` 加上 `opening_adjustment,fan_adjustment,exposure_adjustment,lai_adjustment`，v4 起加 `big_hand.adjustment`，v5 还加 `efficiency.adjustment`。不加到模拟净分 |
| `wuhan.big_hand.paths[]` | v4、v5。`pattern` 为 `peng_peng_hu,qing_wan,qing_bing,qing_tiao,jiang_yi_se,feng_yi_se` 之一。列出接近成牌的路线，按单条估值 `value` 降序。`shanten` 为该牌型向听数，`unseen` 为过滤记忆后的未见进张，含他家暗牌 |
| `wuhan.big_hand.paths[].live` | 已开口且该牌型零向听时，至少有一种来源可和且裁判计入此牌型的未见张数。同一张不因来源多而累加。`0` 表示没有确认可和的牌，其他阶段为 `null` |
| `wuhan.big_hand.lost` | 与过牌比较，无过牌时与 v3 初选比较。列出因固定牌组而无法再完成的有价值路线 |
| `wuhan.big_hand.guard,adjustment` | `duty` 漏推或漏雨，`liability` 喂清一色第三口或全求人承包风险，`live_wait` 活听张数减少，`danger` 预测风险上升。触发时 `adjustment` 为 0，动作仍按已有规则处理。无此限制时 `guard` 为 `null`，也可能没有额外加分 |
| `wuhan.efficiency?` | 仅 v5。普通舍牌的自然牌形分 `structure`、各组 `blocks`、二阶进张 `second`、初筛加分 `adjustment`。`guard` 为 `distance`、`exhausted`、`liability`、`danger` 时不加分，分别对应已听或向听不同、无进张、责任风险、点炮风险。无保护时为 null |
| `wuhan.efficiency.blocks[]` | 同门相邻牌块的 `tiles`、采用的面子数 `melds`、估值 `value` 和可能拆法 `links`。每个搭子有 `tiles,outs,unseen,used`，表示牌张、仍有未见实牌的牌面、张数和是否采用。`kind` 为 `open,gap,edge,pair,jiang`，依次为两面、坎张、边张、普通对子、将对 |
| `wuhan.efficiency.second` | 与 v4 初选同为一或两向听且有未见进张时计算，其余为 null。`steps[]` 列出模拟摸入牌 `draw`、未见数 `copies`、保持向听改善的最佳舍牌 `discard` 和再进张数 `unseen`。`weighted` 为各项张数乘积之和，`mean` 为该和除以第一层总进张数。只按牌形，未计下一步能否足番或实际报和 |
| `search.candidates,simulations,complete_samples` | 实际入围动作数、本副试跑分支总数、本副全部分支都到达终局的组数 |
| `search.repeat_simulations?` | 开启连庄的 L4 第 3 至 9 版完成本副模拟后，额外试跑的副数。同一组内连庄且金顶状态一致的候选共用结果 |
| `search.mean_delta,ci95,evidence` | 第一名减去比较对象的平均净分差、配对 95% 区间和证据。净分决策在区间下界大于零（`positive_interval`）时才允许改选，否则保留初选。名次决策另见 `search.wind` |
| `search.opponents?` | 第 5 版普通决策建好采样器后返回三名对手的打法权重。每家含 `opening_discards`（可用的牌河前缀张数，0 至 3）和三个整数权重 `basic,shape,adaptive`。各自除以三项之和得到抽取概率。没有可用前缀时三项均为 1 |
| `search.opponents?` 第 6 至 9 版 | `opening_discards` 为使用的牌河前缀张数（0 至 7）。`basic,shape,adaptive` 为实际分配给基础、牌形和攻防的模拟组数，第 6 版合计为 `budget.samples`，第 7 至 9 版合计为实际执行组数，提前结束时也按实列出 |
| `search.opponents[座位].evidence` | 第 6 至 9 版提供 `chi,peng,kong`（吃、碰含加杠、点杠次数）、`links`（可能拆搭的连续牌对数）、`previous_hands`（使用的历史副数）以及 `likelihood`（L1、L2、L3 相对权重，除以三项之和得到概率）。不包含真实等级或其他座位暗牌 |
| `search.personal?` | 仅 L5 建好采样器后提供。以三家对手的座位为键。每家含 `current`、`previous` 两组公开计数（格式同 `personal.seats` 的单项）、`previous_hands` 及 `random_guard`。无可用历史时此前计数与副数均为 0 |
| `search.personal[座位].style?` | 仅 L5 v2 至 v5 在完整记住牌河归属、顺序和数量，有本副或历史记录且未触发随机保护时提供。四个字段 `balanced,aggressive,defensive,big_hand` 是模型估计的千分比，合计 1000。按四项混合修正动作权重，缺少时沿用 v1 的权重。见[自我对战校准](AI设计.md#styles) |
| `search.personal[座位].weights` | `chi,peng,outer,jiang` 分别调整吃、碰或点杠、弃幺九字和弃将。范围 50 至 200，100 表示不调整。仅在模拟中对同优先级已有权重的动作乘相应比例后重新归一化。触发随机保护时均为 100 |
| `search.inference` | 第 3 至 9 版建好采样器后返回按座位分组的持牌推断线索。省略本人和没有线索的对手，空对象表示均匀分配 |
| `search.stability?` | 第 7 至 9 版成功完成搜索后提供。含组数上限 `limit`、首批组数 `pilot_samples`、后批组数 `confirmation_samples`（为 0 表示提前结束），以及净分复核 `net`、名次复核 `placement` |
| `search.defense?` | 第 9 版成功完成普通舍牌风险评估时提供。原始模拟复核后的动作 `before`、攻防复核后的动作 `selected`、是否改选 `changed`。一风赛随后还会考虑名次 |
| `search.fallback` | 正常为 `null`。可做 L3 评价但缺少采样依据为 `incomplete_position`，有分支截断为 `step_limit`。回退时沿用 L3，选中项标记 `SIMULATION_FALLBACK`，不返回模拟排名。执行错误单独报错 |
| `candidates[].estimate` | 仅完成模拟的入围项提供，并标记 `MONTE_CARLO`。字段同[收益排名](#estimate)中的一项，含排名、平均净分、区间与攻防统计。原 `score,terms,facts` 保留 L3 解释。最终建议以 `probability:1` 为准 |
| `candidates[].estimate.forecast?` | 第 9 版入围普通舍牌的本张点炮概率 `deal_in`、本张点炮期望支出 `expected_loss`（分，含未点炮的零支出）、本副剩余预测净分 `mean_net`（已扣本张风险，不含续副）。`immediate_hits` 是同批原始模拟中本张被和的次数，`sampled_loss` 是原始本张支出除以整批组数 |
| `candidates[].estimate.repeat?` | 有连庄样本时，`rate` 为庄家和牌率，`mean_current` 为本副平均净分，`mean_extra` 为连庄多打一副带来的平均净分，未连庄样本贡献零。两项均值之和为 `mean_net` |

第 9 版沿用第 8 版的对手模型。当 L3 首选为普通舍牌且有对手开口时，评估每张普通舍牌，允许以一张更安全的牌替换末位入围舍牌，保留 L3 首选。存在防守备选时跑满预算。攻防复核在净分复核后独立进行，允许在原始区间没有支持改选时主动防守。`estimate.mean_net`、`rank` 和区间仍是原始模拟结果，`forecast.mean_net` 没有对应的区间。见[算法与误差](AI设计.md#defense)和[对应请求](../examples/l4-defense.jsonl)。独立的 `ai.simulate` 不启用该策略层。

第 8 版使用[按全求人新规则重训的模型](AI设计.md#retraining)。[同一步对照](../examples/l4-retrained.jsonl)只改 `profile.version`，两种策略都采用当前牌局的 `rules` 计分。第 6、7 版保留原有的对手模型参数。

**第 7 至 9 版的改选复核**见[请求示例](../examples/l4-stability.jsonl)。首批使用上限的一半并向下取整。只有首批至少两组、没有待结算的连庄，且 L3 首选在净分与适用的名次目标上均未落后时才提前保留 L3。第 9 版还要求没有防守备选。其余情况补足上限，步数耗尽时仍整次回退。

- `net` 和 `placement` 只在该目标的配对区间下界为正、拟改选到另一个非 L3 动作时提供对象，其他情况为 `null`。净分与 L3 首选比较，名次与实际净分建议比较。名次决策可回到 L3。
- `pilot_delta,confirmation_delta` 为两批的平均净分差（分）或平均名次提升（名），正数有利于提议。若公开行为估计对手为 L3 的权重占比至少一半，且提议提高对该家的 L3 风险分，`strong_threats` 列出该座位。
- `outcome` 取 `pilot_disagrees`（首批首选不同或无优势）、`not_confirmed`（后批均值未占优）、`single_gain`（后批至少两组，去掉最大收益后不再占优）、`defense`（强手风险增高，压力测试未过）或 `confirmed`（通过）。具体规则和区间的局限见[分批复核](AI设计.md#stability-results)。`search.evidence` 仍只描述净分差区间。

**名次评价。** L4 第 4 至 9 版收到 `wind` 且完成配对模拟时，额外返回下列字段。有和必和、单一动作、步数耗尽等情况不追加名次评价。

| 字段 | 含义 |
| --- | --- |
| `search.wind.rotations,scores,remaining,rank` | 决策时已交庄次数、四家积分、剩余庄次（含本庄）及本人当前名次 |
| `search.wind.net_choice,leader,compared_to` | 按净分和置信区间得到的建议、预计名次最好的动作、用于配对比较的动作。先与净分建议比较，两者相同时改与名次次优者比较 |
| `search.wind.mean_rank_gain,ci95,changed` | 比较对象的预计名次减去名次首选的预计名次，及其配对 95% 区间。当两种建议不同、区间下界大于零且通过适用的复核条件时，`changed` 为真并改选名次首选 |
| `candidates[].estimate.wind.projected_rank` | 预计最终平均名次，越小越好。已终场按实际名次，未终场按分差和剩余庄次[近似估计](AI设计.md#placement) |
| `candidates[].estimate.wind.first_rate,finish_rate` | 模拟停止时排第一的样本比例（含并列），以及已打完一风的样本比例。尚未终场时，前者仅表示此刻居首的比例 |

当 `rules.dealer_continues:true` 时，L4 第 3 至 9 版将[连庄收益](AI设计.md#wind)计入净分排名、区间和改选判断。攻防统计仍只反映本副。额外一副也受 `max_steps` 限制，一次决策总计最多 32768 步，超限整次退回 L3。独立的 `ai.simulate` 仍只试完本副。

模拟依据过滤后的观察分配未知牌。传 `{"level":4}` 默认第 4 版，与第 3 版同样按[各家可见打法](AI设计.md#inference)调整持牌分布。第 1、2 版保持均匀分配。第 2 至 4 版后续四家用[牌形攻防模型](AI设计.md#adaptive)，第 1 版使用 L1 续局。第 5 版沿用第 4 版的持牌推断和名次决策，本人使用牌形攻防。三名对手分别按[估计的比例](AI设计.md#opponent-results)抽取打法。第 6 至 9 版按[公开行为和校准过的动作分布](AI设计.md#strength-results)先确定组数，再按座位分别洗牌。同组的全部候选和连庄追加模拟复用各家的选择。本人继承当前记忆，其他三家用 M4。评价只输出统计结果，不附采样种子、假设手牌或逐局明细。参见[改选与回退示例](../examples/l4.jsonl)及[采样假设和局限](AI设计.md#l4)。

每家的 `known_discards` 统计记得归属的弃牌，包括已知供牌和当前待认领的舍牌。抢杠牌不算舍牌。`open_melds` 为明面子数。`read_weight` 为依据本局牌河估计的牌形推断权重，取整数 0 至 6。0 只保留皮癞偏好，6 表示对普通牌采用完整权重。该值不能直接换算为 AI 等级或准确率。`qing_suit` 为 `w`、`b`、`t` 或 `null`，`peng_peng`、`jiang_yi_se`、`feng_yi_se` 是布尔值。这些字段描述副露支持的可能方向，可以同时成立。

<a id="simulation"></a>
### 3.4 未知牌采样与配对模拟

`ai.simulate` 在 `study` 模式下只读试跑并返回[候选排序](#estimate)。用一个座位的视角生成一批假设局面，在每个局面分别尝试各个候选。不会读取真实牌墙、对手暗牌或未提交的响应，也不会推进原对局。可直接运行[模拟示例](../examples/simulation.jsonl)。

```sh
cargo run --locked --release -- study < examples/simulation.jsonl
```

输入任选一种。已开局传 `game_id,seat,expect_rev`，版本不符返回 `STALE_REV`。独立试跑传第 5 节的 `position`，用 `viewer` 指定本人。两组字段互斥。

| 参数 | 含义 |
| --- | --- |
| `sample_seed`、`samples` | 必填。无符号 256 位十进制字符串和样本数 1 至 256 |
| `sampling` | 默认 `"uniform"` 均匀采样，可选 `"inferred"` 根据公开线索推断持牌。独立于后续模拟玩家的选择 |
| `sample_offset` | 首个样本编号，默认 0。最后一个编号不得超过 4294967295 |
| `actions` | 可选，有序、非空且无重复的合法动作数组，省略则试跑全部合法动作 |
| `max_steps` | 每个分支推进 1 至 256 步，默认 1。一次 `game.act` 或一次三家共同的 `game.resolve` 计为一步，含首步、自动摸牌及结算 |
| `profile`、`opponents` | 本人后续策略和按下家、对家、上家排列的三个策略，格式同 3.3 节，默认全为 L1。支持 L0 至 L3、`{"model":"shape"}` 或 `{"model":"adaptive"}`，每家均可单独设置 `perception`，禁止嵌套 L4 或 L5 搜索 |
| `summary_only` | 可选布尔值，默认 `false`。设为 `true` 时省略 `trials`，估计结果和失败信息保持不变 |

`{"model":"shape"}` 使用基础规则优先级和成组价值，不额外追清一色或计算打出危险度。模拟专用的 `{"model":"adaptive"}` 使用与 L4 第 2 至 4 版相同的轻量打法，除 `model` 外仅接受 `perception`。例如 `opponents` 传 `[{"model":"adaptive","perception":{"level":2}},{"level":1},{"level":3}]`，下家按 M2 记忆用牌形攻防模型，对家用 L1，上家用 L3。省略 `profile` 时本人后续仍用 L1。直接调用 `ai.decide` 和 `arena.run` 请选择正式策略等级。[示例](../examples/simulation.jsonl)中 `sim` 和 `adaptive` 在同一批假设起点上比较两种续局打法。

每次请求的候选数 × 样本数 × 步数上限为 32768。分批时保持局面、策略、种子和步数一致，递增 `sample_offset`。采样和模拟玩家选择各用独立随机流，按绝对样本编号分流。调换候选顺序只会调换对应的分支顺序。

**局面要求**。本人须能在 `turn`、`claim`、`rob` 或 `hai_di` 行动或响应。需要庄家、上副金顶者（没有填 `null`）、指示牌、阶段、墙余、行动人或待决牌、本人完整手牌及四家完整的 `melds,singles,rivers`。明牌组须有 `from,take`，本人暗杠须有牌面，他家暗杠只报类型。刚摸牌时填写 `drawn`，省略视为没有本次摸牌。海底必须填写 `drawn` 和其他三家的 `hand_sizes`，用于还原海底摸牌进度。其他阶段可从牌组和行动人推算张数。缺少必要信息返回 `status:"unknown"`、`missing` 和 `estimate:null`，若请求明细则 `trials` 为空。矛盾局面和非法候选会被拒绝。

**采样假设**。先从四张都未见的普通牌面中无放回等概率分配他家暗杠，再打乱剩余实牌，按各家张数分配暗牌，余牌构成牌墙。`inferred` 在分配时增加固定次数的带权交换，暗杠保持不动。核对 136 张实牌，每种恰好四张。采样使用完整座位视角，各模拟玩家在行动时才按自己的感知和记忆设置过滤信息。本人已有的过水、漏推和下雨状态按视角恢复，他家此前的私有限制和责任按空处理。还原时已达七皮或十杠的座位视为已经结过，净分只包含本次决策起发生的收付。

**读取结果**。返回模拟版本 `version`、座位 `seat`、补齐默认值的 `config`、假设 `assumptions` 和有序的 `actions`。默认方式省略 `config.sampling`，`assumptions.allocation` 为 `uniform_without_replacement`。选择 `inferred` 时为 `inferred_without_replacement`，`assumptions.inference` 与 `search.inference` 同格式。见[示例](../examples/simulation.jsonl)中的 `inferred`。同一编号下的所有分支共用起始牌局，首步只指定本人动作。同一窗口的其他玩家仍可抢先和牌、碰牌或杠牌。

| 字段 | 含义 |
| --- | --- |
| `status`、`failures` | 无失败为 `ok`，部分或全部失败为 `partial` 或 `failed`。任一分支错误则整组丢弃，按 `{index,code}` 报告。达到步数上限属于正常截断 |
| `valid_samples`、`complete_samples` | 前者统计成功试跑的组数，含截断。后者只统计所有候选都到达终局的组数，可用于净分比较 |
| `trials[]` | 每组含样本编号 `index`、是否全部终局 `complete` 和按 `actions` 顺序排列的 `branches` |
| `branches[]` | 含实际步数 `steps`、停下时的 `phase,wall_left`。首步为非过牌响应时，`won_claim` 表示该响应是否获选，其他情况为 `null` |
| `branches[].outcome` | 截断时为 `null`。终局给出 `kind,winner,source,delta`，四家净分使用精确分数。不会返回模拟暗牌或其他玩家的响应意图 |

<a id="estimate"></a>
#### 蒙特卡洛收益与候选排序

`estimate` 只使用全部候选均已终局的样本。没有这样的样本或局面缺少必要信息时返回 `null`。即使某一动作能立即和牌，其他动作在同一编号下发生截断，这次和牌也不进入估计。

| 字段 | 含义 |
| --- | --- |
| `estimate.samples` | 参与排序和全部风险统计的共同样本数，等于 `complete_samples` |
| `estimate.truncated_samples,failed_samples` | 因步数上限或执行失败而剔除的组数。两项与 `samples` 之和等于请求的样本数 |
| `estimate.ranking[]` | 每项含 `rank,action,total_net,mean_net,ci95`。按本人平均净分从高到低排列。精确总分相同则并列，例如 1、1、3。同分沿用引擎合法动作顺序，传入的 `actions` 顺序仍用于逐样本明细 |
| `ranking[].attack,draw,defense` | 与第 8.3 节评测一致。含和牌、分来源和牌、金顶、荒庄、点炮、被抢杠、承包与陪包的次数和比例。每种风险的 `mean_loss` 只对发生该风险的和牌结算取平均，未发生为 `null`。同一副可有多种风险，净分始终只取一次 `outcome.delta` |
| `estimate.pairs[]` | 按排名表的先后顺序列出每对不同动作 `left,right`。逐组以左减右，`better,equal,worse` 是正、零、负差值的组数，`mean_delta` 是平均净分差，`ci95` 是配对差值均值的区间。单个候选返回空数组 |
| `estimate.resamples` | 用于区间估计的重采样次数。至少两组且全部请求样本都完整时为 2000。其余情况为 0，所有 `ci95` 均为 `null` |

每轮重采样按样本编号有放回地抽取整组，所有候选共用同一组编号，取均值或配对均差的 2.5% 和 97.5% 分位数。重采样随机流独立于发牌和动作选择。若配对区间完全在零以上，`pairs[].evidence` 标记为 `positive_interval`。区间缺失或含零为 `insufficient`。排名只反映本批模拟的平均净分。小样本区间仅供调试，各对区间没有做多重比较校正。只要有截断或失败，排名只描述完成的组。

[示例](../examples/simulation.jsonl)中 `rank` 采用 `samples:32,max_steps:256,summary_only:true`，用同一批起点比较三个动作。可以用下面的命令只取前两名和它们的配对比较。

```sh
cargo run --quiet --locked --release -- study < examples/simulation.jsonl |
  jq 'select(.id=="rank") | .result.estimate | {samples, top: [.ranking[:2][] | {action, mean_net}], pair: .pairs[0]}'
```

`sim` 保留两种动作的逐样本明细。`rob` 比较抢杠和过牌，过牌分支在补牌后截断。`claim` 演示吃牌被他家的碰截走。后两例均只有一步，`estimate` 为 `null`。

## 4. 行牌和响应

所有动作以 `type` 区分。手牌身份由引擎验证，来牌、点炮者和番数均从当前状态推导。调用者不能指定摸牌、宣称“我有 6 番”或替别人补牌。

| 动作 | 额外字段 | 可用阶段及含义 |
| --- | --- | --- |
| `discard` | `tile` | `turn` 打普通牌，包括庄家首打。特殊牌用 `dan_gang` |
| `dan_gang` | `tile,replace` | `turn`。红中、皮子、癞子单张杠。`replace` 必须为布尔值，否表示不补、结束回合。出牌时始终可选 `replace:false`，包括推金和下雨期间。E02 墙余 13 张时只能传 `false`，即使还有普通牌也可打特殊牌 |
| `an_gang` | `tile` | `turn`，四张同牌暗杠 |
| `jia_gang` | `tile` | `turn`，对原碰发起加杠，先进入 `rob` |
| `chi` | `use` | `claim`，手中取出两张牌，按升序传，如 `["2w","3w"]`，不含桌上来牌 |
| `peng`、`dian_gang` | 无 | `claim`，从手中取两张或三张相同的牌 |
| `hu` | 无 | `turn`、`hai_di` 自摸和，或 `claim`、`rob` 报和 |
| `pass` | 无 | `claim`、`rob` 放弃本次响应，或 `hai_di` 放弃本次自摸和 |

`game.act` 提交 `game_id,expect_rev,seat,action`，用于当前一名行牌人。单张杠不补也照常计番，无人可认领。不补后由下家摸牌。动作成功仍须另查下雨和推金责任。庄家起手即可执行 `an_gang` 或 `dan_gang`，后者一次提交牌张和补牌选择。

`game.resolve` 提交 `game_id,expect_rev,responses`，用于 `claim`、`rob`。键必须恰好为来源以外的三个座位，值各为一个动作。可选 `timed_out` 列出上层超时判过的座位，其动作须为 `pass`。缺席位、错版本、格式错误整批拒绝。格式正确但资格不符的响应视作过，结果中 `rejected` 按座位列出原因，限上层分别转告本人。按 W01–W19 裁决，不按键顺序裁决。

普通舍牌的三家响应在同一版本下独立提交给上层。只有整批裁决成功才会产生过水。若本可和却未报和，包括超时、过或选了其他动作，按该次能否金顶更新本人限制。前一次不足 6 番不触发。本人实际吃、碰、摸牌或补牌后解除，吃碰意向落选不解除。抢杠既不受过水限制，也不触发过水。

两种写操作成功后均返回 `game_id,rev,phase`，有唯一行牌人时带 `actor`，在响应阶段带 `pending`。裁决结果另有 `chosen,rejected`。终局带 `outcome`。以下是独立于上例的随机一副，假定首打为普通牌、B 可吃、C 可碰。

```jsonl
{"v":1,"id":"g1","method":"game.create","params":{"game_id":"table-1","ruleset":"wuhan-2025-v0.4","dealer":"A","setup":{"kind":"random"}}}
{"v":1,"id":"g1","result":{"game_id":"table-1","rev":0,"phase":"turn","actor":"A","wall_left":82,"indicator":"4b","pi":["3b","4b","5z"],"lai":"5b"}}
{"v":1,"id":"g2","method":"game.act","params":{"game_id":"table-1","expect_rev":0,"seat":"A","action":{"type":"discard","tile":"4t"}}}
{"v":1,"id":"g2","result":{"game_id":"table-1","rev":1,"phase":"claim","pending":{"from":"A","tile":"4t"}}}
{"v":1,"id":"g3","method":"game.resolve","params":{"game_id":"table-1","expect_rev":1,"responses":{"D":{"type":"pass"},"B":{"type":"chi","use":["2t","3t"]},"C":{"type":"peng"}}}}
{"v":1,"id":"g3","result":{"game_id":"table-1","rev":2,"phase":"turn","actor":"C","chosen":{"seat":"C","action":{"type":"peng"}},"rejected":{}}}
{"v":1,"id":"g4","method":"game.act","params":{"game_id":"table-1","expect_rev":1,"seat":"C","action":{"type":"discard","tile":"7w"}}}
{"v":1,"id":"g4","error":{"code":"STALE_REV","message":"局面已更新，请重新读取。","details":{"current_rev":2}}}
```

这里 C 碰牌后直接行牌。B 的两张条子仍在手中。`g4` 使用旧版本被拒绝，C 没有出牌。若原样重发 `g3`，应返回已缓存的裁决，不再次碰牌。

## 5. 可见局面 Position

`game.view` 输出与手工录入共用一种结构。**省略表示未知，空数组表示已核实为空。** 对按座位索引的对象，此规则逐个座位生效。已知某家的记录不全时，可在 `partial` 标出不完整的列表。引擎只使用已提供的事实。

| 字段 | 含义 |
| --- | --- |
| `ruleset`、`viewer` | 必填。规则版本和视角，后者为 `public` 或座位。公开视角不能提交私有手牌 |
| `rules?` | 输入允许只传覆盖项，省略则采用默认规则。分析和校验都从传入的局面读取规则 |
| `replay_version?` | 旧谱恢复的局面标为 1 至 5，沿用对应版本规则。新局面可省略 |
| `tui_jin_missed?` | 仅本人可见。本副曾经漏推时为 `true`，补救后仍保留。若 `tui_jin_stop_hu` 生效，所有来源均返回 `TUI_JIN_STOP_HU` |
| `tui_jin_pending?` | 仅本人可见。漏推责任仍未解除时为 `true`，此时 `tui_jin_missed` 也须为 `true` |
| `xia_yu_missed?` | 仅本人可见。本人未履行下雨义务且仍待结算的清一色候选座位数组 |
| `xia_yu_done?` | 仅本人可见。下雨时限为 `next_turn` 或 `first_chance` 时，已完成时限检查的清一色候选座位数组 |
| `dealer?`、`previous_jin_ding?` | 庄位、上副金顶和牌者。后者省略表示未知，显式 `null` 表示确认没有 |
| `phase?`、`actor?` | 取设计稿第 3.2 节阶段值。离线另可用 `waiting` 表示等待一张来牌的假设局面。唯一行牌人用 `actor` |
| `indicator?`、`pi?`、`lai?` | 完整对局从第 0 步起提供这三项。离线录入时给出指示牌即可。另传映射时必须与推导一致 |
| `wall_left?`、`hand_sizes?` | 剩余墙牌数、各家当前手牌张数。都只计实牌，不含指示牌、已成的牌组、单张杠及待决牌 |
| `guo_shui?` | 仅本人视角可传。省略表示未过水。`jin_ding_only` 表示放过非金顶，仅可和金顶点炮。`blocked` 表示放过金顶，不能再和普通点炮。同牌模式用牌面到状态的非空映射，如 `{"6t":"blocked"}`。关闭过水时省略。均不限制自摸和抢杠 |
| `hand?` | 本人当前手内的实牌数组，已摸入的牌也在内。缺失时不自动填牌。部分手牌可用于计数，不能当作完整手牌拆牌 |
| `drawn?` | 本人刚摸入的 `{tile,source}`，来源同 `draw` 事件。这张牌已含在 `hand` 中，不重复计数 |
| `melds?` | 按座位列出的普通牌组数组。每家按原成组顺序，加杠沿用原碰的位置和来源 |
| `singles?` | 按座位记录已杠出的红中、皮子、癞子牌码数组，重复几次就写几张。补牌与否由历史事件表达 |
| `rivers?` | 按座位列出响应结束后无人认领的普通舍牌，保持顺序。已取走的牌只放在牌组里 |
| `pending?` | `{from,tile}`，只在舍牌响应、加杠响应中出现。待决牌单列，尚不计入舍牌区、手牌或原碰 |
| `opened?` | 按座位列出是否已开口，值为布尔值。能确认已有一组开口时，即使牌组记录不全也可填 `true` |
| `open_meld_count?` | 按座位列出已知的确切开口组数。组数未知的座位省略，不能填 0 代替未知 |
| `partial?` | 不完整列表的路径数组，例如 `["hand","rivers.B"]`。不在列表且明确给出的数组视为该项完整 |

普通牌组用 `type,tiles`。吃、碰、点杠、加杠另有 `from` 和 `take`，表示原来从谁处取得哪张牌。`take` 已含在 `tiles` 中。暗杠本人见四张牌，其他视角仅见 `{"type":"an_gang"}`。这四张占用实牌总量，但不能据此把任一具体牌面减四。手工记录缺少来源时可省略 `from,take`，依赖来源的结论相应降为未知。

完整牌组记录可推导 `opened` 和 `open_meld_count`。手工录入时可省略。若同时提供，两者须满足 `opened == (open_meld_count > 0)`，且与已知牌组一致。冲突由 `validate.position` 的 `melds` 检查报告。

上例 C 碰牌后的公开视角如下，假定本副翻出 `4b`。

```jsonl
{"v":1,"id":"g5","method":"game.view","params":{"game_id":"table-1","viewer":"public"}}
{"v":1,"id":"g5","result":{"game_id":"table-1","rev":2,"position":{"ruleset":"wuhan-2025-v0.4","rules":{"closed_by_openings_only":false,"dealer_continues":false,"gang_shang_hua_zi_mo":true,"guo_shui":"all","hai_di_zi_mo":true,"interim_multiplier":"none","lai_allow_over_four":false,"peng_peng_all_wait":"shape","pi_fan":1,"qi_pi_red":true,"qiang_gang_fan":"dian_pao","quan_qiu_ren_da_hu":true,"stack_multipliers":true,"tui_jin_dealer":true,"tui_jin_liability":"any_retained","tui_jin_repair":true,"tui_jin_stop_hu":false,"xia_yu_duration":"every_turn","xia_yu_tiles":"ordinary"},"viewer":"public","dealer":"A","previous_jin_ding":null,"phase":"turn","actor":"C","indicator":"4b","pi":["3b","4b","5z"],"lai":"5b","wall_left":82,"hand_sizes":{"A":13,"B":13,"C":11,"D":13},"melds":{"A":[],"B":[],"C":[{"type":"peng","tiles":["4t","4t","4t"],"from":"A","take":"4t"}],"D":[]},"singles":{"A":[],"B":[],"C":[],"D":[]},"rivers":{"A":[],"B":[],"C":[],"D":[]},"opened":{"A":false,"B":false,"C":true,"D":false},"open_meld_count":{"A":0,"B":0,"C":1,"D":0}}}}
```

可以用 `50` 张手牌、`3` 张碰牌、`1` 张指示牌和 `82` 张墙牌核对总数。A 打的 `4t` 已经在 C 的碰牌组中，A 的舍牌区为空。

若 C 随后摸到第四张 `4t` 并申请加杠，`rob` 阶段保留原碰，第四张放在 `pending`。加杠成功后，原位置的 `peng` 更新为 `jia_gang`，保留 `from:"A"` 和 `take:"4t"`。该组从 1 番增至 2 番，`opened.C` 和 `open_meld_count.C` 均不变。若被抢杠，原碰仍计 1 番（W10）。来源保留 `{"type":"qiang_gang","from":"C"}`，从 C 的下家起截和，由 C 承包。按大和计 `qiang_gang` 番种。`qiang_gang_fan` 默认 `dian_pao`，仅 C 的 `items` 计 `dian_pao` 1 番。设为 `zi_mo` 时三笔均加 `zi_mo` 1 番，不计全求人，来源和抢杠承包不变。须三笔分别达到 6 番后才结算承包（W18）。抢杠豁免过水和见字和。

## 6. 公开信息校验与算牌

所有 `validate.*` 和 `analysis.*` 请求均显式提供 `position`，不接受 `game_id`、种子、牌墙或对手手牌。只要视角相同，手工输入与对局投影应产生相同答案。研究者重新提供修改过的局面不会改变原对局。

### 6.1 校验

| 方法 | 其他参数 | 返回 |
| --- | --- | --- |
| `validate.position` | `checks?` | 校验静态局面。可选 `copies`、`sizes`、`mapping`、`melds`。默认全部 |
| `validate.history` | `events,checks?` | 从给定片段开始前的 `position` 按顺序检查同视角事件。可选 `order`、`claims`、`counts`、`xia_yu`。默认全部 |

响应为 `{status,checks}`。每个检查项有 `name,status`，可附 `code,path,details,missing`。任何一项出现明确矛盾为 `invalid`。没有矛盾但仍缺依据为 `unknown`。请求的项目都可证实才为 `valid`。例如 `copies` 检查已录入的牌是否超四张，仅对这些牌负责。完整片段中已知的冲突不因其他信息缺失而被忽略。

`claims` 还可校验人工录入的现场撤报记录，如 `{"rev":1,"type":"withdraw_claim","seat":"A","reported":{"type":"dian_gang"},"within_window":true,"before_play":true}`。后两项分别指仍在报牌时间内、尚未继续摸打且场况未变。及时撤报按原动作报告 `EMPTY_CHI`、`EMPTY_PENG`、`EMPTY_GANG` 或 `EMPTY_HU`。报和另传 `before_take` 表示是否在取回和牌张前纠正。已取回时，若以报和者视角提供报和时的待决局面，且首条事件即撤报，能证实不能和才报告 `FALSE_HU` 与 `details.penalty=600`。证据不足返回 `unknown`。这些记录只供离线复核。对局拒绝无资格的响应时不会生成撤报事件，也不自动扣罚。

下例中一张红中已作指示牌，不可能再有四张红中杠。

```jsonl
{"v":1,"id":"v1","method":"validate.position","params":{"checks":["copies"],"position":{"ruleset":"wuhan-2025-v0.4","viewer":"public","indicator":"5z","singles":{"C":["5z","5z","5z","5z"]}}}}
{"v":1,"id":"v1","result":{"status":"invalid","checks":[{"name":"copies","status":"invalid","code":"TOO_MANY_COPIES","path":"singles.C[3]","details":{"tile":"5z","known":5,"limit":4}}]}}
```

下例是 R05 与 R12 的共同公开信息。A 的第三次开口由 B 提供，C 在有下雨义务的回合打红中不补。是否违反义务取决于当时能否打出普通饼子。

```jsonl
{"v":1,"id":"v2","method":"validate.history","params":{"checks":["xia_yu"],"position":{"ruleset":"wuhan-2025-v0.4","viewer":"public","indicator":"4b","phase":"turn","actor":"C","melds":{"A":[{"type":"peng","tiles":["1b","1b","1b"],"from":"D","take":"1b"},{"type":"peng","tiles":["2b","2b","2b"],"from":"C","take":"2b"},{"type":"peng","tiles":["9b","9b","9b"],"from":"B","take":"9b"}]}},"events":[{"rev":12,"type":"dan_gang","seat":"C","tile":"5z","replace":false}]}}
{"v":1,"id":"v2","result":{"status":"unknown","checks":[{"name":"xia_yu","status":"unknown","code":"MISSING_HAND_AT_DISCARD","path":"events[0]","missing":["C 当时是否持有可打的普通饼子"]}]}}
```

### 6.2 统计已知与未见牌

`analysis.counts` 可带 `tiles` 数组限制输出，省略则返回 34 种。每种给出 `known` 和 `unseen = 4 - known`，按当前视角去重。已见第五张等确定矛盾会使分析返回 `POSITION_CONFLICT`。未知处保持未知。

```jsonl
{"v":1,"id":"a1","method":"analysis.counts","params":{"position":{"ruleset":"wuhan-2025-v0.4","viewer":"A","indicator":"4b","hand":["5b","4t"],"partial":["hand"],"melds":{"C":[{"type":"peng","tiles":["4t","4t","4t"],"from":"B","take":"4t"}]},"singles":{"D":["4b","5z"]}},"tiles":["4b","5b","4t","5z"]}}
{"v":1,"id":"a1","result":{"counts":{"4b":{"known":2,"unseen":2},"5b":{"known":1,"unseen":3},"4t":{"known":4,"unseen":0},"5z":{"known":1,"unseen":3}}}}
```

这里 `4t` 四张已经全部定位。`4b` 有两张未见，上述信息不能证明牌墙里还有两张。

### 6.3 分来源听牌

`analysis.waits` 对**尚未加入来牌**的完整本人手牌计算。需要本人牌组和指示牌。可选 `tiles` 限制候选牌，可选 `sources` 限制来源。默认枚举普通自摸和三家分别点炮。来源用 `{type}`，点炮和抢杠加 `from`。海底、杠上花和抢杠只在明确要求时按对应假设分析，不推断事件已经发生。

结果中的 `waits` 每项有 `tile,unseen,shape,by_source`。默认列出能成型的牌，指定 `tiles` 时也列出不成型的指定牌。形状成立但未见数为零时保留该项并标明不可再取得。来牌已在 `pending` 时用下一节的 `analysis.hu`。

- `shape` 仅判断组合或特殊牌型是否成型。每项 `by_source` 分别判断开口、皮癞、将牌、番种及起和门槛。来源可能改变番种。
- `can_hu` 为 `true`、`false` 或 `null`，分别表示具备资格、确定不具备、信息不足。它不预测别人会不会打、是否有人截和。已知条件已足以决定结果时可以先给结论。
- `fan_by_seat` 按对方座位给出总番，某笔未知填 `null`。风一色直接金顶时给 `jin_ding:true`，不以虚构的番数表示金顶。失败的已知条件放在 `reasons`，未知条件用 `missing` 标明。

**可直接录入的 T03–T05 对照组**。未提供其他三家的手牌、未认领舍牌和牌墙。请求只问 `4t`，不意味着只有这一张听牌。

```jsonl
{"v":1,"id":"a2","method":"analysis.waits","params":{"tiles":["4t"],"position":{"ruleset":"wuhan-2025-v0.4","viewer":"A","dealer":"B","phase":"waiting","indicator":"5b","hand":["4w","5w","6w","8w","8w","2t","3t","7t","8t","9t"],"melds":{"A":[{"type":"chi","tiles":["1w","2w","3w"],"from":"D","take":"1w"}],"B":[{"type":"peng","tiles":["1z","1z","1z"],"from":"A","take":"1z"}],"C":[{"type":"peng","tiles":["2z","2z","2z"],"from":"B","take":"2z"}],"D":[{"type":"peng","tiles":["3z","3z","3z"],"from":"C","take":"3z"}]},"singles":{"A":["5z","5z"],"B":[],"C":["5z"],"D":[]}}}}
{"v":1,"id":"a2","result":{"waits":[{"tile":"4t","unseen":4,"shape":true,"by_source":[{"source":{"type":"zi_mo"},"can_hu":true,"fan_by_seat":{"B":7,"C":7,"D":6}},{"source":{"type":"dian_pao","from":"B"},"can_hu":false,"fan_by_seat":{"B":7,"C":6,"D":5},"reasons":[{"code":"INSUFFICIENT_FAN","seat":"D","fan":5,"required":6}]},{"source":{"type":"dian_pao","from":"C"},"can_hu":false,"fan_by_seat":{"B":6,"C":7,"D":5},"reasons":[{"code":"INSUFFICIENT_FAN","seat":"D","fan":5,"required":6}]},{"source":{"type":"dian_pao","from":"D"},"can_hu":true,"fan_by_seat":{"B":6,"C":6,"D":6}}]}]}}
```

可将输入中的 `singles.D` 从 `[]` 改为省略。这样 D 是否另有单张杠未知，B 点炮时就不能断言 A 一定少一番。此时该来源返回 `can_hu:null`、`fan_by_seat:{"B":7,"C":6,"D":null}`，并指出缺失 `singles.D`。不能把省略和空列表混用。

### 6.4 单张判和与舍牌比较

| 方法 | 请求补充字段 | 计算范围 |
| --- | --- | --- |
| `analysis.hu` | `tile,source`，可选 `events` 为截至局面的可见历史，另返回 `history_check` 校验结果 | 假设来牌时填来牌前的手牌。若实际来牌已在 `pending` 或 `drawn`，直接使用该张，不再添加。返回判定和已知分值。无法证明的下雨责任或全求人豁免保留为未知 |
| `analysis.discards` | 可选 `actions` 限定候选动作 | 本人摸打阶段，`hand` 包含刚摸入的牌。比较普通出牌与 `replace:false` 的单张杠。墙余 13 张时仍保留手中每一种特殊牌作为候选。返回 `options` 数组，每项为 `{action,waits}`，含义同上 |

比较舍牌时，把打出的牌移到相应公开区域，未见数不因从手中移出而增加。按无人认领、下一次来牌前各家明牌暂不变化来比较。单张杠补牌、普通杠等动作需要新信息，不能当成确定的单步舍牌。缺少必要条件时，整体分析给出 `missing`，不把未知局面返回成空听牌列表。

`analysis.hu` 的 `opened` 和 `open_meld_count` 只描述被分析者，分别返回布尔值和整数。计番明细中 `kind:"open_meld"` 表示开口番。点杠由开口 1 番和 `dian_gang` 1 番组成，碰后加杠由原碰的开口 1 番和 `jia_gang` 1 番组成，暗杠只计 `an_gang` 2 番。

分来源判和共用以下限制。听牌分析仍可返回 `shape:true`，每个来源单独判断 `can_hu`。过水状态取自本人局面，不能从公开事件推断。

| `reasons[].code` | 普通点炮不能和的原因 |
| --- | --- |
| `GUO_SHUI_JIN_DING_ONLY` | 放过非金顶，本次未达金顶。若其余条件已满足但资料不足以确定金顶，则返回 `can_hu:null` 和 `missing` |
| `GUO_SHUI_BLOCKED` | 已放过金顶，暂不能和点炮 |
| `PENG_PENG_HU_SELF_DRAW_ONLY` | 见字和（碰碰和持癞全听），只可自摸或抢杠。默认按来牌前能否组成四组刻或杠并留一癞单钓判定，含暗刻，无须逐张达到 6 番 |

以下按 B12 检查一次杠上花。把已杠的 `3b` 放在 `singles`，待补的 `4t` 放在 `tile`，本人手牌内不再重复写它。A 自身已满 7 番，三家确切番数和最终支付仍需补充资料。

```jsonl
{"v":1,"id":"a3","method":"analysis.hu","params":{"position":{"ruleset":"wuhan-2025-v0.4","viewer":"A","phase":"waiting","indicator":"4b","hand":["4w","5w","6w","8w","8w","2t","3t","7t","8t","9t"],"melds":{"A":[{"type":"chi","tiles":["1w","2w","3w"],"from":"D","take":"1w"}]},"singles":{"A":["3b"]}},"tile":"4t","source":{"type":"gang_shang_hua"}}}
{"v":1,"id":"a3","result":{"source":{"type":"gang_shang_hua"},"can_hu":true,"size":"da_hu","hard":true,"patterns":["gang_shang_hua"],"opened":true,"open_meld_count":1,"self_fan":7,"items":[{"kind":"gang_shang_hua","fan":3},{"kind":"zi_mo","fan":1},{"kind":"hard","fan":1},{"kind":"open_meld","fan":1},{"kind":"pi","fan":1}],"fan_by_seat":{"B":null,"C":null,"D":null},"settlement":null,"missing":["melds.B","melds.C","melds.D","singles.B","singles.C","singles.D","previous_jin_ding"]}}
```

<a id="shanten"></a>
### 6.5 向听数与进张

`analysis.shanten` 接收本人视角的 `position`，可选 `sources` 和 `distance_only`。两个模式都可调用。向听数只衡量[合法牌型所缺的实牌](AI设计.md#shanten)。−1 表示已经成型，0 表示还差一张，1 表示还差两张。未开口、过水、见字和、差番以及外面已经没有未见张，均不改变牌型距离。

| 字段 | 计算范围 |
| --- | --- |
| `shanten` | 普通小和（最多一癞，含按本身使用）和四种大和牌型的最小值 |
| `special_shanten` | 另假设杠上花、抢杠或海底，允许多癞。没有免将牌型时仍须 258 将 |
| `routes` | `normal`、`special_258`、`peng_peng_hu`、`qing_yi_se`（分 `w/b/t`）、`jiang_yi_se`、`feng_yi_se`。不可达路线为 `null` |
| `improvements`、`special_improvements` | 对应两种向听数的理论进张，各自按牌面去重。每项含 `tile,unseen,shanten`，其中 `shanten` 是来牌后的该口径数值 |
| `unseen_total`、`special_unseen_total` | 两份进张列表分别合计未见张数。两者可能含同一张牌，不可相加 |
| `options` | 摸打阶段每种结束本轮的舍牌和不补的单张杠各一项。含 `action` 及舍牌后的两套向听数、路线、进张和未见总数 |

**13 个组合位置**直接给出两份进张列表。进张后若仍需舍牌，`discards` 列出能保持进张后最小向听数的所有舍牌动作。若已经成型，`by_source` 给出对应来源的判和摘要，与 `analysis.waits` 共用计番及限制。默认只查普通自摸和三家点炮。与第 6.3 节相同，传入 `sources` 时只检查指定来源。普通来源的摘要在 `improvements`，特殊来源的摘要在 `special_improvements`。某一类没有指定来源时省略该类的 `by_source`，仍计算其结构进张。已在 `pending` 的实牌按已见处理，当前这次响应能否和牌用 `analysis.hu` 单查。

**14 个组合位置**先给当前值，再按 `options` 比较。手里的红中、皮子占位置，不计作一次有利补牌。打特殊牌不补会把该张移入本人的 `singles`，不会增加未见数。此处只比较确定的舍牌，不预测补牌或他人响应，不提供海底舍牌。两个时点传 `distance_only:true` 都可跳过进张、舍牌和分来源判和，只取距离和路线。

**实牌与缺失信息**。目标不得要求本人的固定组、已杠单张和指示牌之外无法提供的第五张实牌。他家明牌、牌河与待决牌仅扣未见量，未见量为零的理论进张仍保留。本人手牌、固定组或指示牌不全时，两项向听数为 `null` 并列出 `missing`。本人单张杠记录不全时标出 `singles.<座位>`，按已知实牌容量给出估计，补全后可能变化。其他信息不足时，分来源判和按第 6.3 节保留未知。

下例对应 [XT33](../cases/向听数用例.md#lai)。两张 5 筒都是癞子，普通来牌还差两张。若是杠上花等特殊来源，4 条即可成型。

```jsonl
{"v":1,"id":"a4","method":"analysis.shanten","params":{"position":{"ruleset":"wuhan-2025-v0.4","viewer":"A","indicator":"4b","hand":["4w","5w","6w","7t","8t","9t","2t","3t","5b","5b"],"melds":{"A":[{"type":"chi","tiles":["1w","2w","3w"],"take":"1w","from":"D"}]},"singles":{"A":[]}},"distance_only":true}}
{"v":1,"id":"a4","result":{"shanten":1,"special_shanten":0,"routes":{"normal":1,"special_258":0,"peng_peng_hu":null,"qing_yi_se":{"w":5,"b":null,"t":null},"jiang_yi_se":null,"feng_yi_se":null}}}
```

[研究示例](../examples/study.jsonl) 的 `a5` 给出完整进张。两种向听数均为 1，普通进张为 `2w、2b、5b、5t、8t`，未见上界 18 张。其中摸 `2w` 应打 `8t` 才能进听，摸 `2b` 时打 `2w` 或 `8t` 均可。

## 7. 结算与精确计分

所有分值统一用 `{num,den}` 表示约分后的有理数，分母为正，零写作 `{"num":0,"den":1}`。番数、倍数和牌张数仍为整数。

| 对象 | 字段 |
| --- | --- |
| `outcome` | `kind` 为 `hu` 或 `huang_zhuang`。`winner` 和 `source` 在荒庄时为 `null`。`entries` 为按时间排列的结算，`delta` 为本副合计，`next_dealer` 和 `previous_jin_ding` 供下副使用。默认轮庄，`rules.dealer_continues:true` 时仅庄家和牌保庄 |
| `entry` | `kind` 为 `hu`、`qi_pi` 或 `shi_gang`，含收分者 `seat`、`jin_ding`、逐家 `lines`、责任列表 `liability`、四家实收付 `delta` |
| `lines` 中每一笔 | `seat,fan,items,base,multiplier,amount`。分列番数与明细、基本分、最终适用的倍数和承包分摊前应付额。直接金顶无对应数值时 `fan:null` |
| `liability` 中每一项 | `seat,kind,reason`，分别为责任者、承包或陪包、触发原因。同一责任者即使有多个原因也只参与分摊一次 |
| `delta` | A、B、C、D 四个座位到分值的映射，收入为正、支出为负，精确相加为零 |

M16 要求金顶者已经开口。按开口、杠和配置的庄家番判断，每次单张杠先记番再复核全桌六对。打出皮子并选择 `replace:false` 合法。若仍有缺口，所有能继续推却留皮的人均记责。按 Q45 判断能否解除承包，按 Q46 独立判断本人是否停和。终局每位仍负有推金责任的非和牌者各列一条 `kind:"cheng_bao"`、`reason:"tui_jin"`。`delta` 按去重后的责任人数平分总额。

R14 的三家原应付 40、60、60 分，B、C、D 平分后，`delta` 字段为下列对象。这里仅展示字段值。

```json
{
  "A": {"num": 160, "den": 1},
  "B": {"num": -160, "den": 3},
  "C": {"num": -160, "den": 3},
  "D": {"num": -160, "den": 3}
}
```

## 8. 牌谱、分支与内置用例

### 8.1 牌谱

- `replay.export` 传 `game_id,viewer`。普通视角返回 `{record}`，其中仅有 `replay_version,ruleset,rules,viewer,events`。允许全量导出时可用 `viewer:"full"`。只有完整记录可以还原或分支。
- 完整 `record` 含 `replay_version,ruleset,viewer,initial,steps`。第 2 至 6 版 `initial` 保存 `rules,dealer,previous_jin_ding,dice,wall` 以及来源 `kind`，随机和种子开局另存 `seed,shuffle`。`steps` 依次保存 `{rev,method,params}`，可附同版本的 `events` 用于核对。`params` 保存最终动作或三家响应与超时名单，包含过牌和落选意向，移除原 `game_id,expect_rev`。对局和普通复盘的 `window_closed` 只返回 `chosen`，不附三家选择或过水状态。查询、错误请求不入谱。
- `replay.load` 传新 `game_id,record`，可选 `until_rev`，默认到末尾。引擎加载 `initial`，按版本重做至指定版本（含），有对照事件时逐条验证。成功返回与创建相同的状态摘要，可从这里继续行牌。传 0 时停在指示牌已公开、庄家尚未行动的局面。原记录不变，加载失败不留下半副牌。
- 第 6 版在当次舍牌履行下雨义务时免除对该和牌者的全求人承包。第 1 至 5 版按原规则重放。第 5、6 版要求 `initial.rules` 含 19 项完整生效值，包含 `quan_qiu_ren_da_hu` 和 `qiang_gang_fan`。第 4、3、2 版分别按原 18、17、14 项校验，保留旧全求人豁免字段和计番口径。各版均严格校验字段，缺项、未知字段或非法值返回 `INCOMPATIBLE_REPLAY`。第 1 版完整记录须无 `initial.rules`，按旧版抢杠三笔计自摸的规则重放，第 1 至 3 版均每副轮庄，分支和完整导出保留原版。
- 公开或座位记录可以交给 `validate.history`。将 `record.rules` 传给 `position.rules`。读到历史中的私有缺口时保留未知。向线上玩家输出研究结果时，必须从**当时**的视角重新求值。

### 8.2 用例

`case.list` 接收可选 `prefix`，返回 `cases`，每项含 `id,title,coverage`。规则编号沿用 v0.4，前缀 `X` 可筛选[向听数用例](../cases/向听数用例.md)。`case.run` 接收 `ids` 或单个内联 `case`，二选一。每条返回 `id,status,actual,diff`，状态为 `passed`、`failed`、`uncovered`。内联用例指定 `method,params,expect`，只允许无副作用的校验、分析或映射方法。断言按字段子集比较，对数组要求顺序和长度一致。失败的 `diff` 项给出 `path,expected,actual`。

内置目录中 326 个编号（230 个规则用例、96 个向听数与策略对照）的 `coverage` 均为 `executable`，保留 `uncovered` 供将来尚未接入的编号使用。同一编号有多个子例时，`actual` 按数据文件顺序返回数组，差异路径从 `$[0]` 开始。任一子例失败，整个编号返回 `failed`。单个子例直接返回结果对象。

内置的 `fixture.round` 和 `fixture.group` 仅供编译进引擎的子例使用。前者返回独立牌局的初始观测值 `start` 和按步骤编号的 `trace`，后者返回局部代牌是否成立及所有可行解释。二者均不能由内联请求调用。下例只断言翻红中产生的皮子和癞子。

```jsonl
{"v":1,"id":"c1","method":"case.run","params":{"case":{"id":"P34-mapping","method":"rules.tiles","params":{"indicator":"5z"},"expect":{"pi":["3z","4z","5z"],"lai":"6z"}}}}
{"v":1,"id":"c1","result":{"cases":[{"id":"P34-mapping","status":"passed","actual":{"indicator":"5z","pi":["3z","4z","5z"],"lai":"6z"},"diff":[]}]}}
```

<a id="arena"></a>
### 8.3 四家 AI 评测

`arena.run` 在 `study` 中同步执行，一条请求返回一行结果。可运行[两个种子的样例](../examples/arena.jsonl)或[三组基准实验](../examples/arena-benchmark.jsonl)。Rust 的 `arena::run` 直接接收下表中的 `params` 对象。

| 参数 | 含义 |
| --- | --- |
| `ruleset`、`rules?` | 规则集固定为 `wuhan-2025-v0.4`。规则选项同开局，省略的项目按默认值展开，整批共用 |
| `candidate`、`baseline` | 两个 [`profile`](#ai) 对象。每对只替换目标座位，可比较不同 L 等级、同一策略的不同感知设置，或完全相同的配置 |
| `baseline_current_hand_only?` | 默认 false。设为 true 须使用一风赛和两个相同的 L4 第 6 版或 L5 预设。只对基线目标位省略此前各副的行为摘要，仍提供完整积分与庄次。允许动作分歧 |
| `baseline_without_personal_history?` | 默认 false。只支持一风赛的相同 L5 对照，与 `baseline_current_hand_only` 互斥。只对基线目标位移除 `wind.form.personal`，保留历史水平估计、积分和本副观察 |
| `known_levels?` | 默认 false。设为 true 仅限 L4 第 5 版候选，把三个对手的等级映射为模拟打法。基线按原策略运行。此时即使两侧 profile 相同也允许出现决策分歧 |
| `opponents` | 恰好三个 `profile` 对象，依次坐在目标座位的下家、对家、上家。目标为 C 时依次坐 D、A、B |
| `wall_seeds`、`bot_seed` | 牌墙种子为非空、不重复的数组，机器人种子为单个值。均使用无前导零的 256 位无符号十进制字符串，允许 `"0"`。首副共用同一机器人种子，按 `rev` 和座位分流 |
| `match_mode?` | 默认 `"free"`，双方各打一副。`"one_wind"` 各打一风，按 16 次交庄结束。两种模式都使用 `rules.dealer_continues` 决定是否连庄 |
| `rotation?`、`dealer_schedule?`、`previous_jin_ding?` | 只支持默认值 `"all_seats"`、`"round_robin"`、`null`。每个种子目标轮换 A 至 D，首副庄家在组内相同，按种子的输入顺序从 A 开始逐组轮庄。首副无上副金顶 |
| `records?` | 默认 `"representative"`，保留目标净分差绝对值最大的一对完整牌谱，同值取输入顺序靠前的种子和座位。`"all"` 保存所有完整组的牌谱，适合小批量。`"none"` 仅省略成功组的牌谱，仍逐副回放校验 |
| `workers?`、`timing?` | 并行种子数为正整数，默认 1，实际并行度受本机限制。按输入顺序归并。计时默认 `false`，开启后增加 `timing`，耗时不参与决策 |

**已知等级离线对照**

`known_levels:true` 只向候选传递三个策略档位。L0、L1 各用原策略，L2 用 `shape`，L3 至 L5 用 `adaptive`，不会递归启动搜索。真实对手的风格、记忆配置、暗牌和牌墙均不提供给搜索。此时省略 `search.opponents`，其他采样与预算不变。参见[配对请求](../examples/arena-opponents.jsonl)。

**复现与定位**

- `config` 可原样用作下一次的 `params`，其中包含完整规则、策略和感知配置，省略感知即 M4。`versions` 给出引擎、策略、洗牌、牌谱和评测版本。`experiment_id` 依据版本与规范化配置生成，忽略请求编号、计时、并行度与留谱选项。复跑请同时保存版本和配置。
- `seeds[]` 按输入顺序列出完整组的 `wall_seed,dealer,mean_delta,pairs`。每个配对含 `target,candidate,baseline,delta,first_difference`。两侧分别给出副编号 `id`、终局 `rev`、总决策数和目标座位决策数、和牌者、来源、金顶、净分 `net`、和牌项 `hu_delta`、责任和进度。单副分数及累计分为 `{num,den}`，均值与区间用小数。
- L4 第 7 至 9 版和 L5 的目标座位成功完成搜索时，单副 `search.stability` 和对应一侧的 `summary.candidate.stability` 或 `summary.baseline.stability` 会给出搜索次数 `searches`、提前结束次数 `early_stops`、实际与上限组数合计 `samples,sample_limit`（不含续副）、改选提议与未通过次数 `proposals,blocked`、风险上升与防守否决次数 `risk_checks,defense_blocks` 及最终偏离 L3 的次数 `changes`。净分与名次各计一次提议，最终动作每步只计一次。第 9 版另记攻防评估次数 `forecast_reviews` 和其中改变建议的次数 `forecast_changes`，为零时省略。回退另计。
- L5 在上述 `stability` 里另记 `personal_reads`（三家观察总次数）、`personal_adjusted`（至少一项权重改变）、`personal_guarded`（启用随机保护）和 `personal_history`（有此前各副记录），零值省略。后面三项按对手计次，不能直接推算改选次数。
- `records[副编号]` 可直接用作 `replay.load` 的 `record`。`first_difference` 为两套策略首次选出不同动作时的 `{rev,seat,candidate,baseline}`，涵盖响应窗口中未胜出的意向，无分歧时为 `null`。这里的 `rev` 是**决策前**版本。用它作 `until_rev` 载入任一侧牌谱，再用同一个 `expect_rev`、座位和机器人种子分别调用两次 `ai.decide`。若 `known_levels:true`，候选侧改用 `arena.decide`，参数在 `ai.decide` 基础上增加必填的 `opponents`，直接传回 `config.opponents`。该方法仅供研究模式复算 L4 第 5 版。普通决策和策略配置不接受等级注入。[跨副对照](../examples/arena-history.jsonl)中，候选使用 `first_difference.wind`，基线使用 `first_difference.baseline_wind`。两者积分和庄次相同。可用[离线报告](../README.md#arena)生成请求。

**一风赛的返回值**

[一风样例](../examples/arena-wind.jsonl)中每个起始种子有四个配对，共八场。按实际副序派生后续牌墙和机器人种子。两侧分别沿用自己的庄家和上副和牌金顶，可能打完不同副数。累计积分从零开始，允许负分。

- 每侧返回 `net,rank,standings,rounds`。前两项为目标座位整风净分与名次。`standings` 按净分降序列出四家的 `seat,rank,net`，同分并列。`rounds[]` 沿用单副明细，另含四家净分 `delta` 和开局参数 `deal`，后者含 `seed,bot_seed,dealer,previous_jin_ding`。
- `first_difference` 有值时增加从 1 开始的 `hand` 、该副的 `bot_seed` 以及决策前的 `wind`。复算时取这一副的牌谱、机器人种子和公开积分。跨副历史对照须给基线传 `baseline_wind`，给候选传 `wind`。`representative` 按整风分差选配对，仅保留首次分歧所在的一副，完全相同时保留首副。
- `summary.matches` 为两侧总场次，`games` 为实际总副数，`pairs` 为整风配对数。`paired.score_unit` 为 `one_wind`，配对净分差与区间均按整风计算。完整组另报 `paired.mean_rank_gain,rank_ci95,rank_evidence`，对每一对的基线名次减候选名次，按初始牌墙种子整组抽样。正值表示候选名次更靠前。
- 两侧原有每副统计照常返回。另有 `wind`，含场次 `matches`、每风平均净分 `mean_net`、按名次计数的四项数组 `ranks`、平均名次 `mean_rank`、含并列的第一名比例 `first_rate`、独占第一次数 `sole_first`、该侧全桌连庄次数 `repeats` 以及目标座位的连金和反金次数 `lian_jin,fan_jin`。`placement_evaluations,placement_changes` 统计目标座位完成名次评估和据此改选的次数，逐副非零值也写入 `rounds[].search`。

**统计与异常**

- 每副的 `progress.first_enough` 记录目标座位首次同时开口且按普通硬自摸小和对三家均够六番的时点，未达成为 `null`。此项不要求已听或手内无皮。汇总方式同 `first_open`。`progress.da_hu,hard_hu` 为本人最终以大和、硬和获胜的布尔值，分别汇入 `attack.da_hu,hard_hu` 的次数与每副比率，可重叠。参见[武汉策略评测](../examples/arena-wuhan.jsonl)。
- `summary.candidate` 和 `summary.baseline` 分别汇总目标座位的净分、庄闲拆分、荒庄、进攻、防守和进度。比率均按该侧参赛副数计算，平均和牌所得和责任损失只取对应事件的和牌结算项。进度采用未过滤的本人视角，时点取事件后的版本与本人累计舍牌数，单张杠不补计作舍牌。均值只含达成样本，未知与未达成分列。详见[评测指标](AI设计.md#evaluation)。
- 单副评测有完整组时，`summary.paired.dian_pao_reduction` 和 `dian_pao_saved` 分别给出**基线减候选**的点炮率差和每副点炮支出差，正值表示改善。点炮率差乘 100 即百分点，点炮支出仅取本人放炮时的和牌项实付，未放炮记零。两者均含 `mean_delta,ci95,evidence,unit,samples,resamples`，整组抽样方式与净分差相同。一风赛双方副数可能不同，省略这两个单副配对指标。
- `summary.paired.mean_delta` 是每个配对中候选减基线的平均净分差。按整组牌墙种子有放回抽样 2,000 次，取均值差的 2.5% 和 97.5% 分位数作为 `ci95`。完整组少于两组或存在失败时区间为 `null`。区间缺失或包含零时 `evidence` 为 `insufficient`，其余为 `positive_interval` 或 `negative_interval`。小样本的区间仅供调试。
- `summary.quality` 汇总完整组的决策数、验证副数、出现分歧的配对数，以及失败组和异常分类。`simulations` 统计双方各副全部座位实际试跑的模拟分支数，`fallbacks` 统计 L4 或 L5 回退到 L3 的次数。单副有模拟或回退时，在 `search` 中列出这两项。可选的 `timing` 分两侧记录目标座位从获取视角、评价到选定动作的耗时，按 `turn,claim,rob,hai_di` 分类。仅一个候选的决策单列 `forced`。每类含 `count,median_us,p95_us`，无样本的类别省略。
- 输入错误返回 `INVALID_PARAMS`，在 `play` 调用返回 `FORBIDDEN`。实验内出错时检查 `result.status`。全部完成为 `ok`，部分完成为 `partial`，全部失败为 `failed`。同一种子的八副必须全部通过才计入汇总，无成功组时两侧统计为 `null`。`failures[]` 保留失败种子及原因，策略或动作错误另附目标位、实验侧、步骤、已尝试动作和失败前牌谱。不会换用备用策略。修复后使用原配置重跑，保持庄家安排不变。

<a id="research"></a>
### 8.4 武汉麻将牌理研究

四种方法只接受 `study`，无需当前副，也不修改当前副。在 `play` 下返回 `FORBIDDEN`。成功结果含 `version:1`。[牌理与实验结果](武汉麻将牌理.md)和[报告生成步骤](../README.md#research)使用下面的接口。

#### research.payoffs

[结算请求](../examples/research-payoffs.jsonl)要求 `ruleset,winner`，可选 `rules`、`enumerate`（默认 false）及 `cases`（默认空数组）。`payers` 从和家下家开始依次列出三家，所有三元数组按此顺序。每个情景包含以下字段。

| 输入 | 含义 |
| --- | --- |
| `name,fan` | 非空且唯一的情景名和三笔已计番的非负整数，各不超过 65535。包含庄闲、牌型、来源等影响 |
| `wind_hand,previous_jin_ding,lai_bonus` | 风一色直接金顶、上副金顶者、风癞或将癞。默认 false、null、false |
| `closed,kong_only` | 未开口未开杠、仅开杠的付款家名单，不能重复或相交。其他付款家视为已开口 |
| `liable` | 已判定实际承担责任的付款家，按人去重。三份名单默认均为空，均不能含和家 |
| `sure_gain,miss_loss` | 立即和牌收入与继续后失败的净损失，均取非负整数，最大 65535，默认 0 |

`grid` 给出无倍数的 1,331 个三笔番数组合，10 代表 10 番及以上。`eligible,gold` 是通过六番线和金顶的组合数。`single_increment,common_increment` 统计第一笔加一番和三笔各加一番的收益增量频数。`multipliers` 单独枚举 540 组状态，`by_payment,interim_by_payment` 各统计 1,620 笔。频数没有按实战概率加权。`enumerate:true` 额外返回两张表的 `rows`。

`cases[]` 回显 `case`。`passes_fan,jin_ding,base,multipliers` 分别表示是否够番、是否金顶、基础分和逐笔倍数。`payments_before_liability` 是转移责任前按座位列出的金额。`delta` 是分摊后四家增减的精确分数，`gain` 是和家收入。`increment` 前三项分别只给对应的一笔加一番，末项三笔各加一番，跨金顶时重算倍数。`interim_payments` 独立展示途中结算的三笔金额，不计入 `gain`。`break_even` 返回 `(sure_gain + miss_loss) / (gain + miss_loss)` 的约分结果，超过 1 表示无法打平，未够番为 null。此接口不验证牌型、承包触发或实际可达性。

#### research.self_play

[全排列内战](../examples/research-self-play.jsonl)必填 `ruleset,baseline,candidate,wall_seeds,bot_seed`。牌墙种子为非空、无重复的十进制字符串数组。选填 `rules,previous_jin_ding,workers,capture_per_tag,records`。两种策略必须是 L5 配置对象，均用完整记忆 M4 和相同搜索预算。可分别设版本与风格。与分支接口共用 `mode:"l5_peers"`，关闭对手水平与个人风格估计。`workers` 是正整数，默认 1，实际并发受可用并行度限制。

- `walls[]` 依照输入顺序从 A 轮庄。每面牌墙独立运行 16 副，`tables[].lineup` 的四个字符按座位 A 到 D 排列，字符 A 代表基线，B 代表候选。`results` 记录各家精确净分、和牌项、和家、来源及责任等。`records:true` 附带完整 `record`，默认省略。任一副未完成或重放不符则整个请求报错。`games,verified_replays` 在结果顶层。
- `summary.compositions` 按全桌候选人数 0 到 4 汇总。`summary.effects` 按另外三家采用候选策略的人数 0 到 3 汇总。固定其余三家，只替换目标座位，`paired.mean_delta` 为候选减基线，`changed_net` 是净分有变化的配对数。每面牌墙各有 4、12、12、4 对。
- `opportunities` 统计有选择时的机会，可同时命中多个标签，未命中时省略该键。`capture_per_tag` 为每个标签最多导出的局面数，默认 1，取 0 只计数。先保留每墙每类随机优先值最低的一条，再跨墙取最小的若干条，机会多的墙更容易入选。`examples[]` 提供从零开始的 `wall_index`、配桌、`rev`、座位、原选动作和可独立执行的 `request`。请求默认 8 组，含当时本人视角和合法动作，不含原牌墙种子。

| 标签 | 选择时的含义 |
| --- | --- |
| `first_open,fourth_open,third_suit` | 可首次开口、可开第四口、已有两口且固定组与来牌同一数牌花色。后两者不保证最终达成全求人或下雨 |
| `pi,last_lai,add_kong` | 可以单张杠皮、单张杠最后一张癞子、加杠 |
| `six_gap,gold_gap` | 普通硬自摸小和口径下，对三家最低番恰好差一番到 6 或 10，且有提高固定番的候选。未要求已经听牌 |
| `win_or_pass,small_win` | 当前可和、当前可和小和 |
| `rain,push` | 有候选会漏下雨、可投皮且有推金义务 |

#### research.branch

[配对分支](../examples/research-branches.jsonl)要求 `position,players,actions,sample_seed,samples`。`position` 为与 `ai.simulate` 同口径的单家完整决策视角，只支持当前牌谱规则。`players` 为按 A 至 D 排列的四个 L5 配置对象，限制同内战。`actions` 至少两个不同的合法动作，可以只测子集。`sample_seed` 为十进制字符串，`samples` 为 1 至 256 的整数。可选 `sample_offset`，默认 0，最后一个绝对编号不超过 2³²−1。`max_steps` 为 1 至 512，默认 256。`workers` 同内战。`sampling` 默认为 `peers`，按公开牌线索推断未知牌，设为 `uniform` 可均匀分配起点未知牌。该设置不改变 L5 内部的决策算法。

每个样本重建一次未知牌，复制后分别固定目标家的第一步。同期其他响应和后续决策照常执行。`assumptions` 记录其他人不可见的私人历史按空处理，净分从决策时点计至本副终局。`samples[].net` 按输入动作顺序返回精确分数。任一动作未终局时整组为 null，`status` 为 `truncated`，只汇总完整组，另列 `complete_samples,truncated_samples`。`results[].stats` 为每个动作的统计，无完整组时为 null。`comparisons[]` 按左减右给出配对分差及 `better,equal,worse` 次数。

内战和分支都提供 `quality` 的决策、搜索、实际模拟和回退次数。`attack` 统计和牌、大和、硬和与金顶等，`defense` 统计点炮、被抢杠、承包等。`free_deal_in` 单列点炮但和牌项实付为零的次数和比率。`mean_paid` 按全部样本平均和牌项实付，`mean_interim` 单列途中净收付。事件可能重叠。`paired` 按整面牌墙或整组未知牌样本重抽 2,000 次，独立组数不足 2、有搜索回退或有截断时 `ci95` 为 null。

<a id="defense"></a>
#### research.defense 与内战防守对照

[单步诊断](../examples/research-defense-branches.jsonl)必填 `position,profile,bot_seed,rev`。`position` 采用当前牌谱规则的本人完整 `turn` 视角。`profile` 为 L5、M4 的策略对象，`rev` 使用出手前的版本。`probe_samples` 可选，8 至 256，默认 48。它控制每张舍牌的响应模拟次数，配对续打的组数和步数取自 `profile.budget`。

返回 `selected` 原 L5 动作。无符合条件的改打机会时 `plan:null`，否则 `plan` 给出各打法的选牌和目标家。`small_raw,small,feed` 为 null 时保留原动作。`detail[]` 按舍牌列出向听、进张、是否允许改打、预计支出和 `by_seat`。逐家统计当张获胜次数 `wins`、比例 `win_rate`、对本人这一笔的数字番数均值 `mean_fan` 与有效次数 `fan_count`、当张和牌时本人平均实付 `mean_paid_on_hit`、全部样本下平均实付 `expected_paid`、实际吃碰杠次数 `claims` 等。`review` 展示原动作与替代动作的配对续打均分、最差分差与点给目标家时的平均成本。`truncated` 标记复核不完整。

[`research.self_play` 示例](../examples/research-defense.jsonl)可传 `defense` 对象。此时基础 `baseline,candidate` 必须是完全相同的 L5 配置。`defense.baseline` 默认 `standard`，`defense.candidate` 必填，`defense.probe_samples` 同单步诊断。可选策略有 `standard` 原 L5、`attack` 牌效优先、`fold` 避炮优先、`small_raw` 直接放小、`small` 复核后放小、`feed` 引导吃碰。详见[选牌条件](AI设计.md#stop-loss)。

- 相同 L5 路径共享计算，改打前复制整局，16 种配桌各自重放。`quality` 按实际执行次数统计，另列 `response_trials,review_pairs,truncated_reviews`，零值省略。有复核截断时不计算区间。`weak_hand,small_raw,small,feed` 标签按机会采集，可重叠，`examples[].diagnose` 可复算原决策。`request` 仍用于强制首个动作后的普通同级 L5 分支。
- `walls[].tables[].attempts[]` 仅记录实际改打。`original,pick.tile,pick.target` 是原舍牌、替代牌和目标家，`response` 为该牌的获选响应，无人响应时省略。`summary.effects[].interventions` 分别统计两侧改打的副数 `hands`、次数 `attempts`、当张点炮 `hits`、点给目标 `target_hits`、目标低成本命中 `target_cheap`、目标吃碰杠 `target_claims`、当张合计实付 `paid` 等。`target_cheap_rate,heavy_rate` 分母均为改打次数，无尝试为 null。
- `cheap` 按本人和牌项实付不超过 40 分统计，包含 `free` 零赔。`heavy` 按至少 100 分统计。`lost_wins,gained_wins` 统计同墙仅原策略或仅候选和牌的配对，`avoided_large,added_large` 比较两侧整副和牌项有无重赔，`changed_walls` 只计至少一对净分变化的牌墙。
- `research.branch` 中，普通舍牌的 `results[].immediate` 按实际获胜座位统计该张的点炮次数及实付，仅取完整组。`stats.defense.large_payment` 统计本副和牌项重赔，`comparisons[].left_only_wins,right_only_wins` 统计仅一侧本人和牌的组数。

## 9. 错误与业务结果

`error` 含稳定的机器码 `code`、中文说明 `message`，可选 `details` 提供字段路径或当前版本。客户端根据码处理，不依赖中文文案。

| 错误码 | 处理建议 |
| --- | --- |
| `INVALID_JSON`、`UNSUPPORTED_VERSION`、`UNKNOWN_METHOD`、`INVALID_PARAMS` | 检查报文、版本、方法、字段、牌码或张数 |
| `ID_CONFLICT`、`STALE_REV` | 重新读局面，使用新请求编号和当前版本 |
| `GAME_NOT_FOUND`、`GAME_EXISTS`、`FORBIDDEN` | 核对进程、对局及权限，不泄露其他座位信息 |
| `WRONG_PHASE`、`NOT_YOUR_TURN`、`ILLEGAL_ACTION` | 保持原状态，在本人视角重新取合法动作 |
| `POSITION_CONFLICT` | 研究输入自相矛盾，先用校验接口定位 |
| `INCOMPATIBLE_REPLAY`、`REPLAY_MISMATCH` | 检查版本及第一个无法重放的步骤 |

“不能和”“信息不足”“检查发现第五张牌”“用例断言失败”均是成功执行请求后得到的业务结果。`error` 用于无法完成该请求的情况。任何 `error` 都不能部分改变对局。
