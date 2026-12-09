<p align="center">
  <img src="assets/rshosts-256.png" width="112" alt="RsHosts 图标">
</p>

# RsHosts

RsHosts 是 [oldj/SwitchHosts](https://github.com/oldj/SwitchHosts) 的纯 Rust 桌面重写。原项目使用 Tauri + React，本项目使用 `eframe/egui`，运行时不依赖 Node.js、浏览器或 WebView。

![RsHosts 主界面](docs/rshosts-light.png)

深色主题：

![RsHosts 深色主题](docs/rshosts-dark.png)

## 界面技术

界面基于 `eframe/egui`，图标使用 `egui-phosphor`。正文优先使用等线，中文回退到微软雅黑 UI，并参考 [Argus](https://github.com/Ray-lea/Argus) 的 Windows Fluent 色板、字体层级和卡片设计。Argus 本身使用 `gpui-kit`；本项目保留 `egui` 以复用现有跨平台窗口与输入能力，没有直接依赖 `gpui-kit`。

应用图标分为两个用途：安装包和标题栏使用深色圆角底板，Windows 任务栏使用透明背景、带深色描边的 `R` 标记，避免任务栏里出现“图标内再套一块底板”的视觉冲突。任务栏图标已嵌入可执行文件，并包含 16、24、32、48、64、128、256 像素版本。

## 已实现

- 本地、远程、文件夹和组合四种节点
- 文件夹单选/多选、全局单选择规则
- Hosts 编辑、注释与 IP/域名着色、草稿自动保存
- 组合按顺序展开，目录循环引用保护，聚合内容去重
- HTTP/HTTPS 与 `file://` 远程订阅
- 远程定时刷新、启动刷新、刷新后自动应用
- “追加”和“覆盖”两种系统 hosts 写入模式
- 追加模式使用 SwitchHosts 兼容的托管区块，保留用户文件头尾
- Windows UAC、macOS 管理员授权和 Linux `pkexec` 提权
- 应用前历史快照与保留数量限制
- SwitchHosts JSON 备份导入，以及本项目的完整导入/导出
- 无界面 CLI，可列节点、切换、应用、导出和刷新

## 尚未覆盖的原项目能力

这是可运行的 Rust 重写版本，不以“功能逐项 100% 对等”掩盖差异。与原项目相比，当前仍缺少：

- 系统托盘与托盘迷你面板
- DNS/DoH 域名订阅
- 字体、代理、自定义 CA 等远程网络高级设置
- 回收站、搜索替换窗口和本地 HTTP API
- 自动更新、登录启动和原项目完整的多语言包

数据目录与原项目隔离，默认位于 `~/.rshosts`，不会直接改写原 SwitchHosts 的数据。

## 构建

需要 Rust 1.85 或更高版本。

```powershell
cargo run -p rshosts
```

发布构建：

```powershell
cargo build --release -p rshosts
```

Windows 可执行文件位于 `target/release/rshosts.exe`。

## 命令行

```text
rshosts --list
rshosts --apply
rshosts --enable <id>
rshosts --disable <id>
rshosts --export backup.json
rshosts --refresh-all --apply
```

可用 `--data-dir <path>` 或环境变量 `SWH_DATA_DIR` 切换数据目录。测试系统写入逻辑时可设置 `SWH_SYSTEM_HOSTS_PATH` 指向临时文件，避免修改真实 hosts。

## 数据布局

```text
~/.rshosts/
├─ state.json                 # 节点树、开关与设置
├─ entries/<id>.hosts         # 每个本地/远程节点的内容
├─ history/                   # 应用前系统 hosts 快照
└─ backups/                   # 导入前自动备份
```

应用系统 hosts 需要管理员权限。Windows 下程序会以自身可执行文件启动一个最小化提权 helper，UAC 取消会原样报告为失败，不会写入空内容。

## 架构

```text
crates/switchhosts-core   纯 Rust 核心库：模型、选择、聚合、存储、网络、提权写入
crates/switchhosts-gui    eframe/egui 桌面界面与 CLI
```

`switchhosts-core` 不依赖 UI，可以单独测试或嵌入其他 Rust 程序。

## 许可证与署名

本项目基于 Apache License 2.0 发布，并保留原 SwitchHosts 项目的许可证与概念/交互来源署名。详见 [LICENSE](LICENSE) 和 [NOTICE](NOTICE)。

