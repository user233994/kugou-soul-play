# 从源码构建（Windows x64）

本说明面向本集成版，不使用原 Soul 桌面应用或上游跨平台发布工作流。
验证过的源码基线是 `FmStrategies-Defaults`；源码整理本身没有重编译或重测音频硬件。

## 前置工具

- Windows，Rust MSVC 工具链；本地已用 Rust / Cargo **1.98.1**。
- .NET 10 SDK；本地已用 **10.0.401**。便携成品自带运行时，但源码构建仍需要 SDK。
- Visual Studio C++ Build Tools 与 Windows SDK；本地使用 VS 2022 BuildTools。
- CMake（VS Build Tools 自带版本也可），供 libsoxr 构建使用。
- Python 3.11 或兼容的 Python 3，用于打包 / 源码检查，不额外安装 pip 依赖。

这些是本地实际使用版本，不表示已经验证所有其他版本，亦不宣称是上游最新版本。
`.build-tools` 不入库；脚本先查本目录 `.build-tools/dotnet/dotnet.exe`，否则用 PATH 的 `dotnet`。

应用同时声明 net10 / net11，因此本版构建明确将 `TargetFramework` 和 `TargetFrameworks`
都固定为 `net10.0-windows10.0.19041.0`，并关闭 `PublishTrimmed`，不要求 .NET 11 或裁剪工具包。

## 构建 / 便携打包

在仓库根目录运行：

```powershell
# 有完整缓存时可全程离线；缺缓存会报错，不自动联网补包。
.\scripts\build.ps1 -Offline
```

输出到 `release/Soul-Kugou-FmStrategies-Defaults-Portable/`，同时生成便携 ZIP 和对应源码 ZIP。
`release` 是输出目录，不上传为源码。脚本不会启动播放器、触碰用户配置或上传 GitHub。

若在自己的电脑首次配置依赖，需要自行联网安装工具 / 恢复依赖，可不加 `-Offline`：

```powershell
.\scripts\build.ps1
```

本次源码整理没有执行上述联网步骤。`-Offline` 模式先用空的本地 NuGet 源和已有全局缓存恢复，
再 `publish --no-restore`；没有缓存时离线构建不可能凭空成功。
Rust 使用 `--locked --offline`。

### 原生 VC 运行时

`package.py` 从已安装 Visual Studio 的官方 `VC/Redist/MSVC/.../x64/Microsoft.VC143.CRT` 目录取运行库，
不从 System32 随意复制 DLL。不同安装位置可设置环境变量：

```powershell
$env:VCToolsRedistDir = 'C:\YourVS\VC\Redist\MSVC\YourVersion'
```

该目录下应有 `x64/Microsoft.VC143.CRT`。请按本机真实安装修改示例路径。
打包保留所有第三方许可、libsoxr 对应源码及可替换动态 DLL。

### 首次默认配置

默认构建变体为 `FmStrategies-Defaults`，打包会把 `config/portable-defaults.json` 放到包根。
选择旧变体名不会自动具有本版首次默认文件，请勿把旧变体当作本版发行。
修改参数请编辑安全的首次文件，不复制自己的播放器数据库。

## 手工分步

以下与脚本一致，适合排查构建问题；先确保 `dotnet`、CMake、C++ 工具链已正确配置。

```powershell
cargo build --release --locked --offline --manifest-path .\Soul-engine\Cargo.toml -p soul-playback-host -j 3

New-Item -ItemType Directory -Force .\verification\offline-empty-nuget-feed | Out-Null
dotnet restore .\KugouMusic.NET\src\Apps\KugouAvaloniaPlayer\KugouAvaloniaPlayer.csproj `
  --source .\verification\offline-empty-nuget-feed -r win-x64 `
  -p:TargetFramework=net10.0-windows10.0.19041.0 `
  -p:TargetFrameworks=net10.0-windows10.0.19041.0 `
  -p:SelfContained=true -p:PublishTrimmed=false -p:NuGetAudit=false

dotnet publish .\KugouMusic.NET\src\Apps\KugouAvaloniaPlayer\KugouAvaloniaPlayer.csproj `
  --no-restore -c Release -r win-x64 --self-contained true `
  -p:TargetFramework=net10.0-windows10.0.19041.0 `
  -p:TargetFrameworks=net10.0-windows10.0.19041.0 `
  -p:PublishTrimmed=false -p:NuGetAudit=false -m:2 `
  -o .\release\Soul-Kugou-FmStrategies-Defaults-Portable

python .\scripts\package.py --variant FmStrategies-Defaults
```

## 为什么源码还包含部分二进制？

以下是上游随源码提供的依赖 / 资源，不是本次编译缓存：

- `SimpleAudio/runtimes/`：BASS 等跨平台原生依赖，本集成仅验证 Windows x64。
- `KugouAvaloniaPlayer/Native/`：任务栏组件；对应源码在 `KugouMusic.NET/src/Native/`。
- `Chinese.bin` 等语言数据：嵌入资源；生成工具保留在 `KugouMusic.NET/tools/`。
- libsoxr 原始源码归档及源内测试用正弦波夹具。

不要使用全局 `*.dll / *.exe / *.bin / *.json` 忽略规则误删必要文件。
干净导出已排除 r8brain 自带的可选预编译示例工具 / 鼓点样本和全部 `bin / obj / target` 缓存。

## 导出 / 检查上传源码

```powershell
python .\scripts\prepare_github_source.py
python .\scripts\prepare_github_source.py --verify ..\Soul-Kugou-GitHub
```

导出创建一个新目录和带日期的源码 ZIP；如果输出已存在会拒绝覆盖，按提示指定新的 `--destination` / `--stamp`。
在已整理仓库里再次运行时默认目录为另一个新副本，避免覆盖当前仓库。

清单 `SOURCE-MANIFEST.json` 记录准备时的文件哈希。后续修改源码后旧清单自然会失效，
请重新导出生成新的清单，而不是将旧哈希当作当前状态证明。
