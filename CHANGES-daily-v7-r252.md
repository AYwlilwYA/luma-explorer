# LumaShell daily-v7 r252 变更记录（含 r251 全部改动）

## 新增：Luma 设置（`luma-settings`）4 项原生 Windows 系统后端接入
1. **Windows Update COM 实时检查**（`apps/luma-settings/src/windows_pages/updates.rs`、`windows_pages.rs`）
   - 在「Windows 更新 → 更新状态」页新增 `sys/update/com_check`（`检查 Windows 更新`），后台 STA 线程直接调用 `Win32_System_UpdateAgent`（`IUpdateSession` / `CreateUpdateSearcher` / `Search("IsInstalled=0 and IsHidden=0")`）实时检索待安装更新，并逐项列出重要更新与可选更新。
2. **移动热点原生开关与状态读取**（`apps/luma-settings/src/device/wireless.rs`、`device.rs`）
   - 通过 WinRT `NetworkOperatorTetheringManager` 读取当前移动热点启停状态、已连接/最大设备数及热点 SSID，在「网络和 Internet → Wi-Fi」页新增 `device/wifi/hotspot` 原生开关（调用 `StartTetheringAsync` / `StopTetheringAsync`）。
3. **Windows 安全中心与 TPM 2.0 健康状态**（`apps/luma-settings/src/windows_pages.rs`）
   - 动态加载 `wscapi.dll`（`WscGetSecurityProviderHealth`）与 `tbs.dll`（`Tbsi_GetDeviceInfo`），在「隐私和安全 → 应用权限」页新增 `Windows 防火墙`、`防病毒与实时保护`、`TPM 安全芯片` 三项实时状态。
4. **原生 `WlanApi` 附近 Wi-Fi 实时扫描**（`apps/luma-settings/src/device/wireless.rs`、`device.rs`）
   - 通过 `WlanOpenHandle` / `WlanEnumInterfaces` / `WlanGetAvailableNetworkList` / `WlanScan` 直接在「Wi-Fi」页列出附近可用无线网络（SSID、WPA3/WPA2/开放安全类型、信号强度百分比、已连接/已保存标记），并提供 `device/wifi/rescan`（`扫描附近 Wi-Fi`）主动触发重扫。
5. **搜索索引扩展**（`apps/luma-settings/src/win_app/navigation.rs`）
   - 支持直接搜索 `热点` / `hotspot` / `扫描` / `防火墙` / `防病毒` / `TPM` / `安全中心` / `Defender` 跳转对应页面。
