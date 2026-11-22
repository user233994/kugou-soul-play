# 精选离线验证工具

公开目录只保留工具源码和使用 / 审计说明，不带本机测试配置、数据库、设备标识和原始日志。
下面的项目相对路径保持不变，可以引用应用源码：

- `FmStrategyProbe`：本地 JSON 夹具验证九种 FM 组合、会话 / 反馈与跑道 UI；`--preview` 可显示离线交互外观。
- `PortableDefaultsProbe`：隔离目录测试新 / 旧 / 稀疏设置与首次默认读取，主动拒绝在 verification 以外写配置。
- `SettingsBackProbe`：固定设置标题、滚动与原生返回点击。
- `SeekControllerProbe`：不占声卡的 seek 控制器逻辑测试。
- `SeekUiProbe`：原生指针 / UI 行为测试。

每个工具应独立构建并阅读 `Program.cs` 的参数；需要 .NET SDK 和已缓存依赖。
项目与应用一起固定 net10 / `PublishTrimmed=false`，例如：

```powershell
dotnet build verification/FmStrategyProbe/FmStrategyProbe.csproj `
  -p:TargetFramework=net10.0-windows10.0.19041.0 `
  -p:TargetFrameworks=net10.0-windows10.0.19041.0 `
  -p:PublishTrimmed=false -p:NuGetAudit=false
```

以上未加离线源的命令可能触发依赖恢复，离线环境请先按 `docs/BUILD.md` 配置本地源 / 缓存。
UI 工具可能暂时接管鼠标、生成本地测试截图；不要把结果目录、profile 或日志再次加进 Git。

硬件回归源码保留于 Soul-engine 的默认 ignored 测试，不在本次整理中运行。
`FM-STRATEGIES-USAGE.md` 和各审计说明属于已完成开发阶段记录；
其中原始 JSON / log 在本地开发目录保留，公开目录没有复制这些设备现场数据。
