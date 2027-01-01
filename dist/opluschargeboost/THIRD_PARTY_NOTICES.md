# Third-Party Notices / 第三方组件与授权说明

**OplusChargeBoost** 由 **叶子** 独立发布，整体以 **GPL-2.0-only** 授权（全文见 [LICENSE](./LICENSE) 与 [LICENSES/GPL-2.0-only.txt](./LICENSES/GPL-2.0-only.txt)）。
本项目的温控改写、温度伪装、厂商温控配置覆盖、亮屏快充与降流解锁功能均为**独立实现**，不依赖任何第三方温控项目代码。
以下为本项目引用的上游代码与设计资源归属；各上游授权不相互替代，许可文本随仓库、模块 zip 与 GitHub Release 分发。

## 1. aapplle/op13-cvchg（上游原始作者项目，GPL-2.0-only）

- 上游原始作者：**枫落1911**
- 上游仓库：https://github.com/aapplle/op13-cvchg
- 许可：GNU General Public License v2.0 only（GPL-2.0-only）
- 使用范围：内核模块 `src/opluschargeboost.c` 与 `src/rust/` 中带 `SPDX-License-Identifier: GPL-2.0-only` 头的源程序（控制引擎、votable 后端、UV 解容、WebUI 后端等）源自该上游，继续按 GPL-2.0-only 授权。
- 义务：分发时保留版权与许可声明、随附 GPL-2.0 全文并提供对应完整源码（本仓库即完整源码），修改文件保留显著变更说明；本模块 `MODULE_LICENSE("GPL")` 与内核 GPL 兼容。

## 2. ItosEO/COUI-Kit（COUI 设计语言，MPL-2.0）

- 上游：https://github.com/ItosEO/COUI-Kit
- 许可：Mozilla Public License 2.0（MPL-2.0），全文见 [LICENSES/MPL-2.0.txt](./LICENSES/MPL-2.0.txt)
- 使用范围：`webui/src/coui.css` 中的设计 token（ColorOS 17「凝光视效」配色、圆角、阴影、字体与模糊材质）参照 COUI-Kit 的 `CouiColor`/`CouiPresets` 及 `Pages/style.css` 网页演示实现；COUI-Kit 本身是 Android Jetpack Compose Kotlin 组件库，本仓库 WebUI 为 React + TypeScript，仅移植设计语言，未引入 Kotlin 运行时代码。
- MPL-2.0 文件级许可与 GPL-2.0-only 项目整体分发并存；MPL-2.0 第 3 条允许聚合分发，完整 MPL-2.0 文本随附。

## 3. uiarc.dev Arc UI 免费组件（MIT）

- 上游：https://uiarc.dev/license
- 版权：Copyright (c) 2026 Elia Kuratli
- 许可：MIT License，全文见 [LICENSES/Arc-UI-MIT.txt](./LICENSES/Arc-UI-MIT.txt)
- 使用范围：`webui/src/components/arc/` 中使用的 Arc UI 免费组件（仅 Free/MIT 组件，未使用 Pro 组件）。
- 义务：在所有副本或实质部分保留版权与许可声明；本声明与该许可全文随模块 zip 与 Release 分发。

## 4. WebUI 前端生产依赖

- `webui/package.json` 的生产依赖（React、ReactDOM、motion、Radix UI、Hugeicons 等，共 45 个包）的许可与许可文本汇总见 [webui/THIRD_PARTY_LICENSES.txt](webui/THIRD_PARTY_LICENSES.txt)，随模块 zip 的 `webroot/THIRD_PARTY_LICENSES.txt` 分发。
- 严禁引入需付费 token 的 Pro 组件、外部 CDN 脚本或样式；离线 IIFE 产物仅包含本地资源。

## 5. 分发与合规核对

- 模块 zip 与 GitHub Release 均包含：`LICENSE`、`LICENSES/GPL-2.0-only.txt`、`LICENSES/MPL-2.0.txt`、`LICENSES/Arc-UI-MIT.txt`、`THIRD_PARTY_NOTICES.md`、`webroot/THIRD_PARTY_LICENSES.txt`。
- 本文件记录事实与许可文本，不构成法律意见；如涉及再分发或二次开发，请按对应许可条款核对。
