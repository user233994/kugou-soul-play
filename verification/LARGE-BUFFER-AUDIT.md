# JBL 大缓冲与设置页返回按钮修复审计

日期：2026-10-22（本地 Asia/Shanghai）

## 范围与用户现场保护
- 接续会话 `01a12f64-24c7-7253-bfcd-a9f0d9dbcf3f` 中未完成的 500／1000 ms 检查；进度条修复此前已在 SeekResponsive 中完成。
- 用户在旧会话明确禁止联网，并于 2026-10-22 主动暂停、交由检查。本次通过只读 UI 和日志确认播放器暂停且独占设备已释放后，使用隔离的本地合成静音测试。
- 未暂停／恢复／切歌／修改用户运行中的程序，未覆盖 `<旧版便携目录>`。
- 原始 `Soul-player` / `KugouMusic.NET-master` 的 1426 文件哈希基线与此前发布的 8 个 ZIP 均受完整性保护。

## 可复现故障与原因
1. 旧版发布 host 在 JBL 96 kHz 上：20、200 ms 冷启动及播放中切换正常；500、1000 ms 均只渲染一次，随后设备事件等待超时直至 `STREAM_ERROR`。
2. 独立的原生 WASAPI 静音探测进一步测得：500／1000 ms 事件驱动请求虽初始化成功，但硬件时钟为 0；不能仅凭 Initialize 成功或队列中有 PCM 就判断可播放。
3. 500 ms 容量、正常 10 ms 设备周期、非事件驱动补充方式下，JBL 时钟持续推进且能持续提交数据。1000 ms 同路径初始化明确返回 `AUDCLNT_E_BUFFER_SIZE_ERROR`（`0x88890016`）。
4. 原实现把配置的设备容量同时作为完整传输包和事件周期，并在初始化成功后依赖此事件，不支持上述大缓冲用法。

证据：`large-buffer-jbl-before-matrix.json/.log`、`large-buffer-jbl-transport-probe.json/.log`。独立回归在旧代码上失败，见 `large-buffer-regression-red.json/.log`；不是只从日志猜测。

## 最小生产代码修改
音频引擎只改 `Soul-engine/libraries/soul-audio-desktop/src/wasapi_exclusive.rs`：
- 0／自动及 ≤200 ms 保留事件驱动路径；>200 ms 改用正常设备周期和 `GetCurrentPadding`，每次只请求实际可写帧数。
- 大缓冲容量与传输周期分离，定时驱动容量上限 500 ms；保留初始化拒绝时重试设备默认值及对齐重建逻辑。
- 1000 ms 偏好不重写；JBL 实际协商到 500 ms，输出提示沿用真实 `GetBufferSize`。
- 保留原 PCM 帧边界、编码、欠载回填、SRC 和解码逻辑；不重置解码器来掩盖故障。
- 以实际服务周期配置渲染线程优先级；事件句柄按所选模式创建和释放。

新增可选静音硬件回归：`Soul-engine/libraries/soul-audio-desktop/tests/exclusive_buffer_hardware.rs`。
新增发布组件测试：`verification/LargeBufferPlaybackProbe`；增加本版打包说明路由和完整性验证。

### 用户追加的设置页修复
- 原 `SettingView.axaml` 的“返回”按钮位于右侧滚动内容内，滚动后随标题一起消失。已用旧发布 DLL 的实际编译视图复现，不是缺少导航方法。
- 仅修改 `Views/SettingView.axaml`：右侧加固定标题行，把原返回按钮移到滚动区外，继续绑定原 `MainWindowViewModel.NavigateBackCommand`。其余设置控件、保存逻辑、导航服务不变。
- 新增隔离 `verification/SettingsBackProbe`，不运行应用启动、歌曲／登录服务，也不打开声卡。旧发布视图滚出屏幕的复现通过；最终发布 DLL 在浅色／深色和 900×620、800×600、1100×720 窗口下共 6 项固定可见、真实原生命令点击返回测试通过。见 `settings-back-old-scroll-repro.json` 和 `combined-published-settings-back.json`。

## 修复后验证
- Rust 桌面引擎单元测试：**149 通过、0 失败、31 忽略**；IPC host 单元测试：**7 通过**。
- 同一个大缓冲硬件回归由红转绿。500／1000 ms 均持续消费 PCM；供数中断 850 ms 后同一流重新回填，恢复后欠载次数不再增长，且无需暂停／重开。见 `large-buffer-starvation-green.json/.log`。
- 实际发布 host 的 JBL 96 kHz、Realtek 48 kHz 各完成 4 个冷启动和 6 个连续切换场景，**共 20 场景通过**；无终端错误、无等待超时。500／1000 ms 走定时驱动，矩阵旧字段 `events_ok` 仅检查渲染计数增长和无超时，不能解释为设备事件通知计数。
- 实际发布 adapter/host 的 JBL 自动采样率、3000 ms 预读、本地 WAV／FLAC 各 6 个场景通过：大缓冲启动、500→1000 切换、播放中跳转、暂停释放／暂停跳转、恢复、自然结束一次。见 `combined-published-adapter-wav.json`、`combined-published-adapter-flac.json`（最终合并包重跑）。
- 进度条控制器 19 项、原生路由指针 18 项通过；实际 PlayerViewModel 的 Soul/WAV、Soul/FLAC、BASS/WAV 各 5 项通过，沿用正常 Realtek 输出作回归。见 `large-buffer-seek-controller.json`、`large-buffer-seek-pointer.json`、`combined-published-seek-*.json`（最终合并包重跑）。

### 实际容量
| 设备 | 请求 500 ms | 请求 1000 ms | 输出采样率 |
|---|---:|---:|---:|
| JBL Tour One M3 | 500 ms | **500 ms（偏好仍为 1000）** | 96 kHz |
| Realtek | 约 501.33 ms（对齐） | **约 501.33 ms（偏好仍为 1000）** | 48 kHz |

## 发布一致性
- 最终合并包 `LargeBuffer-SettingsBack` 相对 SeekResponsive，只更新应用 DLL／对应 PDB（设置页 XAML）、原生 host（大缓冲）、说明及清单；`SimpleAudio.dll` 与所有其他应用／原生依赖逐字节不变。
- 本轮生产改动共两个文件：独占引擎 `.rs` 和设置页 `.axaml`；另有可选测试、打包说明路由与验证脚本。原始源码及旧 ZIP 保留；已完成的 `LargeBuffer` 音频修复包也保留不覆盖。
- 发布 host SHA-256：`e0dfd3420492bc4999c2bd4a2c6c52a7dfc674de74f9a97dc05cb82269737744`。
- 生产文件修改前 SHA-256：`048ae82a922f1145f1bbad6c56b5a8559b6513f42933b1c34f028963f39240f7`。
- 最终源码对应、ZIP CRC／清单哈希、旧 ZIP／部署／原始源码保护结果，以 `verification/combined-integrity.json` 为准。

## 明确边界
- 不宣称真实 1000 ms 已可用；本版明确限制为 500 ms 定时驱动容量，而不强迫不工作的事件周期。
- 静音短时硬件及故障注入测试，不等于任意设备／负载保证或主观听感验收；不能证明这是 20 ms 反复卡顿的唯一原因。
- 不包含在线登录／搜索／曲库启动测试。整个任务使用缓存依赖和本地工具，无互联网访问。
