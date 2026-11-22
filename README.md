<div align="center">
  <img src="KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/Assets/ka-logo.png" alt="KA Music upstream logo / 原项目标识" width="112" />
  <h1>Soul × 酷狗 · Soul × Kugou</h1>
  <p><strong>Windows 独占输出与重采样集成版<br />Windows exclusive playback &amp; resampling integration</strong></p>
  <p>.NET 10 · Avalonia · Rust · Windows x64 Portable</p>
</div>
[快速开始 / Quick Start](#quick-start) · [原项目对照 / Upstream Comparison](#comparison) · [页面展示 / Screenshots](#screenshots) · [音频设置 / Audio](#audio) · [常见问题 / FAQ](#faq) · [本地开发 / Build](#build) · [致谢 / Credits](#credits)

这是一份修改自 **Linsxyx 的 KugouMusic.NET（KA Music）v4.1.0**、接入 **soulaudio 的 Soul 音频引擎**的独立集成版。保留原界面、酷狗 SDK 与日常播放框架，补充 **WASAPI 独占、soxr / r8brain 重采样、相位选择及独立缓冲设置**。

This is an independent integration based on **Linsxyx’s KugouMusic.NET (KA Music)** and **soulaudio’s Soul audio engine**. It retains the upstream UI, Kugou SDK and everyday playback framework, while adding **WASAPI exclusive output, soxr / r8brain resampling, phase selection and separate buffer controls**.

主要面向没有小尾巴、使用电脑内置声卡或独立DAC耳机接口的听众，希望让现有硬件获得一条更可控、减少 Windows 共享混音干预的播放路径。软件不能替代 DAC、耳放或耳机，也不保证每台电脑都有可听见的提升。

The focus is on listeners without an external dongle DAC who use a computer’s built-in sound card or headphone output: a more controllable playback path with less interference from Windows shared-mode mixing. Software cannot replace a DAC, amplifier or headphones, and an audible improvement is not guaranteed.

> 本项目不是酷狗官方客户端，也不是两个上游项目的官方发行版。本版新增功能的问题请反馈到本仓库，不要求原作者为这些改动负责。<br />
> This is neither an official Kugou client nor an official release of either upstream project. Please report integration-specific issues to this repository, not to the original authors.

<a id="upstream-version"></a>
## 修改来源与版本 / Upstream and Version

界面修改基线是 **Linsxyx / KugouMusic.NET（KA Music）**。



<a id="quick-start"></a>

## 快速开始 / Quick Start

| 步骤 / Step | 中文 | English |
| --- | --- | --- |
| 1 | 将 Windows x64 便携包**完整解压到新目录**，不要只复制 EXE。 | **Extract the entire Windows x64 portable archive to a new directory**; do not copy only the EXE. |
| 2 | 运行 `KugouAvaloniaPlayer.exe` 或 `启动-Soul酷狗.cmd`，无需另装 .NET 运行时。 | Run `KugouAvaloniaPlayer.exe` or `启动-Soul酷狗.cmd`; the portable package includes the .NET runtime. |
| 3 | 正常登录后使用在线曲库与 FM；本地歌曲可沿用原项目的未登录播放功能。 | Sign in for online music and FM. The upstream ability to play imported local music without signing in is retained. |
| 4 | 使用 Soul 后端，播放时检查侧栏是否显示**实际独占输出**。从 BASS 切换后端需要重启。 | Use the Soul backend and check that the sidebar reports **active exclusive output** during playback. Switching from BASS requires a restart. |
| 5 | 修改重采样 / 相位后应用输出设置，下一次加载音源时生效；同采样率旁路。 | Apply output settings after changing the resampler or phase; they take effect on the next source load. Equal sample rates bypass resampling. |

更新时先退出程序，再把旧包的 `data` 复制到新包，保留个人登录和设置；不复制则使用本版首次默认参数。包内 `portable.mode` 使直接运行 EXE 也使用便携 `data`。

Before updating, exit the player and copy the old package’s `data` folder into the new package to retain your login and settings. Without it, the new first-run defaults apply. The included `portable.mode` also makes direct EXE launches use portable `data`.

<a id="why-use"></a>

- **保留熟悉的桌面体验**：Avalonia 界面、歌单、搜索、歌词和托盘来自原项目。<br />
  **Keep the familiar desktop experience**: the Avalonia UI, playlists, search, lyrics and tray come from upstream.
- **音频链路更可控**：可选 Soul 后端、独占、重采样器、相位、设备缓冲与解码预读。<br />
  **More control over the audio path**: choose the Soul backend, exclusive output, resampler, phase, device buffer and decoder read-ahead.
- **显示实际结果**：源格式、播放流和设备协商输出分开显示。<br />
  **Report actual results**: distinguish source format, playback stream and negotiated device output instead of presenting requested settings as measured device capabilities.

<a id="comparison"></a>
## 原项目与本版对照 / Compared with Upstream

以下以提供的 KugouMusic.NET 源码及 README 为依据，不把原作者已有功能写成本版原创，也不把本版有限验证说成全功能认证。

This comparison is based on the supplied KugouMusic.NET source and README. Existing upstream work is not claimed as original to this integration, and limited testing is not presented as certification of every feature.

| 项目 / Area | 原项目 / Upstream | 最终集成版 / Final integration |
| --- | --- | --- |
| 界面与业务 / UI & SDK | Linsxyx 的 KA Music：账号、曲库、歌单、歌词、桌面交互。<br />Linsxyx’s KA Music: accounts, library, playlists, lyrics and desktop interaction. | 继承这些源码；补充银灰薄荷主题和音频链路状态。<br />Retains this source; adds the SilverMint theme and audio-path status. |
| 播放后端 / Playback backend | 原 BASS / SimpleAudio 框架。<br />Original BASS / SimpleAudio framework. | 保留 BASS，增加独立 Rust Soul 播放 host 与 WASAPI 独占适配。<br />Keeps BASS and adds a separate Rust Soul playback host with WASAPI exclusive integration. |
| 音质与处理 / Audio controls | 原 README 列出歌曲音质、均衡器和智能过渡等。<br />The upstream README describes stream quality, EQ and smart transitions. | 补充 soxr / r8brain / Rubato、相位及缓冲；Soul 尚未桥接全部 BASS DSP / 过渡。<br />Adds soxr / r8brain / Rubato, phase and buffer controls; not all BASS DSP or transitions are bridged to Soul. |
| 私人 FM / Personal FM | 已有 mode 与风格 / 口味推荐池。<br />Existing modes and Style / Taste recommendation pools. | 加入探索，形成三种方式 × 三种模式；卡片内一个竖排跑道滑块。<br />Adds Explore for three strategies × three modes, with one vertical racetrack slider inside the card. |
| 进度与设置 / Seeking & settings | 原播放进度控件；设置返回位于滚动内容中。<br />Original seek controls; settings back button within scrolling content. | 后台 seek、最新请求合并、防旧回报拉回；返回按钮固定顶部。<br />Background seeks, latest-request coalescing and stale-result protection; the back button stays at the top. |
| 配置与更新 / Settings & updates | 原应用设置；Velopack / 上游 Releases 更新流程。<br />Original settings and Velopack / upstream release workflow. | 独立便携数据与首次默认，已有设置优先；没有本版自动更新渠道。<br />Isolated portable data and first-run defaults; existing settings win. No dedicated integration auto-update channel. |
| 平台 / Platforms | 原 README 提供 Windows、Linux、macOS 支持。<br />The upstream README describes Windows, Linux and macOS support. | 本集成便携版主要验证 Windows x64，不借用上游跨平台验证结论。<br />This portable integration is primarily verified on Windows x64; upstream cross-platform claims are not reused as integration test results. |

<a id="screenshots"></a>
## 页面展示 / Screenshots

### 主界面与私人 FM / Main View and Personal FM

Radio 卡片左侧是一列圆角小跑道：“风／格、口／味、探／索”竖排，一个灰色滑块表示选中。点击、拖动和键盘可切换；拖动时只预览，松手吸附并提交一次。

The Radio card contains a slim rounded racetrack on the left. The two-character labels for Style, Taste and Explore are stacked vertically, with one gray thumb marking the selection. Click, drag or use the keyboard; dragging previews the position, and release snaps and submits once.

以下截图是本地离线测试视图，歌曲为夹具，不是个人账号的真实推荐。<br />
These screenshots show a local offline test view with fixture songs, not recommendations from a real account.

![浅色 FM 滑块 / FM strategy slider, light theme](docs/images/fm-light.png)

<details>
<summary>深色主题 / Dark theme</summary>

![深色 FM 滑块 / FM strategy slider, dark theme](docs/images/fm-dark.png)

</details>

<details>
<summary>原项目歌词展示 / Upstream lyrics illustration</summary>

歌词功能与此示意图来自原项目，不是本版重采样或音质验证结果。<br />
The lyrics feature and this illustration come from upstream; they are not evidence of this integration’s resampling or sound quality.

![原项目歌词示意 / Upstream lyrics illustration](KugouMusic.NET/docs/images/lyrics.gif)

</details>

<a id="platforms"></a>
## 下载与平台支持 / Downloads and Platform Support

本版交付的是 **Windows x64 便携包及对应源码**。上游下载入口仅用于来源说明，不是本集成版的更新包。源码可自行构建；发布者可把便携 ZIP 与对应源码放在自己的 GitHub Releases。

This integration is delivered as a **Windows x64 portable package with corresponding source**. Upstream download links identify the original projects; they are not updates for this integration. You can build from source, and publish the portable ZIP with corresponding source in your own GitHub Releases.

**自动更新 / Auto-update**：便携首次参数关闭自动检查，本版没有独立自动更新发布渠道。更新请完整解压新包并迁移 `data`，不要在运行时覆盖程序，也不要混装上游更新。<br />
Automatic checks are disabled in the portable first-run defaults, and this integration has no dedicated auto-update channel. Extract a new package and migrate `data`; do not overwrite a running player or mix in upstream update packages.

<a id="features"></a>
## 核心功能 / Core Features

### 继承自原项目 / Inherited from Upstream

- 登录、搜索、每日推荐、歌单、榜单、歌手与账号信息的 SDK / UI 源码。<br />
  SDK and UI source for sign-in, search, daily recommendations, playlists, charts, artists and account information.
- 本地歌曲、导入文件夹、Jellyfin 媒体库与歌词管理源码。<br />
  Source for local music, imported folders, Jellyfin libraries and lyric management.
- 桌面歌词、托盘、播放队列与原 BASS 后端。<br />
  Desktop lyrics, tray integration, playback queues and the original BASS backend.

保留源码不等于本轮重新测试了所有格式、在线功能或平台；服务端权限仍以账号与平台规则为准。

Retaining the source does not mean that every format, online feature or platform was retested in this round. Service access remains subject to account permissions and platform rules.

### 本版补充与修复 / Additions and Fixes

- **WASAPI 独占与自动格式选择**：独占偏好 / 托盘同步，输出格式按设备实际协商显示。<br />
  **WASAPI exclusive output and automatic format selection**: synchronized preference and tray status, with the actual negotiated format reported.
- **流式重采样**：边接收、边解码、边处理，不要求先下载完整歌曲；同采样率旁路。<br />
  **Streaming resampling**: receive, decode and process incrementally without downloading the whole song first; matching sample rates bypass conversion.
- **独立缓冲设置与供数恢复**：设备容量与解码预读分开，完整音频帧消费，断粮后重建安全余量。<br />
  **Separate buffers and underrun recovery**: device capacity and decoder read-ahead are separate, complete audio frames are consumed, and a safety margin is rebuilt after starvation.
- **进度条与设置返回**：即时拖动预览，松手后台 seek，快速请求只保留最新目标；返回按钮滚动后仍可见。<br />
  **Seeking and settings navigation**: instant drag previews, background seeks on release and latest-target coalescing; the back button remains visible after scrolling.
- **FM 九种组合**：根据风格 / 根据口味 / 探索 × 红心 / 小众 / 速览，沿用已有队列和反馈逻辑。<br />
  **Nine FM combinations**: Style / Taste / Explore × Heart / Niche / Quick Preview, reusing the existing queue and feedback logic.

<a id="audio"></a>
## 音频设置与听感 / Audio Settings and Listening Preferences

### 独占绕过了什么？ / What Does Exclusive Mode Bypass?

**只有实际生效的 WASAPI 独占输出，才绕过 Windows Audio Engine 的共享模式混音路径。** 

**Only an active WASAPI exclusive stream bypasses the Windows Audio Engine’s shared-mode mixing path.** 

启用重采样、数字音量或其他样本处理后，不应称为 bit-perfect；高采样率不能补回录音中不存在的信息。暂停 / 停止后约一秒释放独占设备，恢复时重新获取。

Do not call the output bit-perfect when resampling, digital volume or other sample processing is active. A higher sample rate cannot restore information absent from the recording. The exclusive endpoint is released about a second after pause / stop and reacquired on resume.

### 重采样器怎么选？ / Which Resampler Should I Try?

- **喜欢清脆，可试 `soxr + minimum`（0 相位）。**<br />
  **For a crisper presentation, try `soxr + minimum` (phase response 0).**
- **喜欢“模拟味”，可试 `r8brain`，再比较 `linear` 与 `minimum`。**<br />
  **For the “analog-like” presentation preferred by this integration’s user, try `r8brain` and compare `linear` with `minimum`.**
- 希望使用线性相位处理，可选 soxr 或 r8brain 的 `linear`。<br />
  For linear-phase processing, select `linear` with soxr or r8brain.

这些是**主观听感偏好**，不是算法自带的音效标签或测量结论。本版没有添加模拟电路、胆机失真或磁带效果；差异还取决于录音、实际转换比率、设备和音量。

These are **subjective listening preferences**, not built-in effect labels or measured conclusions. No analog circuitry, tube distortion or tape effect is added. Differences also depend on the recording, actual conversion ratio, output device and level.

“sox 0 相位”的准确含义是 **libsoxr 的最小相位**，设置选 `minimum`：<br />
The precise meaning of “SoX phase 0” here is **libsoxr minimum phase**, selected as `minimum`:

| 设置 / Setting | `phase_response` | 含义 / Meaning |
| --- | --- | --- |
| `minimum` | **0** | 最小相位 / Minimum phase |
| `intermediate` | 25 | 中间相位 / Intermediate phase |
| `linear` | 50 | 线性相位 / Linear phase |

源采样率与播放流采样率相同时不进行重采样；相位与质量用于下一次创建的解码流。本轮没有盲听或主观音质测试。

Matching source and playback-stream sample rates bypass resampling. Phase and quality settings apply to the next decoder stream. No blind listening or subjective sound-quality test was conducted in this round.

### 自动采样率 / Automatic Sample Rate

独占模式下，`0（自动）` 优先设备支持的源采样率；否则选择探测到的最高可用档位，再选择该档的可用输出格式。采样率与位深按有效组合查询，不把不同档位的最大值拼起来。以侧栏实际输出为准。

In exclusive mode, `0 (Auto)` prefers the source rate when the device supports it. Otherwise, it selects the highest available probed rate and a supported output format at that rate. Rate and bit depth are checked as valid combinations, not assembled from unrelated maxima. The sidebar’s actual output is authoritative.

<a id="defaults"></a>
## 便携首次默认参数 / Portable First-Run Defaults

| 参数 / Parameter | 默认值 / Default |
| --- | --- |
| 播放后端 / Playback backend | Soul |
| 独占偏好 / Exclusive preference | 启用 / Enabled |
| 输出采样率 / Output sample rate | 自动 / Auto (`0`) |
| 重采样器 / Resampler | `soxr` |
| SRC 质量 / Resampling quality | `maximum` |
| 相位 / Phase | `minimum`（soxr 0 相位 / soxr phase response 0） |
| 设备缓冲 / Device buffer | **200 ms** |
| 解码预读 / Decoder read-ahead | **3000 ms** |
| 歌曲音质偏好 / Stream quality preference | `high`，与 SRC 质量不同 / separate from resampling quality |
| 自动切换设备 / Automatic device switching | 启用 / Enabled |
| 主题 / Theme | SilverMint（银灰薄荷） |
| 自动检查更新 / Automatic update checks | 关闭 / Disabled |

[config/portable-defaults.json](config/portable-defaults.json) 打包后放在便携根目录，**仅用于没有已保存设置的新便携配置**。已有 SQLite 设置或旧 JSON 迁移优先，稀疏设置也不会被强行合并覆盖。文件不含账号、token、设备私有 ID、个人路径或歌单。

[config/portable-defaults.json](config/portable-defaults.json) is placed in the portable package root and **used only for a new portable profile without saved settings**. Existing SQLite settings or legacy JSON migration take priority; even sparse settings are not forcibly merged with the package defaults. The file contains no account, token, private device ID, personal path or playlist.

无便携标记的开发运行使用独立 SoulKugou 配置目录；“恢复默认”仍使用原 `AppSettings` 默认逻辑，不等于重新导入这份首次文件。设备缓冲容量、解码预读和实际总延迟是不同概念。

Development runs without a portable marker use the separate SoulKugou profile location. “Reset settings” still uses the original `AppSettings` defaults; it does not re-import this first-run file. Device buffer capacity, decoder read-ahead and total observed latency are different quantities.

<a id="developers"></a>
## 开发者入口 / Developer Entry Points

| 路径 / Path | 用途 / Purpose |
| --- | --- |
| `KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/` | 修改后的 Avalonia 客户端 / Modified Avalonia client |
| `KugouMusic.NET/src/Libraries/KuGou.Net/` | 原酷狗 SDK / Upstream Kugou SDK |
| `KugouMusic.NET/src/Libraries/SimpleAudio/Soul/` | C# 播放进程适配 / C# playback-process adapter |
| `Soul-engine/applications/playback-host/` | 独立 Rust 音频进程 / Independent Rust audio process |
| `Soul-engine/libraries/soul-soxr/`、`soul-r8brain/` | 重采样与相位适配 / Resampling and phase adapters |
| `verification/` | 精选离线验证工具源码，无个人测试配置 / Selected offline probe source, without personal test profiles |

文件级改动入口：[docs/SOURCE-MAP.md](docs/SOURCE-MAP.md)；验证范围：[docs/VERIFICATION.md](docs/VERIFICATION.md)（中文）。<br />
File-level modification map: [docs/SOURCE-MAP.md](docs/SOURCE-MAP.md); verification scope: [docs/VERIFICATION.md](docs/VERIFICATION.md) (Chinese).

<a id="build"></a>
## 本地开发 / Local Development

构建需要 **.NET 10 SDK、Rust MSVC 工具链、Visual Studio C++ Build Tools / Windows SDK、CMake 和 Python 3**。本地已用 .NET 10.0.401、Rust / Cargo 1.98.1；这些是实际使用版本，不是对所有版本的兼容保证。

Building requires the **.NET 10 SDK, a Rust MSVC toolchain, Visual Studio C++ Build Tools / Windows SDK, CMake and Python 3**. Locally used versions were .NET 10.0.401 and Rust / Cargo 1.98.1; these are observed tool versions, not a guarantee for every version.

从仓库根目录运行 / Run from the repository root:

```powershell
.\scripts\build.ps1 -Offline
```

`-Offline` 需要依赖已缓存；缺缓存会报错，不会凭空生成或自动联网补包。脚本固定 net10 并关闭裁剪，不要求 .NET 11。输出位于 `release/`，不包含个人配置。

`-Offline` requires cached dependencies; missing packages produce an error rather than being created or fetched automatically. The script pins net10 and disables trimming, so .NET 11 is not required. Outputs go to `release/`, without personal profiles.

必要原生库和语言资源仍在源码中，**不要全局忽略 DLL / EXE / BIN / JSON**。详细命令及打包要求：[docs/BUILD.md](docs/BUILD.md)（中文）。<br />
Required native libraries and language resources remain in the source; **do not blanket-ignore DLL / EXE / BIN / JSON files**. Detailed commands and packaging requirements: [docs/BUILD.md](docs/BUILD.md) (Chinese).

<a id="structure"></a>
## 仓库结构 / Repository Structure

```text
Soul-engine/       Rust 引擎与播放 host / Rust engine and playback host
KugouMusic.NET/    客户端、SDK 与原生依赖 / Client, SDK and native dependencies
config/           安全首次参数、上游来源 / Safe first-run defaults and provenance
scripts/          构建、打包与源码校验 / Build, packaging and source verification
patches/          相对原始快照的文本补丁 / Text patches against original snapshots
verification/     精选离线测试源码 / Selected offline probe source
docs/             详细说明与截图 / Detailed guides and screenshots
licenses/         原始许可证与声明 / Original license texts and notices
```

只整理最终版源码，不夹带旧程序包、用户 `data`、SDK 缓存或历史调试副本。上传请使用这份干净目录的内容；本次没有创建或推送 GitHub 仓库。

Only the final source is prepared, without older binaries, user `data`, SDK caches or historical debugging copies. Upload the contents of this clean directory. No GitHub repository was created or pushed during this work.

上传清单：[docs/GITHUB-UPLOAD.md](docs/GITHUB-UPLOAD.md)（中文）；干净源码可用 `python scripts/prepare_github_source.py --verify .` 检查准备清单。<br />
Upload checklist: [docs/GITHUB-UPLOAD.md](docs/GITHUB-UPLOAD.md) (Chinese). Verify the clean prepared snapshot with `python scripts/prepare_github_source.py --verify .`.

<a id="credits"></a>
## 致谢与灵感来源 / Credits and Inspiration

| 原作者 / Author | 项目 / Project | 来源作用 / Contribution |
| --- | --- | --- |
| **Linsxyx** | [KugouMusic.NET / KA Music](https://github.com/Linsxyx/KugouMusic.NET) | 界面、酷狗 SDK 与原播放框架；v4.1.0 标识的 master 快照。<br />UI, Kugou SDK and original playback framework; v4.1.0-labelled master snapshot. |
| **soulaudio / Soul Player Contributors** | [Soul Player](https://github.com/soulaudio/soul-player) | Rust 音频引擎基础。<br />Rust audio-engine foundation. |
| **Rob Sykes** | [libsoxr 0.1.3](https://github.com/chirlu/soxr) | SoX 重采样库；本版直接使用 C API。<br />SoX resampling library, accessed directly through its C API. |
| **Aleksey Vaneev（Voxengo）** | [r8brain-free-src](https://github.com/avaneev/r8brain-free-src) | 高质量采样率转换器。<br />High-quality sample-rate converter. |
| **zzyoxml** | [md3Music](https://github.com/zzyoxml/md3Music) | 仅核对 FM 参数，不复制实现。<br />FM parameter reference only; implementation not copied. |

**Sample rate converter designed by Aleksey Vaneev of Voxengo.**

保留原项目对 [KuGouMusicApi](https://github.com/MakcRe/KuGouMusicApi) 和 [folia-major](https://github.com/chthollyphile/folia-major) 的致谢，以及第三方源码中的版权声明。这些链接用于来源与致谢，不是本版更新渠道。

The upstream acknowledgments to [KuGouMusicApi](https://github.com/MakcRe/KuGouMusicApi) and [folia-major](https://github.com/chthollyphile/folia-major), along with third-party copyright notices, are retained. These links are for attribution, not integration updates.

<a id="license"></a>
## 许可证与免责声明 / Licensing and Disclaimer

| 部分 / Component | 许可 / License |
| --- | --- |
| KugouMusic.NET 客户端及其 MIT 范围内改动 / Client and changes within its MIT scope | MIT，保留 Linsxyx 版权 / retains Linsxyx’s copyright |
| Soul 引擎与播放 host / Soul engine and playback host | AGPL-3.0-only |
| r8brain-free-src 与适配 / r8brain-free-src and adapter | MIT |
| libsoxr 与适配 / libsoxr and adapter | LGPL-2.1-or-later |
| BASS、.NET、Avalonia 等依赖 / BASS, .NET, Avalonia and other dependencies | 各自原始条款 / their respective original terms |

保留所有原许可证及通知；Windows 的 `soul-engine/soxr.dll` 可替换，附带 libsoxr 原始对应源码。发布二进制时同时提供适用的源码、构建资料与第三方许可。详见 [LICENSE.md](LICENSE.md) 和 [licenses/README.md](licenses/README.md)（中文索引）。

All original licenses and notices are retained. Windows uses a replaceable `soul-engine/soxr.dll`, with original corresponding libsoxr source included. Distribute binaries together with the applicable corresponding source, build information and third-party notices. See [LICENSE.md](LICENSE.md) and [licenses/README.md](licenses/README.md) (Chinese indexes).

音乐内容版权归原平台和权利人；本仓库不提供曲库权限绕过，不包含个人音乐或账号数据。请按账号权限、服务条款与适用法律使用，不将本项目用于侵权或违法活动。

Music rights belong to the original platforms and rights holders. This repository provides no catalog-access bypass and contains no personal music or account data. Use it within account permissions, service terms and applicable law, not for infringement or unlawful activities.

本版不保证在线服务、主观音质提升、全部跨平台功能或任意负载下的稳定性；许可原文适用，README 不构成法律意见。

This integration does not guarantee online services, subjective sound-quality improvements, all cross-platform features or stability under arbitrary load. Original license texts apply; this README is not legal advice.
