# 自制主题模板与导入说明

播放器默认内置 **银灰薄荷（SilverMint）** 主题（同时适配亮色与暗色模式），并支持通过免编译的 `.json` 文件自制与导入配色主题。

## 一、如何导入自制主题

提供两种导入方式，任选其一即可：

### 方法 1：在设置界面一键导入（推荐）

1. 复制下方的 JSON 模板（或直接复制程序目录下 `themes/theme-template.json` / 源码仓库中 `config/theme-template.json`），保存为新的 `.json` 文件（例如 `ocean-mist.json`，编码为 UTF-8）。
2. 打开播放器，进入右上角 **设置 → 常规 → 主题配色**。
3. 点击 **「导入主题」** 按钮，选择你编写的 `.json` 文件。
4. 程序会自动校验颜色格式、将该文件保存至配置目录 `data/themes/` 并立即生效。
5. 若想回到内置配色，在下拉框选回 **「银灰薄荷（默认）」** 或点击右侧 **「默认」** 按钮即可。

### 方法 2：直接放入 `themes` 文件夹

1. 将 `.json` 主题文件放入便携包根目录的 `themes/` 文件夹，或放入 `data/themes/` 文件夹（同名文件优先读取 `data/themes/`）。
2. 重新打开设置页（或重启程序），在 **设置 → 常规 → 主题配色** 下拉框中即可看到并切换新主题。

---

## 二、自制主题 JSON 模板

主题解析器支持 `//` 单行注释与尾随逗号，任何未填写的颜色字段都会自动回退到内置默认值，不会报错崩溃。

### 完整双模式模板（同时支持亮色与暗色切换）

```json
{
  // 显示在设置下拉框中的主题名称
  "name": "暖砂米白",
  // 导入时默认切到的基础明暗模式："Light" 或 "Dark"
  "baseTheme": "Light",

  // 亮色模式配色
  "light": {
    "primaryColor": "#7A5C38",
    "accentColor": "#A37E52",
    "windowBackground": "#F3EFEA",
    "strongBackground": "#EAE3DA",
    "cardBackground": "#F8F5F0",
    "borderColor": "#D6CEC2",
    "textColor": "#332E29",
    "secondaryTextColor": "#6E655C",
    "sliderTrackColor": "#D8D0C5",
    "svgIconColor": "#332E29"
  },

  // 暗色模式配色（点击设置页「主题模式」日/月开关时自动切换至此组配色）
  "dark": {
    "primaryColor": "#C8A273",
    "accentColor": "#DDBB8E",
    "windowBackground": "#171513",
    "strongBackground": "#201D1A",
    "cardBackground": "#24201D",
    "borderColor": "#3A342E",
    "textColor": "#F2ECE4",
    "secondaryTextColor": "#A99F94",
    "sliderTrackColor": "#40FFFFFF",
    "svgIconColor": "#EADBC8"
  }
}
```

### 极简写法（只改几个核心颜色）

如果只想快速换一套主色与背景色，无需写全所有字段，直接写在顶层即可：

```json
{
  "name": "雾霭蓝灰",
  "baseTheme": "Light",
  "primaryColor": "#2F5D8A",
  "windowBackground": "#EDF1F5",
  "cardBackground": "#F4F7FA",
  "borderColor": "#C9D5E0",
  "textColor": "#25303B",
  "secondaryTextColor": "#5E6E7E"
}
```

---

## 三、颜色字段说明

所有颜色值均支持 `#RRGGBB`（如 `#276249`）或带透明度的 `#AARRGGBB`（如 `#40FFFFFF`）：

| 字段名 | 作用范围 | 默认银灰薄荷（亮色）参考值 |
| --- | --- | --- |
| `primaryColor` | 主强调色：开关、主按钮、当前播放歌曲高亮、进度条已播放部分 | `#276249` |
| `accentColor` | 次强调色：渐变与交互高亮（省略时跟随 `primaryColor`） | `#459269` |
| `windowBackground` | 窗口底层背景色，每日推荐顶部横幅底部渐变也会自动匹配该颜色 | `#EEF0F1` |
| `strongBackground` | 抽屉面板、设置左侧导航底色等深一层表面色 | `#E3ECE7` |
| `cardBackground` | 卡片、左侧边栏、底部播放栏背景色 | `#EBF4EF` |
| `borderColor` | 卡片边框与分割线颜色 | `#C3D0C9` |
| `textColor` | 标题与正文主文字颜色 | `#2E3836` |
| `secondaryTextColor` | 副标题、列表表头、辅助说明文字颜色 | `#5B6B66` |
| `sliderTrackColor` | 底部播放进度条未走完轨道背景色 | `#C9D6CF` |
| `svgIconColor` | 侧边栏、标题栏与播放控制栏 SVG 图标颜色（省略时跟随 `textColor`） | `#2E3836` |
