<div align="center">

<img src="assets/promo/brand-light.webp" alt="JellyPilot 原生 Jellyfin 与 Emby 客户端" width="100%" />

# JellyPilot

[![CI](https://github.com/hewel/jellypilot/actions/workflows/ci.yml/badge.svg)](https://github.com/hewel/jellypilot/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.100.0-orange?logo=rust)](https://www.rust-lang.org/)
[![iced](https://img.shields.io/badge/iced-pinned_fork-blue)](https://iced.rs/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

[English](README.md) · **简体中文**

JellyPilot 是使用安全 Rust 与固定版本 iced 分支构建的原生 Jellyfin 与 Emby 客户端。它直接通过 MPV 播放原始媒体流，不依赖 Electron、WebView，也不触发服务端转码。

</div>

## 演示

<a href="assets/promo/demo.webm">
	<img src="assets/promo/demo-poster.webp" alt="JellyPilot 65 秒演示：浏览媒体库、查看剧集详情与 Linux 内嵌 MPV 播放" width="100%" />
</a>

点击上方预览观看 65 秒演示：启动应用、浏览媒体库、进入剧集详情并在 Linux 上使用内嵌 MPV 播放。

## 界面截图

### 首页与播放控制

<a href="assets/screenshots/readme-home.webp">
	<img src="assets/screenshots/readme-home.webp" alt="JellyPilot 深色主题首页，包含继续观看、接下来观看与底部播放栏" width="100%" />
</a>

### 媒体库浏览

<a href="assets/screenshots/readme-library.webp">
	<img src="assets/screenshots/readme-library.webp" alt="JellyPilot 深色主题剧集库，包含筛选条件与海报网格" width="100%" />
</a>

### 内嵌 MPV 播放器

<a href="assets/screenshots/readme-player.webp">
	<img src="assets/screenshots/readme-player.webp" alt="JellyPilot 内嵌 MPV 播放器与音字幕轨切换菜单" width="100%" />
</a>

## 核心能力

JellyPilot 覆盖桌面端、客厅电视模式与预览版 Android 客户端。

- **多服务器与账号管理**：支持 Jellyfin 与 Emby 多账号保存、系统钥匙串凭据存储、Jellyfin 快速连接与无中断账号切换。
- **媒体库浏览与个人列表**：提供按需虚拟化海报网格、本地磁盘图片缓存、保存的筛选、收藏、设备本地稍后观看以及支持撤销隐藏的观看历史。
- **双模式 MPV 播放引擎**：Linux 默认使用固定版本内嵌 MPV（10-bit 内部视频纹理、8-bit SDR 回退、VAAPI 硬解、实验性 Wayland HDR10 输出）；Windows 支持手动开启内嵌 MPV（`d3d11va-copy`），默认使用外部 MPV；macOS 使用外部 MPV。外部模式通过 JSON IPC 驱动独立 `mpv`，保留用户自己的 `mpv.conf`、脚本与着色器。
- **播放辅助工具**：支持服务端 Trickplay 与本地按需解码的进度条缩略图预览、临时播放队列、双文本字幕、A-B 循环、服务端原生片头片尾跳过（含按剧集覆盖）、桌面画中画（Linux 与 Windows 内嵌模式）以及 Linux MPRIS 媒体控制。
- **投屏接收与后台驻留**：作为 Jellyfin 与 Emby 原生投屏目标在局域网内接收控制，支持系统托盘后台驻留、精简控制模式以及客厅 10-foot 电视模式（`--tv`）。
- **Android 预览客户端**：`clients/android/` 下提供原生 Kotlin 与 Compose 客户端，复用 `jellypilot-sdk` 与 `jellypilot-ffi`，支持前台播放、本地中断恢复与远程控制器。当前发布包仍仅面向桌面端。

## 服务端支持

| 服务端 | 支持的能力 |
|---|---|
| Jellyfin | 密码登录、快速连接、多账号切换、媒体库浏览、个人列表、内嵌与外部 MPV 播放、投屏目标、远程控制、原生片头片尾跳过 |
| Emby | 密码登录、多账号切换、媒体库浏览、个人列表、内嵌与外部 MPV 播放、远程控制、播放进度上报 |

Jellyfin 12 及更高版本无需开启旧版授权。JellyPilot 使用标准 `Authorization` 请求头，并在播放、字幕与 WebSocket 请求中使用 `ApiKey` 参数（导出诊断时自动脱敏）。如服务端部署在反向代理子路径下，请输入完整基础地址。

## 安装

### Linux

所有 Linux 发行包均内置固定版本的 `libmpv` 与基线配置，默认启动内嵌 MPV。可在 **设置** 中切换为外部 MPV。如首次启动时 Vulkan 不可用，应用会以软件渲染打开常规界面以保持登录和浏览可用，且不会改写已保存的设置。

- **Arch Linux（AUR）**：使用 `paru -S jellypilot-bin` 安装预编译包，或使用 `paru -S jellypilot` 从源码构建。两个包互斥，请二选一。
- **Debian 与 Ubuntu（`.deb`）**：从 [GitHub Releases](https://github.com/hewel/jellypilot/releases) 下载 `jellypilot_*_amd64.deb`，然后运行 `sudo apt install ./jellypilot_*_amd64.deb`。
- **通用 Linux（AppImage）**：从 [GitHub Releases](https://github.com/hewel/jellypilot/releases) 下载 `jellypilot-*-x86_64.AppImage`，赋予执行权限后运行。

```bash
chmod +x jellypilot-*-x86_64.AppImage
./jellypilot-*-x86_64.AppImage
```

### Windows

从 [GitHub Releases](https://github.com/hewel/jellypilot/releases) 下载 `jellypilot-*-setup.exe` 并运行安装程序。Windows 默认使用外部 MPV，请安装 [MPV](https://mpv.io/) 并确保其位于 `PATH` 中，或在 **设置** 的 **播放** 页面中指定可执行文件路径。安装程序也随附可选的内嵌 MPV 运行时。

### macOS

从 [GitHub Releases](https://github.com/hewel/jellypilot/releases) 下载 `jellypilot-*.dmg`，并将 JellyPilot 拖入 Applications。macOS 仅支持外部 MPV，可通过 `brew install mpv` 安装并在 **设置** 中配置路径。

## 启动覆盖与本地诊断

当已保存的渲染器或播放后端导致无法启动时，请先退出托盘中的现有实例，再使用命令行参数临时覆盖启动设置。命令行覆盖不会修改磁盘上的配置。

```bash
jellypilot --external --renderer software
jellypilot --tv
jellypilot-diagnostics --output jellypilot-diagnostics.txt
jellypilot-diagnostics --capture-startup --output startup-report.txt -- --external --renderer software
```

`--renderer` 支持 `auto`、`dx12`、`vulkan`、`metal`、`open-gl` 与 `software`。`jellypilot-diagnostics` 无需图形驱动、托盘或 MPV 即可检查本地配置与运行依赖，并在导出报告中自动隐藏敏感凭据。

## 完整技术文档

所有架构、规格、构建与验证文档统一使用平实的工程英语维护。

- [架构说明](docs/architecture.md)
- [设计系统规格](docs/design-system.md)
- [浏览与账号规格](docs/specs/browsing-and-accounts.md)
- [播放与引擎规格](docs/specs/playback-and-engine.md)
- [电视模式规格](docs/specs/tv-mode.md)
- [Android 客户端规格](docs/specs/android.md)
- [构建与打包指南](docs/guides/building-and-packaging.md)
- [验证与分支维护指南](docs/guides/verification-and-forks.md)
- [领域术语表](GLOSSARY.md)
- [版本变更记录](CHANGELOG.md)
