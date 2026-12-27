# NonsClip

极轻量的 Windows 桌面剪贴板历史工具，使用 [CPUI](https://cpui.io)（CPU 渲染的 Rust 原生 UI）实现，
不依赖 WebView / GPU，常驻仅占很少内存。

## 功能

- 自动记录剪贴板历史：文本、链接、图片（PNG 落盘）、单个视频文件（首帧缩略图）与复制的文件列表
- 去重（重复内容只保留一条并移到最前）、历史上限自动清理（置顶记录不会被清理）
- 搜索（匹配内容、备注、标签）、类型筛选（全部 / 文本 / 图片 / 链接 / 视频 / 文件）、标签筛选
- 标签（带颜色）与备注；右键菜单可编辑
- 固定（置顶）常用内容
- 回车/单击直接粘贴（模拟 Ctrl+V），Ctrl+Enter 仅复制
- 顺序粘贴：Ctrl+Q 把条目加入队列，按全局热键逐条粘贴
- 全局热键呼出/隐藏窗口（默认 `Alt+C`，可改）
- 托盘图标（左键打开/收起，右键菜单：打开、设置、退出）
- 贴边收起：把窗口拖到屏幕边缘即收成一条细条，鼠标移上去展开
- 失焦自动隐藏（标题栏可临时固定窗口，固定后本次显示期间失焦不隐藏）、始终置顶、浅色/深色/跟随系统主题
- 开机自启、启动时隐藏到托盘、单实例（重复启动会唤起已有窗口）
- 更新器：从 GitHub Releases API 或自建地址（Cloudflare R1 等）检查版本、下载并运行安装包

## 快捷键（主窗口内）

| 按键 | 作用 |
| --- | --- |
| `↑` / `↓` | 选择条目 |
| `Enter` | 粘贴所选条目 |
| `Ctrl+Enter` | 仅复制 |
| `Ctrl+P` | 固定 / 取消固定 |
| `Ctrl+Q` | 加入 / 移出顺序粘贴队列 |
| `Ctrl+E` | 编辑备注与标签 |
| `Ctrl+O` | 打开设置 |
| `Delete`（搜索框未聚焦时） | 删除所选条目 |
| `Esc` | 清空搜索 / 隐藏窗口 |

全局热键在设置中修改：`呼出/隐藏主窗口`（默认 `Alt+C`）、`顺序粘贴`（默认 `Alt+V`）。

## 更新源

「设置 → 更新」里的地址支持两种格式：

1. GitHub Releases API：`https://api.github.com/repos/<owner>/<repo>/releases/latest`
   （读取 `tag_name` 与 `.exe` 资产）
2. 纯文本（可放 Cloudflare R1 / 任意静态站点）：

   ```
   1.2.0
   https://example.com/nonsclip-1.2.0-setup.exe
   更新说明（可选，可多行）
   ```

## 数据位置

`%APPDATA%\nonsclip\nonsclip.db`（SQLite，WAL 模式）与 `%APPDATA%\nonsclip\images\`（图片 PNG 与视频首帧缩略图）。

## 图标

`assets/icon.svg` 是图标源文件，`assets/icon.png`（256×256）与 `assets/icon.ico`（16/32/48/64/256）
由它导出。改动 SVG 后执行：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\make-icon.ps1
```

脚本用无头 Chrome/Edge 把 SVG 光栅化成透明背景 PNG，并打包成多尺寸 ICO。

应用启动时按以下顺序取图标（`src/icon.rs`）：

1. 运行目录旁的可替换文件：`icon.ico` / `icon.png`（exe 同目录、`assets/` 子目录、当前目录的 `assets/`）；
2. 编译期嵌入的 `assets/icon.png`（`include_bytes!`，与 Tauri 打包图标的方式一致）；
3. 程序化绘制的兜底设计（`render()`）。

窗口图标用 `Options::icon(Bitmap)`（cpui 内置 PNG 解码），托盘图标取同一份 RGBA 缩到 32×32。

## 构建

```powershell
cargo build --release
```

产物为 `target\release\nonsclip.exe`（使用 CPUI 推荐的 release 配置，见 `Cargo.toml`）。

命令行参数：`--hidden` 启动时隐藏到托盘，`--show` 启动时直接显示主窗口。
调试日志：设置环境变量 `NONSCLIP_DEBUG=1` 后写入 `%TEMP%\nonsclip.log`。

## 代码结构

| 文件 | 内容 |
| --- | --- |
| `src/main.rs` | 入口、单实例、`run_in_background` |
| `src/app/mod.rs` | 应用状态、`App` 实现、事件循环 |
| `src/app/capture.rs` | 剪贴板采集：快照 → 去重入库 |
| `src/app/actions.rs` | 条目操作：复制、粘贴、顺序队列、删除、固定、编辑 |
| `src/app/window.rs` | 主窗口 / 设置窗口的显示与位置 |
| `src/app/settings.rs` | 设置应用：保存、热键重载、自启、历史上限 |
| `src/app/event.rs` | 后台线程 → 主应用的事件 |
| `src/ui/mod.rs` | 共享的主题应用 |
| `src/ui/main.rs` | 主窗口（标题栏、搜索、单列条目预览、编辑弹窗、贴边收起） |
| `src/ui/settings.rs` | 设置窗口 |
| `src/clipboard.rs` | 剪贴板监听、快照、写入文本 / 文件 / 图片（Win32） |
| `src/platform/` | Win32：单实例、前台窗口、粘贴模拟、光标 / 工作区、自启、WinHTTP、ShellExecute |
| `src/shell/mod.rs` | 托盘图标 + 全局热键线程 |
| `src/shell/hotkey.rs` | 热键文本解析与显示 |
| `src/image/mod.rs` | 图像编解码出口 |
| `src/image/png.rs` | 极简 PNG 编码器（剪贴板 DIB → PNG） |
| `src/image/dib.rs` | Windows DIB ↔ RGBA |
| `src/video.rs` | 视频文件识别与首帧缩略图提取（Media Foundation） |
| `src/store.rs` | SQLite 存储 |
| `src/model.rs` | 数据模型、配置、工具函数 |
| `src/update.rs` | 更新检查 / 下载 / 安装 |
| `src/icon.rs` | 图标加载：assets PNG/ICO（含 ICO 解码）、降采样、程序化兜底 |
| `src/log.rs` | 调试日志 |
