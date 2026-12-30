# Third-Party Notices / 第三方许可说明

本仓库（OplusChargeBoost）包含或移植了以下第三方项目的设计/代码，特此署名：

## XiaohaoQvQ/QuickCharge（MITNC-1.0）

- 上游：https://github.com/XiaohaoQvQ/QuickCharge
- 许可：MITNC-1.0（MIT + No Claude License），全文见上游仓库 `LICENSE`。
- 使用范围：`src/rust/thermal_rewrite/`（温区温度伪装、power_supply/uevent 温度伪装、厂商温控配置覆盖层）与
  `src/rust/charge_accel.rs`（亮屏快充、降流解锁）为移植/改写自该项目的 `src/thermal.rs`、`src/cfg.rs`、
  `src/features.rs` 相关逻辑（仅温控改写与充电加速部分；**未**移植刷新率改写 `hz_*`/`mcfr`/`xf_fps`）。
- 注意：MITNC-1.0 含额外使用限制条款，与本仓库 GPL-2.0-only 存在条款差异；如需再分发请自行评估合规性。

## ItosEO/COUI-Kit（MPL-2.0）

- 上游：https://github.com/ItosEO/COUI-Kit
- 许可：Mozilla Public License 2.0（MPL-2.0）。
- 使用范围：`webui/src/coui.css` 中的设计 token（ColorOS 17「凝光视效」配色、圆角、阴影、字体与模糊材质）参照
  COUI-Kit 的 `CouiColor`/`CouiPresets` 及 `Pages/style.css` 网页演示实现；COUI-Kit 本身是 Android Jetpack Compose
  组件库，本仓库 WebUI 为 React + TypeScript，仅移植其设计语言，未引入 Kotlin 运行时代码。
