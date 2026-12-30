# opluschargeboost 恒压充电控制 · 使用说明（v2.0.0）

作者：`枫落1911（二改By叶子）`（原作：枫落1911，二改：By 叶子）。本模块为多平台通用设计，按运行时硬件接口自动选择控制路线。

## 1. 三条控制路线说明

| 路线 | 触发条件 | 行为与安全边界 |
| --- | --- | --- |
| `voter`（闭环调压） | 检测到可用 `oplus-votable` 与完整安全节点 | 启用原项目 UFCS / SVOOC / PPS 恒压与温控加速、夜间温控、壳温协同、保护回退与钩子管理 |
| `a17-svooc-cap-only`（SVOOC 直连） | 无 voter，且 KMI 精确为 `5.15-android13-8-4k` | 仅向下限制 SVOOC 请求电流上限（只降不升，无恒压反馈闭环），高温自动交还原厂并滞回恢复 |
| `generic-sysfs`（通用标准路线） | 不支持 `oplus_chg_v2` 但有标准电源节点 | 读取标准 `power_supply` 数据；有白名单可写限流节点时可向下限流并自动恢复原值，否则只读监控；不加载 ko |

## 2. WebUI 功能指南

- **概览**：顶栏显示底层读取的当前机型徽标，“当前设备”卡片展示型号（`ro.product.model`）、设备代号（`ro.product.device`）、SoC / KMI 与路线，其余区域显示电压、电流、功率、电量、温度与路线专属状态。
- **调参**：仅展示当前路线真正生效的配置项（例如 5.15 直连只显示 VOOC 开关、`SVOOC_CAP_MAX` 与温度边界；通用路线只显示 `GENERIC_CAP_MA` 与温度边界），隐藏其他路线的不适用参数。修改后点顶部“保存配置”。
- **记录**：列出历史与当前充电会话 CSV，支持实时刷新、功率/电流/温度/SOC 曲线切换、过滤空会话、导出与删除。
- **诊断**：查看进程/钩子或通用节点状态、拉取运行日志、硬件侦察（`recon`）与一键导出脱敏诊断包。

### 提示关闭规则

- 蓝色信息提示右上角可关闭，关闭状态保存在本地；同一条提示再次刷新不会反复弹出。
- 内容显著变化时会重新显示；可在提示区点击“恢复已隐藏提示”还原全部已关闭提示。
- 高温、服务未运行、钩子异常或功能冲突等警告/危险提示不提供关闭按钮，确保安全提醒可见。

## 3. 常用配置项（`opluschargeboost.conf`）

| 配置键 | 默认值/说明 | 有效范围 |
| --- | --- | --- |
| `GENERIC_CAP_MA` | 通用路线电流上限，`0` 表示关闭限流并恢复原厂 | `0` 或 `300..20000`（mA，仅向下） |
| `SVOOC_CAP_MAX` | SVOOC 上限（5.15 直连 / voter SVOOC 用） | `500..12700` mA（100 mA 步进） |
| `UFCS_CAP_MAX` / `PPS_CAP_MAX` | UFCS / PPS 总线电流封顶（voter 路线） | `500..13700` / `500..6000` mA |
| `VOOC_ENABLE` | SVOOC 开关（5.15 直连下关闭立即释放上限） | `0` / `1` |
| `ENGAGE_MAX_TEMP` / `ENGAGE_RESUME_TEMP` | 高温退回阈值 / 降温恢复阈值（0.1°C） | 退回 `350..495`（49.5°C），恢复须低于退回 |
| `THERMAL_TARGET` | 闭环温控目标温度（仅 voter 路线） | `300..495`（0.1°C） |
| `UFCS_ENABLE` / `PPS_ENABLE` | UFCS / PPS 协议开关（voter 路线） | `0` / `1` |

> 完整参数以 WebUI 表单提示与 `opluschargeboost.conf` 注释为准；所有配置项保存时都会做后端安全校验，不满足跨键约束会被拒绝写入。

## 4. A17 低电流满充保护（高级）

- 内核参数 `a17_full_guard` 默认 `0`（关闭），`a17_full_stat` 只读输出 `ok seen suppressed passed armed`。
- 仅在满足安全窗口（温度 < 43°C、VBAT ≤ 4350mV、SOC ≤ 90% 等）时由服务每 2s 续租（租期 6s），且只拦截精确匹配的两个低电流满充调用点。
- 手动控制（root）：`echo 1 > /sys/module/opluschargeboost/parameters/a17_full_guard` 开启续租请求；`echo 0 > /sys/module/opluschargeboost/parameters/a17_full_guard` 立即关闭。

## 5. 安全与卸载

- 不刷 boot、不改 `dtbo`、不改原厂充电模块文件；停用/高温/异常退出时自动写回限流原值并释放控制。
- 在 KernelSU / Magisk 中禁用或卸载模块并重启即可完全恢复原厂状态。

反馈请附带 WebUI 导出的诊断包提交到 [GitHub Issues](https://github.com/nnrz/OplusChargeBoost/issues)。
