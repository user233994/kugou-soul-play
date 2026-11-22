<div align="center">
  <img src="KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/Assets/ka-logo.png" alt="Soul × 酷狗 Logo" width="108" />
  <h1>Soul × 酷狗</h1>
  <p><strong>基于 KA Music 与 Soul 音频引擎的 Windows 独占输出与流式重采样集成版</strong></p>
  <p><em>Windows WASAPI exclusive playback &amp; streaming resampling integration for KugouMusic.NET</em></p>
  <p>.NET 10 · Avalonia · Rust · WASAPI Exclusive · libsoxr / r8brain · Windows x64</p>
  <p>
    <a href="#quick-start">快速开始</a> ·
    <a href="#screenshots">界面预览</a> ·
    <a href="#features">功能亮点</a> ·
    <a href="#audio">音频设置</a> ·
    <a href="#custom-theme">自制主题</a> ·
    <a href="#defaults">默认参数</a> ·
    <a href="#build">本地构建</a> ·
    <a href="#credits">致谢与许可</a>
  </p>
</div>

本项目基于 **[Linsxyx / KugouMusic.NET（KA Music）](https://github.com/Linsxyx/KugouMusic.NET)**（v4.1.0）与 **[soulaudio / Soul Player](https://github.com/soulaudio/soul-player)** 音频引擎整合修改。在保留原项目 Avalonia 桌面界面、歌词、歌单与酷狗曲库体验的基础上，接入独立的 Rust 音频播放进程，新增 **WASAPI 独占输出、soxr / r8brain 流式重采样、相位选择及独立双缓冲设置**。

适合使用电脑板载声卡或桌面 DAC / 耳放的听众，在 Windows 下绕过系统共享混音器的重采样干预，并通过侧边栏实时查看「源格式 → 播放流 → 声卡协商输出」的完整链路状态。

> 本项目为第三方开源集成修改版，使用中遇到本版相关问题请直接提交至本仓库 Issues。

<a id="quick-start"></a>
## 快速开始

1. **完整解压**：将 Windows x64 便携包完整解压到独立文件夹（已内置 .NET 运行时与 `portable.mode` 便携标记，无需安装额外环境）。
2. **启动程序**：双击运行 `KugouAvaloniaPlayer.exe` 或 `启动-Soul酷狗.cmd`。
3. **登录与播放**：登录账号即可使用在线曲库、歌单与私人 FM；本地音乐支持未登录直接导入播放。
4. **确认独占状态**：默认启用 Soul 后端与 WASAPI 独占，播放时可在左侧边栏 **音频链路** 卡片确认是否处于独占输出（暂停约 1 秒后会自动释放声卡，恢复播放时重新获取）。
5. **版本迁移**：升级新便携包前先退出程序，将旧目录中的 `data` 文件夹复制到新目录即可保留账号登录与个人设置。

<a id="screenshots"></a>
## 界面预览

### 主界面、音频链路与私人 FM

左侧边栏集成实时音频链路卡片与独占快捷开关；每日推荐右上角的私人 FM 卡片内置竖排策略滑块（`风格 / 口味 / 探索`），可与 `红心 / 小众 / 速览` 自由组合切换。

![主界面与私人 FM](docs/images/main.png)

### Soul 音频引擎与重采样设置

设置页顶部标题栏与「返回」按钮固定吸顶；默认启用银灰薄荷主题（支持亮/暗模式与自制 JSON 主题导入），可配置播放后端、WASAPI 独占、目标采样率、`soxr / r8brain` 重采样引擎、质量档位与相位响应。

![Soul 音频引擎设置](docs/images/settings-engine.png)

### 输出设备优先级与主题导入

支持按设备优先级（默认：耳机 ＞ 扬声器 ＞ 显示器音频）在插拔时自动切换音频输出；内置银灰薄荷为默认主题，并支持一键导入或切换 JSON 自制主题。

![输出设备路由与主题设置](docs/images/settings-routing.png)

<a id="features"></a>
## 功能亮点

### 本版新增与优化

- **WASAPI 独占与自动采样率**：独占偏好与系统托盘同步；自动采样率（`0`）优先按音源原生采样率直通，设备不支持时自动探测最高可用采样率与有效位深组合。
- **流式重采样与相位切换**：支持边下边播实时重采样，无需等待整曲下载完成；源采样率与输出采样率一致时自动旁路。支持 `libsoxr`（C API）与 `r8brain-free-src` 引擎及相位调节。
- **双缓冲分离与断流恢复**：设备端缓冲（默认 `200 ms`，超过 `200 ms` 自动切换定时驱动兼容路径）与解码预读缓冲（默认 `3000 ms`）独立控制。
- **私人 FM 九种推荐组合**：扩展 `风格 / 口味 / 探索` × `红心 / 小众 / 速览` 两轴组合，卡片左侧单列跑道滑块支持点击、拖动预览松手提交与键盘切换。
- **界面与日常交互改进**：内置「银灰薄荷（SilverMint）」为默认主题并同时适配亮色/暗色切换，支持免编译导入 JSON 自制主题；播放进度条改为即时拖动预览 + 后台异步跳转合并，消除拉回跳帧；设置页返回按钮固定在顶部。
- **双后端并存**：完整保留原项目 BASS 播放后端（需要使用均衡器、倍速或双轨智能过渡时，可在设置中切回 BASS 并重启应用）。

### 继承自上游 KA Music

- 账号登录、搜索、每日推荐、歌单、排行榜、歌手详情与云盘管理
- 本地音乐文件夹导入、Jellyfin 媒体库接入与外部歌单迁移
- 逐字歌词、桌面悬浮歌词、任务栏歌词与系统托盘控制

<a id="audio"></a>
## 音频设置参考

### 重采样器与相位选择

不同重采样器与滤波器相位在高频瞬态和听感风格上各有侧重，可按个人口味对比选择：

- **偏爱清晰利落、瞬态干脆**：推荐 `soxr` + `minimum`（即常说的 SoX `0` 相位 / 最小相位）。
- **偏爱柔和耐听、顺滑自然**：推荐 `r8brain`，可对比 `linear` 与 `minimum` 两种相位。
- **需要标准线性相位滤波**：选择 `soxr` 或 `r8brain` 的 `linear`。

`soxr` 相位参数对应关系如下：

| 相位选项 | libsoxr `phase_response` | 说明 |
| --- | --- | --- |
| `minimum` | `0` | 最小相位（无预振铃） |
| `intermediate` | `25` | 中间相位 |
| `linear` | `50` | 线性相位 |

> 提示：修改重采样器、质量或相位后，请点击设置页的 **「应用输出参数」**，新参数会在下一次加载音源时生效；若音源与目标输出采样率相同则会直接旁路重采样。切换 Soul / BASS 播放后端需重启程序。更多技术细节见 [docs/AUDIO.md](docs/AUDIO.md)。

<a id="custom-theme"></a>
## 自制主题与导入

播放器默认采用 **银灰薄荷（SilverMint）** 主题（点击设置页「主题模式」即可在亮色与暗色之间无缝切换），同时支持通过 `.json` 文件自制与导入主题配色，无需重新编译代码。

### 导入方法

1. **界面一键导入**：复制 [config/theme-template.json](config/theme-template.json)（便携包内位于 `themes/theme-template.json`）并改名，修改其中的 `#RRGGBB` 颜色值；打开 **设置 → 常规 → 主题配色**，点击 **「导入主题」** 选择该文件即可立即生效（自动保存至 `data/themes/`）。
2. **文件夹放入**：直接把 `.json` 主题文件放入程序根目录 `themes/` 或 `data/themes/` 文件夹，在设置页下拉框即可切换；点击 **「默认」** 按钮可随时恢复银灰薄荷。

### 极简 JSON 模板示例

支持 `//` 注释与尾随逗号，未填写的字段会自动继承默认值（完整亮/暗双模式模板与全部字段说明详见 [docs/CUSTOM-THEME.md](docs/CUSTOM-THEME.md)）：

```json
{
  "name": "暖砂米白",
  "baseTheme": "Light",
  "primaryColor": "#7A5C38",
  "accentColor": "#A37E52",
  "windowBackground": "#F3EFEA",
  "cardBackground": "#F8F5F0",
  "borderColor": "#D6CEC2",
  "textColor": "#332E29",
  "secondaryTextColor": "#6E655C"
}
```

<a id="defaults"></a>
## 默认参数

首次解压运行（尚无 `data` 配置目录）时，便携版默认载入 [config/portable-defaults.json](config/portable-defaults.json) 中的参数，已有本地设置不会被覆盖：

| 配置项 | 默认值 |
| --- | --- |
| 播放后端 | `Soul` |
| WASAPI 独占 | 开启 |
| 目标采样率 | `0`（自动匹配 / 最高可用档位） |
| 重采样引擎 / 质量 / 相位 | `soxr` / `maximum` / `minimum`（0 相位） |
| 独占设备缓冲 / 解码预读缓冲 | `200 ms` / `3000 ms` |
| 在线音质偏好 | `high` |
| 输出设备自动切换 | 开启 |
| 界面主题 | `SilverMint`（银灰薄荷） |

<a id="build"></a>
## 本地构建

### 环境要求

- Windows 10 / 11 x64
- .NET 10 SDK（如 `10.0.401`）
- Rust MSVC 工具链（如 `1.98+`）
- Visual Studio 2022 C++ Build Tools、Windows SDK 与 CMake（用于编译原生 `libsoxr` 与 `r8brain` 桥接层）
- Python 3（用于打包便携目录与校验文件）

### 构建命令

在仓库根目录执行：

```powershell
# 常规构建并生成便携包（首次构建自动拉取依赖）
.\scripts\build.ps1

# 本机已缓存 NuGet 与 Cargo 依赖时可使用离线构建
.\scripts\build.ps1 -Offline
```

构建产物输出至 `release/Soul-Kugou-FmStrategies-Defaults-Portable/`。分步构建命令与原生依赖说明详见 [docs/BUILD.md](docs/BUILD.md)，核心改动代码位置索引见 [docs/SOURCE-MAP.md](docs/SOURCE-MAP.md)。

### 目录结构

```text
KugouMusic.NET/   Avalonia 桌面客户端、酷狗 SDK 与 SimpleAudio 适配层
Soul-engine/      Rust 音频引擎、独立播放进程 (playback-host) 与 soxr / r8brain 封装
config/           便携版首次默认参数与上游基线记录
scripts/          一键构建、便携包封装与源码检查脚本
patches/          相对上游源码快照的差异补丁
verification/     离线回归验证探针源码
docs/             音频链路、构建流程、源码地图与界面截图
licenses/         各组件原始开源许可证文本
```

<a id="credits"></a>
## 致谢与许可

### 致谢

感谢以下上游项目与作者的开源工作：

| 项目 | 作者 | 说明 |
| --- | --- | --- |
| [KugouMusic.NET (KA Music)](https://github.com/Linsxyx/KugouMusic.NET) | **Linsxyx** | Avalonia 客户端界面、酷狗协议 SDK 与基础播放框架（基于 v4.1.0） |
| [Soul Player](https://github.com/soulaudio/soul-player) | **soulaudio / Contributors** | Rust 跨平台音频解码与播放引擎基础 |
| [libsoxr 0.1.3](https://github.com/chirlu/soxr) | **Rob Sykes** | 高质量 SoX 采样率转换 C 库 |
| [r8brain-free-src](https://github.com/avaneev/r8brain-free-src) | **Aleksey Vaneev (Voxengo)** | 高精度 FIR 采样率转换器（*Sample rate converter designed by Aleksey Vaneev of Voxengo.*） |
| [md3Music](https://github.com/zzyoxml/md3Music) | **zzyoxml** | 私人 FM 接口 `mode` 与 `song_pool_id` 参数参考 |

同时一并致谢原项目引用的 [KuGouMusicApi](https://github.com/MakcRe/KuGouMusicApi) 与 [folia-major](https://github.com/chthollyphile/folia-major)。

### 开源许可

本仓库由多个不同许可证的子模块组成，各组件均保留原有许可证条款，详见 [licenses/README.md](licenses/README.md)：

- **KugouMusic.NET 客户端及对应修改**：MIT（保留 Linsxyx 版权声明）
- **Soul 音频引擎与 `playback-host`**：AGPL-3.0-only
- **r8brain-free-src 及适配层**：MIT
- **libsoxr 及适配层**：LGPL-2.1-or-later（Windows 下采用可替换的 `soul-engine/soxr.dll` 动态链接并附带对应源码）
- **BASS 及其他第三方运行时库**：遵循各自原始许可条款

在线音乐内容版权归原平台及对应权利人所有，本项目仅用于音频技术学习与个人交流。
