# SoundLock RS

**SoundLock RS** 是一款面向 Windows 10/11 的轻量级音频输出上限限制器，使用 **纯原生 Rust（Win32 + Direct2D + DirectWrite + WASAPI）** 从零编写。

项目灵感源自经典的 Sound Lock，针对原版在现代 Windows 下的多项历史痛点进行了底层重构：彻底修复托盘右键菜单不自动消失、高 DPI 模糊、多显示器弹窗错位、手动调音量反炸耳等问题，并新增了**按应用独立限幅（Per-App）**、**立体声联动（Stereo Link）**与**多语言界面（中文 / English / Русский）**。

---

## 核心特性

- **极致轻量零依赖**：单文件 Release 体积仅 **~350 KB**，无需安装任何运行库或 WebView2，全部界面与托盘图标均由代码实时矢量绘制。
- **自适应 WASAPI dB 域响应式限幅**：
  - 独立高优先级音频线程 + 高分辨率可等待定时器（`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`）：有音频播放时以 **5ms（200 Hz）** 追踪 Windows 音频引擎（~10ms 周期）的峰值变化；静音超过 2 秒后自动降频至 **50ms（20 Hz）** 低功耗待机；暂停且隐藏窗口时阻塞休眠（**0 Hz 唤醒**）。
  - 统一使用 **`-60 dB ~ 0 dB`** 感知参考曲线（跨不同硬件范围的耳机/声卡保持一致分贝上限），支持瞬时 Attack、可调 dB/s 平滑 Release 及 O(1) 无漂移环形均值窗口。
  - 注销/关机收到 `WM_ENDSESSION (wParam != 0)` 时同步还原系统音量并保存配置，避免关机前音量残留在压低状态。
- **三种限幅模式**：
  - **主音量联动（Master）**：全局一致限幅，保持声像平衡。
  - **分声道限幅（Per-Channel）**：支持最多 64 声道动态选择，内置**立体声联动（Stereo Link）**防止单边巨响导致听声辨位偏移。
  - **按应用独立限幅（Per-App）**：基于 `IAudioSessionManager2` 单独限制超标应用，**不拉动系统主音量、不连带压低音乐/语音**，支持实时查看活跃会话并一键排除指定应用。
- **现代 Win10/11 交互体验**：
  - **Per-Monitor V2 高 DPI 自适应** + **多显示器工作区精准定位** + Win11 圆角与深浅色主题自动跟随 + **多语言切换（中文 / English / Русский）**。
  - 严格遵循微软 **KB135788** 规范的托盘右键菜单，点击外部或按 `Esc` 立即消失，无句柄泄漏。
  - 监听外部手动调节系统音量时平滑接管新基准上限，不再中断限幅导致突发炸耳。
  - COM 回调全程异步非阻塞通信，杜绝跨线程死锁；配置修改即时原子保存至 `%APPDATA%\SoundLockRS\config.ini`。

---

## 快捷操作

| 操作 | 功能 |
| :--- | :--- |
| **左键托盘图标** | 弹出 / 收起主控制面板 |
| **中键托盘图标** | 一键启用 / 暂停音量限制 |
| **右键托盘图标** | 打开快捷菜单（模式切换 / 设备切换 / 置顶 / 设置 / 退出） |
| **`Ctrl + Alt + Shift + L`** | 全局快捷键：一键启用 / 暂停限幅（默认关闭，避免与 IDE 快捷键冲突，可在设置中开启） |
| **主面板滚轮 / `↑` `↓`** | 调整阈值上限（按住 `Shift` + 滚轮为 1% 精细微调） |
| **主面板 `Space` / `Esc`** | 切换开关 / 隐藏面板 |
| **拖动主面板顶部栏** | 自由移动窗口位置（配合置顶模式常驻桌面） |

---

## 从源码编译

### 环境要求
- Windows 10 (1803+) / Windows 11
- Rust 工具链（MSVC 目标：`x86_64-pc-windows-msvc`）
- Visual Studio 2022（含 C++ 桌面开发工具链）

### 构建与测试

```powershell
# 运行单元测试
cargo test

# 编译优化后的单文件 Release 版本
cargo build --release
```

编译产物位于 `target\release\soundlock-rs.exe`。

---

## 项目结构

```text
soundlock-rs/
├── app.manifest            # PerMonitorV2 高 DPI 与 Common Controls v6 清单
├── build.rs                # MSVC 链接期嵌入清单脚本
├── Cargo.toml              # 依赖与体积/LTO 优化配置
└── src/
    ├── main.rs             # 入口、单实例唤醒、全局快捷键、Win32 消息循环
    ├── config.rs           # 原子配置持久化、安全开机自启注册表、系统主题检测
    ├── i18n.rs             # 多语言文案与格式化（中文 / English / Русский）
    ├── icon.rs             # 纯代码 2x2 超采样 32 位 ARGB 矢量托盘图标生成
    ├── audio/
    │   ├── mod.rs          # WASAPI 后台限幅引擎、设备热插拔与会话监控
    │   └── limiter.rs      # dB 域限幅算法、O(1) 环形缓冲区与单元测试
    └── ui/
        ├── mod.rs          # Direct2D/DirectWrite 工厂、主题色板、多屏定位
        ├── tray.rs         # KB135788 合规托盘图标与动态右键菜单
        ├── flyout.rs       # 纯 Direct2D 主浮窗（滑块 + 渐变电平表 + GR 指示）
        └── settings.rs     # 纯 Direct2D 可滚动高级设置窗口
```

---

## 原理与局限性说明

- **响应式限幅而非音频流内联 DSP**：本软件通过读取 WASAPI `IAudioMeterInformation` 峰值并调节系统/会话音量实现限幅。由于 Windows 共享模式音频引擎以约 **10ms** 为周期处理音频缓冲，突发巨响最开头的约 10ms 瞬态前沿仍会先播出后才被压低。如果需要 0 穿透的真前瞻砖墙限制器（Lookahead Brickwall Limiter），建议使用 Equalizer APO 等音频处理对象（APO）方案。
- **强制结束进程时的音量状态**：正常退出或系统注销/关机时软件会同步恢复原始音量；若在**主音量/分声道模式**下被任务管理器强制终止或异常断电，音量会暂时停留在当时的压低值，但软件会在开始压限时将原始基准持久化到 `%APPDATA%\SoundLockRS\restore.state`（恢复正常或退出时自动清除），**下次重新启动本软件时会自动检测并还原上次的原始音量**，不会把被压低的值误当成新基准（使用**按应用限幅 Per-App** 模式则完全不影响系统主音量）。

---

## 免责声明与许可

本项目为独立编写的开源 Rust 实现，与原版 Sound Lock（3 APPES Ltd.）无隶属关系，仓库不包含任何第三方闭源二进制文件。

本项目基于 [MIT License](LICENSE) 开源。
