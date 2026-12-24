# 武汉麻将 · 口口番

四人武汉麻将规则引擎，提供 Rust 库和标准输入输出上的 JSON Lines 协议。支持玩家分视角操作、指定种子或牌墙、回放分支和不完全信息分析。仓库附带本机单人 Web 牌桌，使用同一个 Rust 引擎。

[规则配置](docs/规则配置.md) · [引擎设计](docs/引擎设计.md) · [AI 设计](docs/AI设计.md) · [AI 配对评测](#arena) · [训练进度与产物](docs/训练进度与产物.md) · [武汉麻将牌理](#research) · [向听数用例](cases/向听数用例.md) · [协议与示例](docs/JSON-Lines-协议.md) · [规则用例 v0.4](docs/武汉麻将口口番-规则用例.md) · [竞赛规则 PDF](docs/武汉麻将（推广）竞赛规则（试行%202025%20版）.pdf)

**训练已完成到 [M16](docs/动作估值可信度.md)，本机试玩使用 [M13-A](#本机-m13-a-试玩)。** M16 在弱桌保留了收益，常规桌仍有少出手而错过盈利机会的问题。[阶段索引与恢复说明](docs/训练进度与产物.md)汇总每轮结论、模型依赖和外接盘校验方法。

## 在电脑浏览器中对战

### 本机 M13-A 试玩

连接 MC200Pro，在仓库根目录执行 `npm --prefix web run start:m13`，看到启动地址后打开 [M13-A 牌桌](http://127.0.0.1:8788/)。三家对手固定使用同一份冻结的 M13-A，各自只能看到本座信息，每副最多各采纳一次模型 A 以外的备选。新对局可以调整座位、庄家、赛制、规则和牌墙种子。建议先用训练时的默认规则。算牌辅助保留公开信息和听牌分析，隐藏旧等级建议。

本机服务只监听回环地址。启动脚本使用 Rust、Node、uv 和本机已有的 Python 3.12、PyTorch 2.15.0、NumPy 2.5.4 缓存。模型目录默认为 `/Volumes/MC200Pro/mahjong/m13-01`，同一父目录需要保留 A、B1、C1、M12 和训练来源记录。启动时核对权重，加载失败会报错。试玩牌谱单独存放在 `/Volumes/MC200Pro/mahjong/play-m13a`，保存每副各座的改打位置，刷新及分支可恢复。关闭服务后再断开外接盘。

浏览器回归测试可在服务启动后进入 `web` 执行 `MAHJONG_M13_URL=http://127.0.0.1:8788 node --test tests/m13.test.mjs`，会产生独立测试牌谱。

### 原有牌桌

需要 Rust 1.88 以上和 Node.js 22.12 以上，开发时使用 Node.js 24。在仓库根目录运行以下命令，首次安装后可省略第一行。

```sh
npm --prefix web ci
npm --prefix web start
```

`npm start` 使用 Rust 的 release 构建，首次编译稍久。打开 [本机牌桌](http://127.0.0.1:8787)。首次进入会随机开一副，由你坐东家当庄。单击选中手牌，再次点击打出。特殊牌选中后可明确选择是否补牌。四家拿齐起始手牌（庄家 14 张，闲家各 13 张）后立即公开第 54 张牌作为指示牌，牌墙剩 82 张。庄家可以先查看皮子和癞子，再决定出牌或杠牌。按「新对局」可改座位、庄家、机器人策略和种子。

- **一风赛**在「新对局」选择。一圈四庄，四圈一风。默认每副轮庄，共 16 副。勾选「庄家和牌连庄」后，庄家和牌继续坐庄，保留小和庄家 1 番，番数不累加。闲家和牌或荒庄才交庄，末庄也可以连庄。积分从 0 开始，允许负分，同分并列。侧栏可查看四家排名和每副账单。
- **规则设置**在「新对局」里，可改 19 项或一键恢复默认。开局后点侧栏的调节图标查看本副规则。每副牌谱都保存生效值，刷新、重开、分支和下一副沿用这份配置。要比较不同规则，用「沿用本副种子」另开对局。
- **机器人策略**可一键设置三家，也可点「分座设置」分别选择。更换自己的座位时，原来坐在那里的机器人和你换座。开局后，将鼠标移到侧栏策略或对手名牌上可查看各家配置。
- **感知与记忆**可为每家单独选 M0 至 M4，也可同步给其他两家。默认 M4 完整感知。要模拟会算牌、记不住谁打过什么的玩家，选择 L2，在「感知与记忆」中选 M4，把「弃牌归属」改成「不记」。桌面弃牌仍全部计入。改成「每家最近 1 张」可以保留最近一张的归属。详见[感知预设](docs/AI设计.md#perception)。
- **打法风格**可为 L3、L4、L5 分座位选择。默认均衡，进攻型更积极吃碰、追进张，防守型更重视点炮和承包风险，做大牌型在前中盘更看重清一色、碰碰和等路线。
- **对手建模（L5）**沿用 L4 v9 的搜索，分别观察每家吃碰、弃幺九字和弃将的习惯，调整模拟时的动作概率。完整记忆时还能利用同一风里该座位此前的公开记录。默认使用[个人打法 v1](docs/AI设计.md#personal)。选用「风格估计 v2」可根据公开行为估计每家的打法倾向。[自我对战校准与实战结果](docs/AI设计.md#styles)。选用[武汉策略 v3](docs/AI设计.md#wuhan)会同时比较开口、逐家够番、投皮补与不补、扣皮及杠癞。[大和路线 v4](docs/AI设计.md#routes)还会比较吃碰、过牌和舍牌后，能否保留接近成牌的碰碰和、清一色、将一色或风一色。[牌效分析 v5](docs/AI设计.md#efficiency)在模拟前比较门子的未见进张、复合拆法和下一步牌效。
- **高级 AI（L4）**默认用 L3 选出最多 3 个动作，再从本人视角模拟同一批未知牌。按原始模拟净分改选时，要求配对净分差的 95% 区间下界大于零。可分座设置模拟打法和 4、8、16 或 32 组。默认使用第 4 版「比赛名次」和 8 组。它沿用第 3 版的持牌推断，在一风赛中根据公开分差和剩余庄次评估预计名次。名次提升的配对区间下界大于零时，才调整原来的净分建议。实验选项 v5 按牌河前三张弃牌估计各家打法，v6 还会参考副露、可能的拆搭和本风内已结束各副的公开行为。v7「稳定模拟」沿用 v6 的对手估计，先试半数样本，改选前再用剩余样本复核，设置的组数是上限。v8 沿用 v7 的决策流程，按全求人新规则重训了对手识别和模拟打法。v9「攻防评估」还会逐张估计即时点炮损失，在不退向听、不减少活听张数的前提下考虑更安全的舍牌。也可切回「持牌推断」「牌形攻防」「基础随机」。[选择依据与局限](docs/AI设计.md#l4)
- **中级 AI（L3）**有和必和。逐张比较自摸和各家点炮能否够番，考虑清一色、碰碰和等做牌方向，根据对方开口、记住的弃牌和墙余调整攻防。会评估第三口供牌、全求人、抢杠和帮对手补番的风险。选最高分动作，同分取第一项。[评分依据与局限](docs/AI设计.md#l3)
- **初级 AI（L2）**有和必和。根据向听数、未见进张、开口和公开番数评价动作，比较吃碰后的可选打法，估算杠牌收益，兼顾推金和下雨。少数评分接近的动作会按权重抽选。
- **基础随机（L1）**默认开启。有和必和，优先补皮子和红中，尽量留癞，打牌时考虑下雨和推金。吃、碰、点杠和过按可用动作随机选择。
- **完全随机（L0）**对引擎返回的合法动作等概率抽取，包括过牌和打出特殊牌不补。相同牌面的普通舍牌只是一种动作。
- **暂停和单步**控制自动行牌。没有时限。真人只有过牌可选时自动过，有选择时停下等待。一次单步处理一次行牌或一个完整的响应窗口。
- **秘密响应**在同一局面收齐三家选择。对局和普通复盘只展示生效动作，完整牌谱保留过牌和未胜出的选择。
- **过水与见字和**采用默认规则时，放过非金顶后只可和金顶点炮，放过金顶后不能再和点炮。本人摸牌、补牌或吃碰生效后解除。见字和（碰碰和持癞全听）只能自摸或抢杠。
- **全求人**须四组明开并单钓，暗杠不算。默认点炮和计大和，自摸不计全求人。只有二五八点炮才检查全求人承包，打牌前已全是普通二五八可豁免。
- **下雨优先**。清一色第四组仍同色时，按要求打出同色二五八让该家和牌，免本张全求人承包。第三口供牌者仍承包。可在「牌谱 → 导入牌谱」打开[五条点炮示例](examples/rain-replay.json)，第 24 步可从西家视角改打。详见[规则](docs/规则配置.md#承包与下雨)和[策略评测](docs/AI设计.md#rain)。
- **抢杠**固定按大和处理，默认仅对加杠者加点炮 1 番，可叠加全求人。可选按自摸计，三笔各加 1 番，排除全求人。三家各满 6 番才能和，再由加杠者承包。抢杠不受过水和见字和限制，放过抢杠不触发过水。杠上花、海底默认各另加自摸 1 番。
- **算牌辅助**按本人视角计算。轮到你选择时可切换 L2 至 L5 建议，默认 L2。选中「L5 建模」后展开「各家选牌习惯」，可查看本副记录、此前副数和动作权重。切换「风格估计 v2」可查看三家的风格估计。选择「武汉策略 v3」可查看已模拟的投皮、留癞等选择，展开逐家番数和初筛评分。选择「大和路线 v4」可查看各牌型的向听数、未见进张、可和张数，以及哪些吃碰会放弃做大和的机会。选择「牌效分析 v5」可对比打出不同牌后的门子、复合拆法及二阶进张。选中 L4 时按默认预算模拟，可切换「统一攻防」「分家 v5」「分家 v6」「稳定 v7」「重训 v8」「攻防 v9」对照同一步的建议。v9 对入围的普通舍牌可显示本张点炮风险、预计损失和本副预测净分。v7 起还会显示两批各用了多少组、是否提前结束及改选复核结果。展开「各家模拟打法」查看证据、等级估计和模拟分配。可查看平均净分、区间、和牌率、点炮率以及是否改选的理由。展开比较可预览各动作的向听数、未见进张和理由，L3、L4 另展示攻防取向、听张来源与风险扣分。切换建议不会出牌或更改对手等级。直接选中手牌还可查看打出后的听牌来源，特殊牌按不补计算。未见牌包含他家暗牌。公开番数只含开口和杠，推金提醒按配置决定是否另计庄家番。
- **复盘**可从记录中点入，按步播放、拖动进度或从选定步骤改打。右上角的重开图标使用同一副的种子和初始分数。两种操作都保留原牌谱。结算后才开放全知视角和完整牌谱导出。「下一副」会按规则确定庄家、累计得分并继承上一副金顶信息。

### 复现实验

在「新对局」中选东家、东家庄、基础随机，牌墙种子填 `42`，机器人种子留空。开局即亮出白板，红中、发财、白板是皮子，东风是癞子。选中发财，便可选择「杠并补牌」或「打出不补」。用相同种子重开可比较两个分支。

牌墙种子是十进制字符串，与 JSON Lines 的 `seeded` 一致。机器人种子默认由牌墙种子派生，也可单独指定。每次决策按座位和引擎版本号分流，同一规则、策略版本、初始设置和真人动作序列可以复现整副。改变速度、暂停、刷新和分析均不消耗随机数。种子本身可用于推算牌墙，请仅将本机牌桌用于自娱和研究。

服务只监听 `127.0.0.1`，可通过 `MAHJONG_PORT` 改端口。每次操作后完整牌谱写入仓库下的 `.mahjong/`，可通过 `MAHJONG_DATA` 改目录。浏览器在当前站点保存最近 50 副索引和速度、暂停状态，刷新后恢复最近一副。导出的 Web 牌谱含初始配置、累计分和完整手牌信息，其中的 `record` 可供引擎 `replay.load` 使用。导入时请选择完整的 Web 牌谱。

### Web 开发与验证

服务运行时可另起终端执行 `npm --prefix web run dev`，前端开发服务器会将 `/api` 转发到本机 8787 端口。静态文件和浏览器依赖只用于 Web 版，默认构建仍为标准输入输出程序。

```sh
cargo test --locked --features web
cargo clippy --locked --features web --all-targets -- -D warnings
npm --prefix web test
```

最后一条命令会构建前后端、使用临时目录和随机本机端口，调用已安装的 Google Chrome 执行无头对局测试。

## 在命令行试用规则引擎

在仓库根目录用支持 Rust 2024 edition 和 let chains 的工具链（Rust 1.88 或以上）运行。

```sh
cargo build --locked --release
./target/release/wuhan-mahjong play < examples/play.jsonl
./target/release/wuhan-mahjong play < examples/ai.jsonl
./target/release/wuhan-mahjong play < examples/l3.jsonl
./target/release/wuhan-mahjong play < examples/l4.jsonl
./target/release/wuhan-mahjong play < examples/perception.jsonl
./target/release/wuhan-mahjong study < examples/study.jsonl
./target/release/wuhan-mahjong study < examples/simulation.jsonl
```

- [对战示例](examples/play.jsonl) 用种子 `"42"` 开局。第 0 步已公开指示牌 `7z`，A 首打 `4w`，三家过，B 摸到 `3z`。对比最后两行响应，公开事件隐藏新摸到的牌，B 的视角显示它。
- [AI 示例](examples/ai.jsonl) 先查 L1 的开局评价，再让 A 打出 `4w`。对同一局面的 B，机器人种子 `"17"` 下 L0 选择过，L2 选择吃并给出杠红中补牌的后续计划。末行独立比较两种舍牌，L2 选择打九万进听。详见[策略协议](docs/JSON-Lines-协议.md#ai)。
- [L3 示例](examples/l3.jsonl) 先看同一张四条为什么只有自摸或 D 点炮够番。再比较两个 L3，完整感知记得 B 最近打过西，选择打西。M0 忘记弃牌和墙余，在并列的南和西中按候选顺序打南。
- [L5 牌效示例](examples/l5-efficiency.jsonl) 使用 `{"level":5,"version":5}`，复算第 5 副吃一万后的 34 饼和下一巡摸五饼后的选择。
- [L5 大和路线示例](examples/l5-routes.jsonl) 使用 `{"level":5,"version":4}`。对照 v3 和 v4 在吃、碰、过牌和舍牌时的选择，另含牌形已听但不够番、喂第三口、牌型重叠和点炮风险示例。
- [L5 武汉策略示例](examples/l5-wuhan.jsonl) 使用 `{"level":5,"version":3}`。前两行固定牌墙种子 `77025` 的起手，对比 v2 和 v3 的模拟候选，其余示例展示单癞与双癞、吃牌后暗杠，投皮改变对手够番与本人赔付的两种局面，以及同一手牌选择过或碰的实战反例。
- [L5 风格示例](examples/l5-styles.jsonl) 比较同级的均衡、进攻、防守和做大牌风格，以及 L5 v1 和 v2 的选择。传 `{"level":5,"version":2,"style":"defensive"}` 可让本人偏防守，同时启用对手风格估计。
- [L5 个人打法示例](examples/l5.jsonl) 用同一局面对照 L4 v9、L5 和 M0，再用一风赛的第二副比较是否保留个人历史。可用 `{"level":5}` 选择，查看 `search.personal`。
- [L4 v6 行为校准示例](examples/l4-strength.jsonl) 用相同牌面对照仅看本副、有此前三副摘要和有限记忆的估计。最后一行复算强手桌种子 22029 的分歧。普通决策使用 `{"level":4,"version":6}`。
- [L4 v9 攻防评估示例](examples/l4-defense.jsonl) 对照 v8 与 v9，包含模拟没抽到点炮、主动换牌和防守失误。传 `{"level":4,"version":9}` 或在新对局中选择「攻防评估 v9」。[训练、预测误差和实战收益](docs/AI设计.md#defense)
- [L4 v8 新规重训示例](examples/l4-retrained.jsonl) 同一张二条，v7 选择过，v8 选择碰。传 `{"level":4,"version":8}` 或在新对局中选择「新规重训 v8」。[训练过程与实战结果](docs/AI设计.md#retraining)
- [L4 v7 分批复核示例](examples/l4-stability.jsonl) 展示提前结束、通过复核、两批分歧、末庄和连庄的处理。传 `{"level":4,"version":7}` 启用。
- [L4 分家模拟示例](examples/l4-opponents.jsonl) 用同一局面比较 v4、v5 和只有近期记忆的 v5。查看 `search.opponents` 中的三档权重。实战可显式指定 `{"level":4,"version":5}`。
- [L4 比赛局势示例](examples/l4-placement.jsonl) 前三行保留第 4 版牌谱口径，依次评估首圈领先、末庄领先、末庄落后。最后一行按新规则复算末庄领先。运行 `./target/release/wuhan-mahjong study < examples/l4-placement.jsonl`，对照 `search.wind`、`candidates[].estimate.wind` 和最终选择 `probability:1`。[牌例和取舍](docs/AI设计.md#placement)
- [L4 示例](examples/l4.jsonl) 对比开局打发财是否补牌。`switch` 根据模拟改选不补，`keep` 因区间包含零保留补牌，`limit` 因模拟步数不足退回 L3。`adaptive` 用第 2 版重新评估 `switch` 的局面。`inferred` 展示第 3 版如何根据 C 家两口筒子推测清一色方向，查看 `search.inference` 可比较各家的权重。
- [记忆对照](examples/perception.jsonl) 在同一局面比较三种 L2。打西后，准确统计但忘记归属的玩家估计有 15 张未见进张，M1 估计 17 张，M0 估计 18 张。
- [模拟示例](examples/simulation.jsonl) 的 `rank` 用 32 组相同起点比较打发财不补、补牌和打四万。查看 `estimate.ranking` 的平均净分与放炮损失，再看 `estimate.pairs` 的配对分差和 95% 区间。仅研究模式支持，详见 [`ai.simulate`](docs/JSON-Lines-协议.md#simulation)。
- [研究示例](examples/study.jsonl) 无需开局。依次演示皮癞映射、下雨信息不足、统计未见牌、分来源听牌、杠上花判和、向听数与进张、内置用例。请求 `a2` 中 A 听 `4t`，B 点炮时对 D 只有 5 番，D 点炮时三家都达到 6 番。
- [`analysis.shanten`](docs/JSON-Lines-协议.md#shanten) 在 `play` 和 `study` 模式均可用。`a4` 只查距离，双癞时普通一向听，特殊来源零向听。`a5` 展开进张，保留两张孤将有 18 张未见进张。传入 14 张组合位置的手牌还可比较各舍牌后的结果。

交互调用可直接运行 `cargo run --quiet --locked -- study`，每次输入一行 JSON，按回车读取响应。例如下面两行分别查询翻红中的映射、运行五个已收录的用例。

```jsonl
{"v":1,"id":"1","method":"rules.tiles","params":{"indicator":"5z"}}
{"v":1,"id":"2","method":"case.run","params":{"ids":["M01","M02","B12","T03","T04"]}}
```

也可以在 Rust 中用 `wuhan_mahjong::Engine::play()` 或 `Engine::study()` 创建进程内实例，调用 `request(serde_json::Value)` 或 `line(&[u8])`。

<a id="research"></a>
## 武汉麻将牌理与 L5 内战

[牌理研究](docs/武汉麻将牌理.md)记录六番、金顶、开口倍数的条件收益，以及 2,560 副四家 L5 内战和四个局面的分支对照。[防守研究](docs/武汉麻将牌理.md#defense)对照主动放小炮、避炮、进攻和引导吃碰。[研究接口](docs/JSON-Lines-协议.md#research)只在 `study` 中使用，无需开局。

```sh
cargo build --locked --release --bin wuhan-mahjong
mkdir -p .mahjong/research
cat examples/research-payoffs.jsonl examples/research-self-play.jsonl examples/research-branches.jsonl | ./target/release/wuhan-mahjong study > .mahjong/research/results.jsonl
node examples/research-report.mjs examples/research-branches.jsonl < .mahjong/research/results.jsonl > .mahjong/research/report.html
```

在浏览器中打开 `.mahjong/research/report.html`。调整三笔番数和开口状态算收益，展开内战结果可下载指定局面的复算请求。若只想看结算表，第一条管道仅输入 `examples/research-payoffs.jsonl` 即可。重跑全部内战耗时较长。

**复现 8.3 主动止损实验**　完成上面的 release 构建后执行以下命令。只复算八个局面时，第一行只输入 `examples/research-defense-branches.jsonl` 即可。

```sh
cat examples/research-defense.jsonl examples/research-defense-branches.jsonl | ./target/release/wuhan-mahjong study > .mahjong/research/defense.jsonl
node examples/research-report.mjs examples/research-defense-branches.jsonl < .mahjong/research/defense.jsonl > .mahjong/research/defense.html
```

报告可以切换对手打法，核对指定对手收到小炮的次数、重赔次数和本人整副净分。实验仅在研究模式运行，普通对局继续使用原来的 L5。

**复现 8.4 门子与二阶进张**　[实验结果](docs/武汉麻将牌理.md#efficiency)分开报告四家 L5 内战与单个局面的配对续局。第一条命令只复算两次决策。

```sh
./target/release/wuhan-mahjong study < examples/l5-efficiency.jsonl
cat examples/l5-efficiency.jsonl examples/research-efficiency.jsonl examples/research-efficiency-branch.jsonl | ./target/release/wuhan-mahjong study > .mahjong/research/efficiency.jsonl
node examples/research-report.mjs examples/l5-efficiency.jsonl examples/research-efficiency-branch.jsonl < .mahjong/research/efficiency.jsonl > .mahjong/research/efficiency.html
```

<a id="arena"></a>
## 四家 AI 配对评测

用 [`arena.run`](docs/JSON-Lines-协议.md#arena) 比较两个策略或两种记忆设置。默认对同一副牌墙，固定庄家与三名对手，依次把候选和基线放在 A 至 D 各打一副。每个种子共 8 副。统计目标座位的净分差，按种子整组抽样。每副都重放核对。

```sh
cargo build --locked --release
mkdir -p .mahjong/arena
./target/release/wuhan-mahjong study < examples/arena-benchmark.jsonl > .mahjong/arena/bench.jsonl
node examples/arena-report.mjs < .mahjong/arena/bench.jsonl > .mahjong/arena/report.html
```

- [arena-routes.jsonl](examples/arena-routes.jsonl) 对比 L5 v4 和 v3 的大和、和牌、点炮和净分。报告将首次换舍牌时的点炮与后续点炮分开统计。[实战结果与复现方法](docs/AI设计.md#routes)
- [arena-wuhan.jsonl](examples/arena-wuhan.jsonl) 比较 L5 v3 与 v2 在均衡桌、不同风格桌、混合桌、搜索型对手桌和一风赛的表现，另含 v3 自身对照。[评测结果与复现方法](docs/AI设计.md#wuhan)
- [arena-styles.jsonl](examples/arena-styles.jsonl) 先固定等级比较三种风格与均衡型，再固定本人风格，比较 L5 v2 和 v1 的净分、和牌与点炮情况。[风格评测](docs/AI设计.md#styles)
- [arena-personal.jsonl](examples/arena-personal.jsonl) 含四家 L5 自身对照、对三家 L5、强手桌、混合桌和一风赛，另有两组跨副历史对照。可在报告中下载牌谱和首次分歧的复算请求。[L5 评测方法与结果](docs/AI设计.md#personal)
- [小样例](examples/arena.jsonl) 只跑 16 副，适合检查新配置。[三组评测](examples/arena-benchmark.jsonl) 共 1,056 副，依次检查自身对照、L2 与 L1、同为 L2 时 M4 与 M0 的差别。详见[首轮结果与局限](docs/AI设计.md#arena-results)。
- 把输入换成 [arena-l3.jsonl](examples/arena-l3.jsonl) 可复跑 L3 自身对照及三组 L3 对 L2 实验，共 3,104 副。[保留集结果与得失牌例](docs/AI设计.md#l3-results)中三组分差区间均包含零，目前未证实 L3 有稳定得分优势。
- [arena-l4.jsonl](examples/arena-l4.jsonl) 用原版 L4 的两种模拟预算对照 L3，共 256 副。默认 8 组时，L4 每副平均多得 4.53 分，95% 区间包含零。[分差与决策耗时](docs/AI设计.md#l4-results)
- [arena-l4-model.jsonl](examples/arena-l4-model.jsonl) 用 128 个牌墙种子比较 L4 第 2 版、第 1 版和 L3。三种桌型共 6,144 副，报告含六组分差及耗时总表。[对手动作预测和实战结果](docs/AI设计.md#model-results)
- [arena-l4-inference.jsonl](examples/arena-l4-inference.jsonl) 固定模拟打法，比较 L4 第 3 版的持牌推断与第 2 版的均匀采样，三种桌型共 3,072 副。[暗手预测误差与实战结果](docs/AI设计.md#inference-results)
- [arena-strength.jsonl](examples/arena-strength.jsonl) 对比 v6、v5、v4 在强手桌、混合桌和基础桌的单副收益，以及允许连庄的一风赛成绩。[arena-history.jsonl](examples/arena-history.jsonl) 单独检验跨副历史。可将两份请求依次输入 `study`，再将结果合并交给报告脚本。[识别误差、实战收益和局限](docs/AI设计.md#strength-results)
- [arena-defense.jsonl](examples/arena-defense.jsonl) 重点对照三名 L3 对手，另含混合桌、基础桌和连庄一风赛。报告列出净分差、点炮率降幅和每副少赔的分数及其 95% 区间。
- [arena-retrained.jsonl](examples/arena-retrained.jsonl) 在相同新规则下比较 v8 和 v7，并用混合桌对照默认 v4。报告按单副和整风分别展示净分差与区间。
- [arena-stability.jsonl](examples/arena-stability.jsonl) 比较 v7、v6 和默认 v4，另在混合桌直接对照 L3。报告包含模拟用量和改选次数。[不同种子下的稳定性、配对净分和名次](docs/AI设计.md#stability-results)
- [arena-opponents.jsonl](examples/arena-opponents.jsonl) 比较统一攻防、按各家弃牌估计、离线已知等级。两批混合桌的分差方向相反，全 L3 桌出现退步，默认保留 v4。[预测误差、实战收益与复验](docs/AI设计.md#opponent-results)
- [arena-placement.jsonl](examples/arena-placement.jsonl) 在开启连庄的一风赛中对比 L4 第 4 版和第 3 版，分别用小预算和默认预算。报告同时给出净分、平均名次、第一名比例、按名次改选的次数和[名次变化的配对区间](docs/AI设计.md#placement)。
- [l4-repeat.jsonl](examples/l4-repeat.jsonl) 可直接交给 `wuhan-mahjong study`。同一手牌的三个候选，只改连庄开关。`rotate` 选杠发财补牌，`repeat` 选打发财不补，可在 `estimate.repeat` 查看本副均分与连庄贡献。
- [arena-wind.jsonl](examples/arena-wind.jsonl) 比较每副轮庄和允许连庄两种赛制下 L3 与 L2 的表现。每个起始种子共 8 场。报告按整风比较总净分，另列平均名次、第一名比例和每副均分。[赛制、连庄模拟与结果](docs/AI设计.md#wind)
- 只运行评测需要 Rust。最后一行可选，用 Node.js 生成离线报告。浏览器打开 `.mahjong/arena/report.html`，展开最大绝对分差可下载两份牌谱请求。有分歧时还可下载复算请求，用 `./target/release/wuhan-mahjong study < 下载的文件.jsonl` 查看两套策略在同一局面下的动作及理由。
- 评测在独立实例运行，不改当前桌。原始结果和 HTML 含完整研究牌谱与种子，请留在可信环境。Rust 调用方也可直接使用 `wuhan_mahjong::arena::run(&params)`。

## 上层如何驱动一副牌

1. 每副创建独立的 `play` 实例，调用 `game.create`。真人对战建议用 `{"kind":"random"}`，固定种子和指定牌墙适合研究。
2. 用 `game.view` 读取每个座位的 `position` 和 `legal_actions`，绑定玩家身份后只发送对应视角。禁止玩家直接访问进程。上层决定是否用同一份 `position` 请求算牌辅助。
3. 单人阶段用 `game.act`。舍牌或加杠后的响应阶段分别保密收集另外三家意图，用 `game.resolve` 一次提交。无响应填 `pass`。用 `ai.decide` 获取指定策略的动作，或用 `ai.evaluate` 只查询评价。完全随机补位也可沿用 `game.random_action`。
4. 每次写入使用最新的 `expect_rev`，同一命令重试时保持相同的 `id` 和内容。终局从 `outcome` 读取四家净分、下一庄和上一副金顶信息。分值保留分子分母。
5. 上层负责持久化。完整牌谱含手牌、种子和牌墙，只有研究进程或已终局的可信上层能导出。在新的 `study` 进程中调用 `replay.load`，指定 `until_rev` 可从该版本继续推演。

## 规则回归

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

`case.list` 收录的 **326 个编号均可执行**，共 488 个子例。规则部分 230 个编号、348 个子例，分为[首批数据](cases/regression.jsonl)和[场景数据](cases/scenarios.jsonl)。[向听数与策略对照](cases/shanten.jsonl)包含 96 个编号、140 个子例。同一编号下的所有子例都通过才算通过。见[核对记录与已确认裁定](cases/规则核对.md)。

| 已接入的编号 | 检查内容 |
| --- | --- |
| P01–P34 | 34 种指示牌映射 |
| F01–F07、K01–K24 | 发牌、首打、吃碰杠、补牌与开口 |
| L01–L17 | 癞子的替代范围、面子和 258 将 |
| H01–H20、B01–B18、G01–G13 | 整手判和、软硬、大和、将牌及全求人牌型 |
| S01–S23、T01–T07 | 起和门槛、逐家番数和分值 |
| M01–M17 | 番数明细、倍数、金顶、七皮十杠、推金和三阳 |
| W01–W19 | 秘密响应、截和、抢杠、过水与见字和 |
| R01–R22 | 下雨、承包、陪包、全将豁免和精确分摊 |
| E01–E09 | 海底、荒庄、轮庄与下一副开局 |
| XT01–80、XV01–08、XP01–08 | 两种向听数、各牌型路线、进张、实牌上限、输入与递推检查、留将开口和投皮对照 |

在 `study` 模式按编号复查，或运行 `cargo test --locked --test protocol built_in_cases` 检查整个目录。

```jsonl
{"v":1,"id":"review","method":"case.run","params":{"ids":["K22","W04","M16","E02","XT36","XT71","XV08","XP05"]}}
```

每行数据含 `id/method/params/expect`。局部题可指定对手暗杠组数补足番数。需要真实行牌的题在独立牌局里执行。内置数据随程序编译，临时研究也可以直接调用 `case.run` 传入只读内联用例。

## 首版边界

- 常规算牌不自动补全未知牌。未见张数是牌墙可用张数的上界。研究模式下的模拟满足牌张数量与可见局面的约束，未按他家历史行为推断暗牌，也不保证能从开局重建同一条行牌记录。
- 下雨、全求人豁免等责任需要当时的手牌或行牌记录。独立分析缺少依据时保留 `missing` 和空结算。推金计入庄家番，不计硬和。全桌每两家都满 6 番后才解除义务。轮到出牌时始终可以打特殊牌不补，墙余 13 张时不得补牌。承包和陪包另行判定，见设计第 7 节。
- 引擎按副执行，Web 和评测共用[赛程及积分](src/competition.rs)。超时及改报策略、裁判处罚由上层负责。[AI 策略模块](src/ai.rs) 已支持 L0 至 L5。L2、L3 只估算一次补牌，L3 用公开信息估计风险。L4 按当前牌局的[公开线索](docs/AI设计.md#inference)推断各家持牌，采用轻量的牌形与风险评价模拟后续打法，实际对手的选择和未公开的历史责任可能不同。开启连庄时，L4 第 3 至 9 版和 L5 会对庄家和牌的分支多模拟一副。L4 第 4 至 9 版和 L5 使用当前四家积分估计比赛名次，未模拟到终场的样本根据剩余庄次近似计算。评分细节和评测方法见 [AI 设计](docs/AI设计.md)。
