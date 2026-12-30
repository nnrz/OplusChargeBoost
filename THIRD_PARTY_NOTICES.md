# Third-Party Notices / 第三方组件与授权说明

**OplusChargeBoost** 是一个独立发布的全新项目（作者：**叶子**），代码与设计基于以下上游项目。
各上游许可彼此独立、互不替代；本仓库按文件级保留各自许可，详见 [LICENSE](./LICENSE) 与 [LICENSES/](./LICENSES)。

## 1. op13-cvchg（原作者项目，GPL-2.0-only）

- 上游原始作者：**枫落1911**（本项目在其基础上独立重构并更名发布）
- 上游仓库：https://github.com/aapplle/op13-cvchg
- 许可：GNU General Public License v2.0 only（GPL-2.0-only）
- 使用范围：本项目内核模块 `src/opluschargeboost.c` 与 `src/rust/` 中保留
  `SPDX-License-Identifier: GPL-2.0-only` 头的文件（控制引擎、votable 后端、UV 解容、WebUI 后端等）
  均源自该上游，继续按 GPL-2.0-only 授权。**在此特别声明并引用原作者项目。**

## 2. XiaohaoQvQ/QuickCharge（MITNC-1.0）

- 上游：https://github.com/XiaohaoQvQ/QuickCharge
- 版权：Copyright (c) 2026 Xiaohao
- 许可：**MITNC-1.0（MIT + No Claude License）**，全文见 [LICENSES/MITNC-1.0.txt](./LICENSES/MITNC-1.0.txt)
- 使用范围：`src/rust/thermal_rewrite/`（温区温度伪装、power_supply/uevent 温度伪装、厂商温控配置覆盖层）
  与 `src/rust/charge_accel.rs`（亮屏快充、降流解锁）移植/改写自该项目的 `src/thermal.rs`、`src/cfg.rs`、
  `src/features.rs`。仅移植**温控改写与充电加速**部分，**未**移植刷新率改写（`hz_*`、`mcfr`、`xf_fps`、
  `thermallevel_to_fps.xml` 相关逻辑）。
- 合规要求：按 MITNC-1.0 第 1 条，本声明与该许可全文随所有副本/衍生分发保留；其第 2 条
  （NO CLAUDE EXCLUSION）同时适用于本项目的再分发，任何将该许可授予 Excluded Party 的行为无效。

## 3. ItosEO/COUI-Kit（MPL-2.0）

- 上游：https://github.com/ItosEO/COUI-Kit
- 许可：Mozilla Public License 2.0（MPL-2.0），全文见 [LICENSES/MPL-2.0.txt](./LICENSES/MPL-2.0.txt)
- 使用范围：`webui/src/coui.css` 的设计 token（ColorOS 17「凝光视效」配色、圆角、阴影、字体与模糊材质）
  参照 COUI-Kit 的 `CouiColor`/`CouiPresets` 及其 `Pages/style.css` 网页演示实现。COUI-Kit 本身是
  Android Jetpack Compose 组件库，本项目 WebUI 为 React + TypeScript，仅移植设计语言，未引入其 Kotlin 代码。

## 4. 许可兼容性说明

- MPL-2.0（项目整体）与 MITNC-1.0（温控/加速组件）**不冲突**：MITNC-1.0 为宽松许可（MIT 基础 + 使用方限制），
  允许并入更大作品分发；其要求（保留声明与第 2 条限制）已在本文件中满足。
- GPL-2.0-only 文件与 MPL-2.0 项目整体按文件级并存：GPL 文件单独构成其许可边界，MPL 覆盖其余文件；
  本项目以「独立文件聚合」方式分发，避免对 GPL 文件附加额外限制。
- 若下游需要与 GPL-2.0-only 文件或 MITNC-1.0 组件进行更强整合，请自行按对应许可条款评估（本项目不提供法律意见）。
