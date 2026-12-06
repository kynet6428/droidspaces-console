# Droidspaces Console (`ds-console`)

轻量级 **Droidspaces 容器调试控制台、Android 原生 App 与跨设备 Web 终端**。

告别在手机上用 Termux / ADB 反复手敲命令，也不用给每个容器单独安装配置 SSH——在手机桌面点开 App 即可列出所有已开机的 Droidspaces 容器并一键进入终端，同时支持**电脑浏览器直接输入手机局域网 IP**（验证后）丝滑操作。

---

## 核心特性

- **Android 原生 App（仅 ~1.1 MB）**：内嵌 Rust 原生 `arm64-v8a` 核心引擎（`libds_console.so`），自带前台保活服务与通知栏局域网地址展示，适配 Android 10–16（含 Edge-to-Edge 软键盘视口自适应）。
- **已开机容器实时仪表盘**：自动调用 `/data/local/Droidspaces/bin/droidspaces --json show`（适配 Droidspaces v7.2.0+），展示容器名、发行版、IP、PID、运行时长、CPU 与内存占用，一键以 `root` 或探测到的容器用户进入终端。
- **真 PTY 交互终端 + 后台会话保活**：
  - 纯 Android Bionic `posix_openpt` / `TIOCSCTTY` / `TIOCSWINSZ` 实现（零 `libutil` 依赖），完美支持 `vim`、`htop`、彩色输出、Tab 补全与窗口大小自适应；
  - 服务端维护多标签会话池与 **256KB 环形输出缓冲（Ring Buffer）**，手机切后台、划掉 App 或电脑刷新网页后自动重连并恢复历史输出，运行中的进程不中断。
- **手机端专属效率增强**：可滑动虚拟快捷键栏（粘性 `CTRL` / `ALT`、`ESC`、`TAB`、`^C`、`^D`、`^L`、方向键、常用符号、剪贴板粘贴）与服务端同步的自定义快捷命令片段（Snippets）。
- **容器文件管理**：通过 `droidspaces run` / `--stdin` 流式实现目录浏览、拖拽/选择上传与一键下载日志，兼容 GNU coreutils 与 Alpine/BusyBox，无需挂载 `.img`。
- **开箱即用的局域网安全防护**：
  - **默认严格仅限局域网**：仅监听 IPv4 `0.0.0.0:7681`（不暴露 IPv6 公网端口），中间件默认拦截所有非私有局域网 IP（返回 `403`），并隐藏蜂窝数据网卡；如需公网访问可在设置中手动开启「允许公网访问（默认关闭）」。
  - **手机免密直进，电脑强制验证**：手机 App 通过进程私有持久化 `app_token` 在 `127.0.0.1` 完成安全握手直达首页；电脑浏览器访问手机 IP 必须通过**密码**或 **60 秒一次性 6 位配对码 / 二维码** 验证。
  - **记住浏览器 + 一键下线**：登录页支持勾选「记住此浏览器（365 天免重复输密码）」，并可在手机 App 设置页随时一键下线所有已记住的浏览器。

---

## 架构概览

```mermaid
flowchart LR
    Phone["手机原生 App (DS Console)\nWebView + Foreground Service"] --> Daemon
    PC["电脑浏览器\nhttp://&lt;手机局域网IP&gt;:7681"] --> Daemon

    subgraph Daemon["ds-console (Rust arm64 单文件守护进程)"]
        Gate["LAN-Only 防护 + Auth 鉴权"]
        API["REST API + 内嵌 React/xterm.js 前端"]
        PTY["Bionic 原生 PTY + 256KB Ring Buffer 会话池"]
        Files["流式容器文件上传/下载"]
    end

    Daemon --> DS["/data/local/Droidspaces/bin/droidspaces"]
    DS --> C["运行中的 Droidspaces 容器 (Ubuntu / Debian / Arch / Alpine ...)"]
```

---

## 快速安装

前往本仓库的 **Releases** 页面下载对应产物：

### 方式一：安装 Android App（推荐）
1. 下载 `ds-console.apk` 并在已 Root（KernelSU / APatch / Magisk）且安装了 Droidspaces 的手机上安装；
2. 点击桌面图标 **DS Console** 并授予 Root 权限，即可免密进入容器首页；
3. 电脑浏览器访问首页顶部或通知栏显示的 `http://<手机IP>:7681`，在手机 App 点「改密码 / 设置」查看初始密码、修改自定义密码或生成 6 位配对码即可登录。

### 方式二：刷入 KernelSU / APatch 模块（开机自启）
下载 `ds-console-ksu-module.zip` 直接在 KernelSU Manager / APatch 中刷入并重启，支持开机自动拉起后台服务，并可通过模块「操作」按钮查看地址与初始密码，或点击 WebUI 入口打开。

### 方式三：独立 arm64 二进制运行
下载 `ds-console-arm64` 推送至手机，以 Root 运行：
```sh
chmod +x ds-console-arm64
./ds-console-arm64 --port 7681 --data-dir /data/adb/ds-console
```

---

## 本地从源码构建（Windows）

### 前置环境
- Node.js 20+ (`npm`)
- Rust (`rustup target add aarch64-linux-android`) + `cargo-ndk`
- Android SDK（含 `ndk`、`build-tools`、`platforms`）+ JDK 21

### 一键构建全部产物（前端 + Rust arm64 + KernelSU 模块 + 签名 APK）
```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-apk.ps1
```

附加 `-Install` 参数可在构建完成后直接通过 `adb install -r` 安装并拉起手机上的 App：
```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-apk.ps1 -Install
```

产物输出在 `dist/` 目录：
- `dist/ds-console.apk` — 签名 Android 安装包
- `dist/ds-console-ksu-module.zip` — KernelSU / APatch 模块压缩包
- `dist/ds-console-arm64` — 独立 Android arm64 可执行文件

### 项目目录结构
```text
├── backend/       # Rust 后端守护进程（Axum + Tokio + 原生 Bionic PTY + 静态内嵌）
├── frontend/      # React + TypeScript + Vite + xterm.js 响应式 PWA 前端
├── android-app/   # 原生 Android App（Foreground Service + WebView + 文件上传/下载接管）
├── ksu-module/    # KernelSU / APatch 开机自启与 WebUI 模块模板
└── scripts/       # Windows 一键构建、APK 签名打包与 ADB 部署脚本
```

---

## 贡献者

- **Gemini / Antigravity** (Google DeepMind) — 架构设计、Rust 后端引擎、React/xterm.js 前端界面、Android 原生封装与真机测试验证

## License

[MIT](./LICENSE)
