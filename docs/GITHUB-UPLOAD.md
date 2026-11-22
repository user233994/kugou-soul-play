# Git 新建仓库、首次上传与日常更新指南

本文档整理了针对本仓库的标准 Git 使用流程，方便日常维护源码与发布便携包。

## 一、上传范围与排除项

仓库根目录自带 `.gitignore`，默认只会纳入源码、必要原生运行依赖（BASS、`KugouTaskbarLyrics`、语言资源、`libsoxr` 源码）以及配置模板，**不要上传以下目录**：

- 个人运行配置与数据库：`data/`、`*.db`、`*.sqlite`、登录缓存与本地日志
- 编译产物与缓存：`bin/`、`obj/`、`target/`、`release/`、`.build-tools/`

> 提示：**便携版压缩包（`.zip`）不要直接放进 Git 源码树提交**（体积过大），应当通过 GitHub 仓库右侧的 **Releases → Draft a new release** 作为附件上传。

---

## 二、从零新建 Git 仓库并首次上传到 GitHub

1. **在 GitHub 网页新建空仓库**
   登录 GitHub → 右上角 `+` → **New repository** → 填写仓库名（如 `kugou-soul-play`）→ **不要勾选** `Add a README file` / `.gitignore` / `Choose a license`（保持空仓库，避免首次推送产生历史冲突）→ 点击 **Create repository**。

2. **在项目根目录打开终端（PowerShell 或 Git Bash）**
   注意一定要进入**真正的项目根目录**（即包含 `README.md`、`KugouMusic.NET/`、`Soul-engine/` 的这一层目录），不要在上一层父目录执行 `git init`：

   ```powershell
   cd D:\Desktop\soul-player-main\git\kugou-soul-play

   # 1. 初始化本地 Git 仓库，并将主分支命名为 main
   git init -b main

   # 2. 将目录下所有文件加入暂存区（会自动遵守 .gitignore）
   git add .

   # 3. 检查即将提交的文件清单，确认没有个人 data 或多余大压缩包
   git status -s

   # 4. 创建首次提交
   git commit -m "Initial commit: Soul x Kugou integration"

   # 5. 绑定你自己的 GitHub 远程仓库地址（换成你仓库页面的实际链接）
   git remote add origin https://github.com/你的用户名/你的仓库名.git

   # 6. 首次推送并绑定默认上游分支 (-u 只需第一次加)
   git push -u origin main
   ```

---

## 三、日常修改代码或文档后的更新流程（最常用三步）

以后每次你修改了代码、截图或 `README.md`，想同步更新到 GitHub 时，只需要在仓库根目录依次执行这 4 条命令：

```powershell
# 第 1 步：查看改了哪些文件（M=修改，??=新增，D=删除）
git status

# 第 2 步：把所有改动加入暂存区
git add .

# 第 3 步：提交到本地仓库，引号里写一句简短说明
git commit -m "更新 README 与默认银灰薄荷主题"

# 第 4 步：推送到 GitHub
git push
```

---

## 四、如果在 GitHub 网页端直接改过文件（防冲突习惯）

如果你有时会在 GitHub 网页上直接点编辑改文字，下次在本地推送前，先拉取一次远程最新改动：

```powershell
git pull --rebase
git push
```

---

## 五、发布编译好的便携包（Releases）

1. 本地运行 `.\scripts\build.ps1` 生成 `release/Soul-Kugou-FmStrategies-Defaults-Windows-x64-Portable.zip`。
2. 打开你的 GitHub 仓库主页 → 点击右侧 **Releases** → **Draft a new release**。
3. 在 **Choose a tag** 输入新版本号（如 `v1.1.0`）并点 **Create new tag**，填写更新说明。
4. 将便携版 `.zip` 拖入底部的附件框（Attach binaries），点击 **Publish release** 即可供他人直接下载使用。
