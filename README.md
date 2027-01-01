# OplusChargeBoost

全平台通用充电控制模块，不绑定任何单一机型。自动按设备底层能力选择充电控制路线，WebUI 实时展示从系统底层读取的机型标识、遥测数据与充电会话曲线。

- **作者**：叶子
- **仓库与反馈**：[nnrz/OplusChargeBoost](https://github.com/nnrz/OplusChargeBoost) ｜ [Releases 下载](https://github.com/nnrz/OplusChargeBoost/releases) ｜ [Issues](https://github.com/nnrz/OplusChargeBoost/issues)
- **上游与引用**：[枫落1911 / aapplle/op13-cvchg](https://github.com/aapplle/op13-cvchg)（原作者项目，GPL-2.0-only）· [ItosEO/COUI-Kit](https://github.com/ItosEO/COUI-Kit)（COUI 设计语言，MPL-2.0）· [uiarc.dev](https://uiarc.dev/license)（Arc UI 免费组件，MIT）
- **许可**：项目整体 **GPL-2.0-only**（详见 [LICENSE](./LICENSE)）；第三方依赖与上游引用见 [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md)
- **当前版本**：`v1.2.0`（`versionCode=1020`，tag `v1.2.0`）
- **版本号规则**：`MAJOR.MINOR.PATCH`；大版本变更递增 `MAJOR`（`x.y.y`），重要功能更新递增 `MINOR`（`y.x.y`），小功能与修复递增 `PATCH`（`y.y.x`）。
- **模块简介**：全平台通用充电控制——支持 `oplus-votable` 恒压温控加速、5.15 内核 SVOOC 直连限流与标准 `power_supply` 限流/只读监控；搭载 COUI 侧边栏界面、详细信息页、底层机型标识展示、按充电会话记录的充电曲线与多重安全保护。

## 平台自动路由

模块安装期与服务启动时按固定优先级自动选择路线，无需手动指定机型：

1. **oplus-votable 闭环调压（`voter`）**：设备具备可写 `oplus-votable`（procfs 或已挂载可写 debugfs）及完整安全节点时，使用恒压 / 闭环温控加速方案（UFCS、SVOOC、PPS 自适应功率、夜间温控、PPS 55W 运行期解锁、Mode A1 关机电压解容与曲线尾段续记）。
2. **5.15 SVOOC 直连限流（`a17-svooc-cap-only`）**：当有线 voter 不可用、且内核 KMI 精确为 `5.15-android13-8-4k` 时，通过精确匹配的 `opluschargeboost.ko` 探针在 `set_fastchg_current` 处向下限制 SVOOC 电流上限（只降不升，不做恒压反馈闭环），支持高温退回原厂滞回保护，以及默认关闭的低电流满充保护（6 秒租约自动失效）。同时兼容 Android 17 / 5.15 的 debugfs `battery_debug/votables` 节点，可在 PHN110 等直连机型上使用 Mode A1 关机电压解容，而不会切换或破坏直连充电路线。
3. **通用标准 sysfs（`generic-sysfs`）**：其他不支持 `oplus_chg_v2` 的设备使用标准 `/sys/class/power_supply` 读取电压、电流、电量与温度。若探测到白名单内的可写标准限流节点，可按 `GENERIC_CAP_MA` 向下限流并在关闭/拔线/高温/停服时恢复原值；没有安全可写节点时自动只读监控与记录，**不加载 `opluschargeboost.ko`、不修改私有充电节点**。

## 界面与功能亮点

- **COUI 侧边栏 WebUI**：React 19 + TypeScript + `uiarc.dev` 免费组件重写，IIFE 离线脚本兼容 KernelSU / Magisk WebView，支持亮暗主题；侧边导航五页：**主页 / 详细信息 / 调参 / 记录 / 诊断**。主页仅保留关键摘要，详细信息页展示伪装前/后温度与完整遥测。
- **充电加速总开关**：`CHARGE_ACCEL_ENABLE` 一键关闭/开启温控改写、厂商温控配置覆盖、亮屏快充与降流解锁，关闭时自动清理并恢复原厂策略。
- **A17 亮屏快充备用接管**：优先 `ignore_screen_state`，其次 FCC 节点；两者不可用时使用可写的 `bcc_current`，按当前 `svooc_ibus_ma` 上限写入，息屏/拔枪恢复原值。
- **A17 亮屏 AP 电流覆盖**：`A17_SCREEN_BOOST` 默认开启；通过 kretprobe 将亮屏 `ap_current` 提升到 `svooc_ibus_ma` 上限，仍受原厂 `max_curr/temp_curr/bcc_curr/full_limit` 限制；可在 WebUI 关闭，运行期开关无需重启。
- **每次充电独立 CSV**：每次插枪充电生成一个记录文件，拔枪收尾；`CSV_RETENTION_COUNT` 可设置保留数量（默认 30，0=不限制），自动清理最旧记录且永不删除当前会话。
- **底层机型标识展示**：顶栏徽标与“当前设备”卡片展示 `ro.product.model`、`ro.product.device`、SoC、内核 KMI 与当前路由，数据全部从设备底层属性读取，不硬编码机型。
- **可关闭的信息提示**：蓝色信息提示支持一键关闭并记忆（内容明显变化时可重新出现，可一键恢复已隐藏提示）；高温、钩子未就绪、冲突等警告/危险提示不可关闭。
- **充电会话曲线**：所有路线均持续生成会话 CSV，支持实时刷新、多指标曲线切换、空会话过滤与清理、导出到 Download 与删除。
- **安全边界**：不刷分区、不改 `dtbo`、不修改原厂驱动镜像；高温达到上限、拔线、停服或卸载自动交还原厂充电策略。

## 温控改写加速（独立实现，可选）

- 独立实现的温控改写与功率释放策略（**不含刷新率改写，不依赖任何第三方温控代码**）：通过 bind 挂载伪装 thermal_zone 温度、power_supply/battery 温度与 uevent TEMP，并覆盖改写厂商温控配置（`sys_high_temp_protect_*.xml`、`sys_thermal_control_config*.xml`、`sys_thermal_config.xml`、`devices_config.json`、`QEGA_Config.txt`、`charging_*.txt`）。
- 三态模式 `THERMAL_REWRITE_MODE`：`0` 关闭 / `1` 仅充电时开启（默认） / `2` 始终开启；真实电池温度达到 `THERMAL_REAL_STOP`（默认 44°C）时自动撤销电池伪装，回落 1°C 恢复。真实温区温度不高于伪装目标时不抬高温度，直接解除该温区伪装。
- A17 直连路线额外支持 **亮屏快充**（`SCREEN_FAST_CHARGE`：`ignore_screen_state` 或 FCC 回写）与 **降流解锁**（`COOL_DOWN_UNLOCK`：`cool_down=0` + 20s 复查 + 失败退避）。
- 警告：温度伪装会让系统显示温度低于实际温度，存在过热风险；异常发热请将模式设为 `0`。详见 [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md)。

## 界面风格（COUI）

WebUI 采用 COUI（ColorOS 17「凝光视效」）设计语言：`#0080FF` 蓝色强调色、`#F0F1F2` / `#000000` 页面底色、28px 卡片圆角、胶囊控件、玻璃质感侧边栏、分层渐变模糊与卡片高光/按压动效。折叠屏外屏（窄屏/矮横屏）功能栏自动移到顶部横向，内屏保持侧边导航。设计 token 移植自 [ItosEO/COUI-Kit](https://github.com/ItosEO/COUI-Kit)（MPL-2.0）；COUI-Kit 为 Android Jetpack Compose 库，本 WebUI 为 React 实现，仅移植设计语言。

## 安装与更新

1. 前往 [Releases](https://github.com/nnrz/OplusChargeBoost/releases) 下载最新的 `opluschargeboost-universal-*.zip`。
2. 在 KernelSU 或 Magisk 中刷入并重启手机。
3. 模块默认内置更新源 `updateJson`，后续正式版发布可在管理器中检查更新。

> 反馈问题时，请在模块 WebUI 的“诊断”页点击 **一键导出诊断包**，将 ZIP 附到 [Issues](https://github.com/nnrz/OplusChargeBoost/issues) 提交。

## 仓库结构与构建

```text
.github/workflows/     GitHub Actions：多 KMI 构建与 Release 发布、上游 Fork 同步
Cargo.toml             纯 std 零外部 crate 的 Rust 工程清单
abi/                   特定 GKI 符号 CRC 覆盖表（云端 CI 用）
release-notes/         当前版本的 Release 说明文件
src/
  ├── opluschargeboost.c          内核辅助模块源码（仅 5.15 直连 KMI 与 6.1+ voter 路线使用）
  ├── opluschargeboost.symvers    默认符号 CRC 表
  ├── rust/            静态主控与 WebUI 后端（device / generic / session_log / service / webui/ 等）
  └── build.sh         唯一构建、测试、门禁与打包脚本
tools/gen_symvers.py   从 GKI abi.stg 生成 Module.symvers
webui/                 React 19 + TypeScript + Vite + Arc 前端源码与 Vitest 测试
dist/opluschargeboost/            英文产物目录（模块打包目录，webroot 由 webui/ 构建生成）
```

### 本地构建命令

```bash
./src/build.sh --webui-build      # 用 pnpm/Vite 构建 WebUI 到 dist/opluschargeboost/webroot
./src/build.sh --webui-check      # 构建 WebUI 并跑离线门禁 + Vitest 单测
./src/build.sh --rust             # cargo test + clippy + 交叉编译 AArch64 静态 bin/opluschargeboost
./src/build.sh --all --pack       # 构建主控与 ko、过全部门禁并打包 zip
./src/build.sh --release-check    # 发版前版本与 release-notes 一致性校验
```

- 编译 `.ko` 需要指定内核树 `KT`（含 `Module.symvers`），推荐直接使用本仓库 GitHub Actions 多 KMI 矩阵。
- WebUI 必须使用 IIFE 经典脚本（禁止 `type="module"` 与外部网络脚本/样式），以保证各类 Root 管理器的本地 WebView 均可加载。

## 许可证

本项目整体以 **GPL-2.0-only** 发布，完整许可文本见 [LICENSE](LICENSE) 与 [LICENSES/GPL-2.0-only.txt](LICENSES/GPL-2.0-only.txt)。
第三方组件（Arc UI 免费组件 MIT、COUI-Kit 设计语言 MPL-2.0、WebUI 生产依赖许可）见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 与 [webui/THIRD_PARTY_LICENSES.txt](webui/THIRD_PARTY_LICENSES.txt)；许可文件随模块 zip 与 Release 一并分发。
