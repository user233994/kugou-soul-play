# 手动上传 GitHub 清单

这份目录已按源码整理，**没有自动创建仓库、登录、提交、推送或发布**。
你可以自行取一个仓库名，例如 `Soul-Kugou`，公开时保留原作者和许可证。

## 上传哪个目录

使用整理后的 `Soul-Kugou-GitHub/`，上传其**目录内的内容**，不要把整个工作目录一起上传。
也可以解压对应的 `Soul-Kugou-GitHub-Source-日期.zip`，进入里面的同名顶层文件夹。

不要上传：

- `Soul-player/`、`KugouMusic.NET-master/` 和完整 md3Music 参考树。
- 便携版 `data/`、数据库、cookies、登录 token、个人音乐 / 缓存及本机调试日志。
- `.build-tools/`、SDK、`target/`、`bin/`、`obj/` 和整个开发 `release/`。

源码中已经保留 BASS 运行依赖、任务栏原生组件、语言资源和 libsoxr 源码归档。
不要根据后缀误删所有 DLL / EXE / BIN；这些不是个人数据。

## 发布前

1. 阅读主页、[原作者](../CREDITS.md) 和 [许可索引](../LICENSE.md)，补充你自己的维护者信息；保留界面修改基线 **v4.1.0 标识的 master 快照** 及其追溯边界。
2. 不要在 GitHub 建仓库时选择一个新的 MIT 模板去覆盖这份混合许可源码。
3. 可运行 `python scripts/prepare_github_source.py --verify .` 校验准备清单。
4. 手动再检查一次没有账号、个人文件和不想公开的内容；清单通过不等于完成所有人工审查。
5. 本版暂无独立自动更新源，主页中的上游入口仅作致谢，不是你的集成版发布入口。

## 使用 Git 上传

以下命令仅是给你手动执行的示例；本次整理未运行 Git 初始化 / 推送。
在整理目录中运行：

```powershell
git init
git add .
git status --short
# 确认暂存的全是希望公开的文件，再继续。
git commit -m "Initial Soul-Kugou integration source"
git branch -M main
# 用你自己新建仓库的地址替换示例，不要指向原作者仓库。
git remote add origin YOUR_GITHUB_REPOSITORY_URL
git push -u origin main
```

若仓库已经有 README 等提交，请按自己的 Git 工作流合并；不要为了省事执行强推或删除远程历史。
仓库创建和登录由你自己完成。

## 二进制与对应源码

便携 ZIP 适合作为你自己的 Release 附件，不混进源码树。
发布时同时提供适用的对应源码、构建信息与第三方许可，不只上传一个 EXE。

本次已有便携版来自 2026-10-22，源码整理日期为 2026-11-12。
仅改说明不代表程序在 11 月重新构建或重新验证；请在 Release 中准确区分日期。
