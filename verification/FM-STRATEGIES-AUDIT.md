# FM 推荐策略、竖排滑块与便携默认配置审计

日期：2026-10-22，Asia/Shanghai；最终变体：`FmStrategies-Defaults`。

## 本地参考与参数对应
只读参考 `../md3Music-rust-local-force`，不修改或编译该参考项目，不复制其实现代码。
- `lib/modules/personal_fm/personal_fm_page.dart` 的 `_modeOptions` / `_songPoolOptions` 定义：normal＝红心、small＝小众、peak＝速览；0＝根据口味、1＝根据风格、2＝探索。
- `kugou_api_server/rust/src/modules/fm.rs` 的 `build_personal_fm_params` / `handle_personal_fm` 使用同一 `/v2/personal_recommend`，路由 `persnfm.service.kugou.com`，将 `mode` 和 `song_pool_id` 独立放入请求体。
- 参考项目还定义了 radio 档，本轮按用户指定只做三档 × 三策略，未额外引入第四档。
- 本项目已有同一请求端点和前两个推荐池。新增 `Explore=2` 后，复用现有预览、播放会话、下一首／补歌和不喜欢上报；API 层、HTTP 签名和音频引擎不修改。

## 用户确认的最终外观
用户查看独立、无联网／声卡的实际编译视图后确认“可以，很好”。最终版不是三个分离按钮：一个 Radio 卡片向左扩大 48 px，左栏约 32 px 宽；无竖线，跑道两端全圆角。
- 三档单列，文字“风／格、口／味、探／索”上下竖排。
- 一个灰色滑块表示当前选择，点击／拖动／键盘可切换；松手吸附，常规跳转 160 ms 过渡。
- 拖动不重复请求；失去捕获、禁用、卸载或 DataContext 切换取消手势。
- 修正已有 loading 属性未及时通知 `CanEditFmConfiguration` 的问题，避免在正在更新时接受重复编辑。

## 音频默认配置及隐私边界
仅从用户实际使用的播放器数据库只读提取允许的音频字段。设备缓冲 200 ms、预读 3000 ms、soxr／maximum、minimum、自动采样率、独占和自动设备切换启用、歌曲音质 high。
- 输出为 `config/portable-defaults.json`，复制到便携包根目录；包含音频参数及银灰薄荷／关闭自动更新，不含真实 token、userid、私有设备 ID／名称、登录缓存或路径。
- `SettingsManager.Load` 优先读取已有 SQLite 设置，其次迁移旧 JSON，最后才在新便携配置中读取包默认值。只首次应用并保存；现有设置不合并、不覆盖。
- 启动脚本在没有数据库／旧配置时复制同一默认文件；直接运行 EXE 由同一加载逻辑处理。非便携或默认文件缺失保持原程序默认行为。

## 修改范围
本轮应用生产修改仅五个已有文件：
1. `Models/PersonalFmModels.cs`：推荐池枚举与文字。
2. `ViewModels/DailyRecommendViewModel.cs`：三策略选项、显示与加载通知。
3. `Views/DailyRecommendView.axaml`：共用卡片内的竖排跑道。
4. `Views/DailyRecommendView.axaml.cs`：单滑块指针／键盘与动画。
5. `Services/SettingsService.cs`：不覆盖现有设置的便携默认加载。
另有默认配置 JSON、打包说明／脚本、隔离验证工具。原始项目、md3Music 参考源码、已交付的 12 个 ZIP 和音频引擎均受哈希保护。

## 最终发布文件验证
- `fm-final-published.json`：32 场景通过。九种组合分别覆盖真实现有 Request／RecommendClient／PersonalFmService 的预览、会话、下一首／补歌、不喜欢；另验证实际编译界面的点击、拖动、取消、越界、禁用、键盘和重复进入。
- 九种请求均由测试中的 `IKgTransport` 捕获，返回本地夹具。没有互联网，也不等于九种组合的服务端推荐内容已实测。
- `fm-final-defaults-*.json`：七组、35 项检查通过；新配置、空库、有配置、部分配置、旧 JSON、缺默认文件、非便携，及修改后重启不被重置。
- `fm-final-settings-back.json`：浅色／深色 × 三个尺寸的固定标题、真实原生返回点击共 6 项通过。
- `fm-final-seek-wav.json`、`fm-final-seek-flac.json`、`fm-final-seek-bass.json`：实际发布 PlayerViewModel 和播放器各 5 场景，共 15 项通过。Soul 用闲置 Realtek、200 ms 设备缓冲和 3000 ms 预读；没有触碰用户的 JBL 播放。
- 发布音频 host、SimpleAudio、KuGou.Net 及其他依赖与前版逐字节相同。前版大缓冲故障注入和单元验证结果继承；本轮没有重新修改或宣称扩展音频设备上限。
- 最终 ZIP CRC、manifest 哈希、对应源码、允许的默认字段、旧 ZIP 和原始／参考源码保护结果见 `verification/fm-defaults-integrity.json`。

## 未测试与交付限制
不测试在线启动、登录、曲库、服务端 FM 推荐质量、主观听感或任意负载保证。便携默认文件是新的初始设置，不携带用户账号；若复制旧 `data`，其中偏好和登录由旧配置自行保留。
