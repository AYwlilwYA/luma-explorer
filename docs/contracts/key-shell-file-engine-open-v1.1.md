# 文件管理底座契约 v1.1.0 · 打开文件与打开方式

本契约补充 [文件管理底座 v1.0.0](key-shell-file-engine-v1.md) 的命令段。窗口由产品宿主实现。下面的 Rust API 位于 `key-shell-file-engine` v0.6.0，包中同时附带原字节 v1.0.0 契约。

## 宿主调用

| 动作 | Rust 入口 | 结果 |
|---|---|---|
| 从浏览条目取得文件引用 | `Target::from_entry(folder, entry)` | 保留目录和文件身份。 |
| 从搜索或宿主选择器路径取得引用 | `Browser::resolve_file_target(path)` | 获取当前文件身份，无需枚举整个父目录。 |
| 双击或 Enter 打开文件 | `Browser::open_default_file(file)` | 异步请求默认关联应用打开。无关联返回 `NoFileAssociation`，宿主可以据此展开自己的打开方式菜单。目录由宿主导航。 |
| 枚举打开方式 | `Browser::list_open_with(file)` | `OpenChoices` 含扩展名、默认应用和候选，每个候选含显示名、推荐标记、匹配到的默认标记、可选图标和动作令牌。 |
| 读取当前默认应用 | `Browser::query_default_app(file)` | 返回有效关联的 ProgID，以及可查询的名称、应用 ID 和可执行文件路径。无关联返回 `None`。 |
| 打开应用图标 | `Browser::open_app_icon(icon, edge)` | 请求 16～256 像素的 BGRA 图标。资源不可用时宿主可显示通用图标。 |
| 用注册应用打开一次 | `Browser::open_with_choice(token)` | 以关联处理器打开绑定的单个文件。 |
| 选择本地应用 | `Browser::inspect_open_program(program)` | 校验用户选中的本地 32 位或 64 位 `.exe`，返回名称、图标和验证令牌。 |
| 用本地应用打开一次 | `Browser::open_with_program(file, token)` | 把文件作为单个 Windows 参数交给程序，返回已创建的进程 ID。 |
| 修改系统默认应用 | `open::open_default_apps_settings(owner)` | 打开 Windows 默认应用设置。由用户确认，宿主返回后重新查询关联。 |

## 行为

- 正式底座已移除 `shell::open_with(path, owner)` 和 `SHOpenWithDialog` 调用。宿主迁移到 `list_open_with` 和 `open_with_choice`。已有的 Shell 命名空间 `invoke_native` 入口仍可供明确发起的原生命令使用。
- 候选令牌限所属 `Browser` 会话，有效期五分钟。宿主保存 Rust 令牌，向网页层只传宿主生成的行 ID。令牌被消费、过期或文件身份变更后，从当前选择重新获取。关联列表变更时重新枚举，选中的关联不再可用则返回 `StaleReference`。
- 注册应用支持 Windows 返回的传统或打包关联，Windows 未返回的程序可经宿主选择本地 `.exe`。远程可执行文件、脚本、快捷方式和重解析点不接受为所选程序。程序与文件路径分别传给 Windows，用户选择只执行一次。
- 开启动作是异步请求，取消可阻止尚未分发的启动。应用已接收启动请求后，请求成功代表已交付。默认设置入口只负责打开系统页面，系统默认值在页面中由用户修改。底座不会写入 `UserChoice`。 [Windows 默认应用平台](https://learn.microsoft.com/en-us/windows/apps/develop/windows-integration/default-apps-platform) · [打开默认应用设置](https://learn.microsoft.com/en-us/windows/apps/develop/launch/launch-default-apps-settings)
- 输出的候选注册表仅用于显示和一次性选择，图标资源单独按需提取。诊断复用 `tracing` 的操作名、耗时和结果字段。

## 验收

Windows 验收用 `open_probe`。夹具目录含名为 `open-fixture.exe` 的无窗口程序，它接收一个路径参数并将文件原字节写到同名 `.received` 文件。探针覆盖实际系统关联及图标、跨会话令牌拒绝、无关联、带空格和中文路径的本地 EXE 启动以及失效引用。注册应用界面和默认应用设置页的可见交互需随产品宿主验收。

Windows 实测 TXT 返回 17 个应用候选，16 个可获取图标。没有默认关联的未知扩展名仍返回可供选择的通用候选。一次性启动完整交付所选路径，并保持有效默认关联不变。
