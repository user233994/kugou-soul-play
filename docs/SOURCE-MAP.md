# 源码地图与修改入口

界面基线为 Linsxyx / KugouMusic.NET（KA Music）原 README 标识 v4.1.0 的 master 快照，确切 tag / commit 未知。

## 启动 / 进程边界

- C# / Avalonia 主程序：`KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/`。
- 播放后端选择：应用的 `Services/PlaybackCoordinator.cs`。
- Soul C# 适配层：`KugouMusic.NET/src/Libraries/SimpleAudio/Soul/`。
- 独立 Rust 播放进程：`Soul-engine/applications/playback-host/src/main.rs`，本地进程协议，不是公开 Web 服务。
- 原 BASS 后端保留，切换后端需要重启。

## 音频

| 内容 | 主要文件 |
| --- | --- |
| Windows 独占 / 格式查询 / 事件与定时驱动 | `Soul-engine/libraries/soul-audio-desktop/src/wasapi_exclusive.rs` |
| 解码流、SRC、旁路与相位选择 | `Soul-engine/libraries/soul-audio-desktop/src/sources/local.rs` |
| libsoxr 相位数值映射 | `Soul-engine/libraries/soul-soxr/bridge.c` |
| libsoxr Rust 封装与构建 | `Soul-engine/libraries/soul-soxr/src/lib.rs`、`build.rs` |
| r8brain FIR 相位适配 | `Soul-engine/libraries/soul-r8brain/bridge.cpp`、`src/lib.rs` |
| 音频设置选项 / 应用 | `KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/ViewModels/SettingViewModel.Soul.cs` |
| 独立 profile / portable.mode | `KugouMusic.NET/src/Libraries/SimpleAudio/Soul/IntegrationProfile.cs` |

## 进度条与设置返回

- 控制器：`KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/Services/PlaybackSeekController.cs`。
- 原生滑块控件：`KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/Controls/PlaybackSeekSlider.cs`。
- 应用于底栏及对应播放视图；音量滑块保留原行为。
- 固定设置返回：`KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/Views/SettingView.axaml`，固定标题行 + 下方内容 ScrollViewer。

## FM：两轴九种组合

| 轴 | 值 |
| --- | --- |
| mode | `normal = 红心`、`small = 小众`、`peak = 速览` |
| song_pool_id | `1 = 风格`、`0 = 口味`、`2 = 探索` |

使用已有同一 `/v2/personal_recommend` 调用，不是新增九个接口。
本项目原 API 已有 mode 与 songPoolId，补充 Explore 与完整的 UI 选择。

- 模型：`Models/PersonalFmModels.cs`。
- 选项 / 加载禁用 / 组合文案：`ViewModels/DailyRecommendViewModel.cs`。
- 卡片 / 竖排字 / 灰色滑块：`Views/DailyRecommendView.axaml`。
- 拖动预览、释放吸附、键盘与取消：`Views/DailyRecommendView.axaml.cs`。
- 上述路径均相对 `KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/`。

## 便携首次默认

- 参数源：`config/portable-defaults.json`。
- 加载优先级：`KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/Services/SettingsService.cs`。
- `scripts/package.py` 将参数复制到便携根目录，并生成标记和启动脚本。
- 仅新便携配置导入；已有数据库 / 旧 JSON 迁移优先，恢复默认仍为原类默认值。

## 补丁与上游更新

`patches/Soul-engine.patch`、`patches/KugouMusic.NET.patch` 是相对提供的本地原始快照生成的文字补丁。
它们不是相对“上游最新版本”的保证，不能把模板仓库地址或本地快照当作确定 commit。

新文件的传统 unified diff 以 `/dev/null` 表示；可逐块审阅，或在匹配快照上使用 `git apply`。
二进制依赖 / 资源不包含在文字补丁中，完整对应源码与资源在仓库目录内。
上游功能合并应人工确认冲突，再分别回归音频与 UI，避免直接覆盖本版便携默认和适配层。
