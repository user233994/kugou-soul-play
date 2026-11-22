# SeekResponsive 离线验证摘要

日期：2026-10-21。只修改隔离集成目录 `Soul-Kugou-Integration`；不覆盖用户运行目录。

## 已确认的原因
1. 原 `OnCurrentPositionSecondsChanged` 在 UI 线程同步 `_player.SetPosition`；Soul 的私有 IPC 等待/原 BASS 的定位工作会占住调用者线程。
2. 原 16ms 播放进度轮询写回真实/缓存位置，`IsDraggingProgress` 没有被播放滑块手势设置。真实鼠标路由测试先预览 142.069 秒，再模拟一次旧缓存轮询，值立即回到 80 秒。
3. 初期仅发送 Thumb.DragDelta 的测试不足以说明框架不支持拖动。后续真实 PointerPressed/PointerMoved/PointerReleased 路由证明：原 Track 的范围和值同步正确，单独使用旧 Slider 时也可以拖动。不能把“缺 Track 绑定”当作根因。

## 实现
- 播放专用 `PlaybackSeekSlider`：捕获整个 hit area 的指针，保持抓取偏移，拖动只预览、松手提交；取消捕获、禁用、卸载或换歌会正确释放。
- `PlaybackSeekController`：调用者线程立即发布目标，一条后台 worker 合并连续请求，合作取消尚在等待的旧请求；版本号阻止旧完成/错误覆盖新目标。
- 已接受 IPC 命令不等于完成定位：保持 pending，等实际位置匹配；15 秒未确认则恢复实际位置并提示。
- 暂停时主进度计时器停止，新增只在 pending 时运行的 50ms 确认计时器。Soul 的底层状态仍按原 100ms 缓存轮询。
- 歌曲加载锁与跳转串行，换源/停止/退出使待处理请求失效；不强行中断已开始的同步 native/IPC 调用。
- 保留原 BASS 转场取消/reset，并保持音质换源流程的恢复位置→开始输出顺序。
- 四个实际播放 XAML 改为该控件和 OneWay 显示绑定；共用 SliderPlayer 样式以及音量/设备/SRC/登录偏好不改。

## 本地测试证据
- `SeekControllerProbe`：19 个控制器回归通过。包括先预览后阻塞后端、拖动只提交一次、最后目标优先、取消、旧错误抑制、暂停确认、超时、换歌、无效输入、时长边界、退出与重复轮询。
- `SeekUiProbe`：原生 Avalonia 隔离窗口的 18 个回归通过。使用真实 PointerPressed/Moved/Released 路由（不是仅 Thumb.DragDelta），覆盖 Player/Light/Dark/Compact、滑块子元素、外部拖动、抓取偏移、触摸、键盘、丢失捕获、禁用、换控件、卸载、换歌与双视图同步。没有注入全局鼠标事件。
- `SeekPlaybackProbe`：实际 PlayerViewModel + 原生播放滑块 + Soul 适配器/发布 host，合成本地 WAV 与 FLAC；预读 3000ms、Realtek 实际独占 48kHz/200ms/9600帧。两个格式各 5 个场景通过：拖动预览/松手定位、暂停确认、堵住自有 IPC 时 UI 不阻塞且最后位置胜出、换源取消、退出取消。
- 同一实际 VM/滑块测试对保留的 BASS 后端也通过 5 个场景。BASS 无 Soul 独占周期参数，不能将这一结果称作 BASS 的 200ms/3000ms 测试。
- 已直接加载新版包内实际 `KugouAvaloniaPlayer.dll`、`SimpleAudio.dll` 和发布 host 重跑以上硬件组件测试：Soul/WAV、Soul/FLAC、BASS/WAV 共 15 个场景全部通过。实际发布应用 DLL SHA-256 为 `6e440e6fc5f7ab0b1c53d1840b156790755aa61ef9338555731e57901e19f581`。测试窗口中拖动预览更新实测约 9ms；这是组件显示赋值耗时，不是物理音频跳转延迟或整机高负载保证。
- 最终 ZIP CRC、全部清单文件哈希、源码对应和旧版保护结果以本地 `seek-responsive-integrity.json` 为准；便携包不含用户数据、日志或测试 profile。
- 原始源码哈希基线 1426 个文件检查：0 修改。历史 ExclusiveRecovery 的 Rust/host/IPC 生产源码哈希也未变化。

## 未覆盖 / 未宣称修复
- 没有启动整个应用的在线推荐/登录初始化，也没有联网请求；组件窗口仅使用隔离本地配置。
- 没有夺取用户的 JBL 独占输出。JBL 96kHz、500/1000ms 的现场故障仍需用户先主动暂停/释放设备后直接复现和验证。
- 已有故障记录是渲染一次后连续等待设备事件超时，并非证实固定小队列导致所有大周期不可用；Realtek 48kHz 的冷启和播放中切换矩阵均推进且事件持续。
- 本版不改变 Rust 的渲染恢复策略，不解决驱动事件永久停止；也不宣称先前持续卡顿已彻底解决。
- 预览立即更新不代表解码器/服务器已完成定位；支持继续交互但不保证音频瞬时跳转。
- 不保证高 CPU 使用下永不欠载、不使用整曲下载代替流式播放、不擅自改用户缓冲设置。

## 离线重跑
使用本地已缓存 SDK 和依赖；restore 的源必须指向一个本地空目录，禁止回退互联网。Rust 如需重编译必须 `--offline --locked`。
`SeekControllerProbe` 和 `SeekUiProbe` 运行各自 csproj；`SeekPlaybackProbe` 参数：host绝对路径、本地90秒音源、明确未占用Realtek端点ID、JSON报告路径、隔离profile路径；可加 `--bass`。
实际系统设备不符合时应跳过硬件测试并记录原因，不能切换到用户正在听的设备。
