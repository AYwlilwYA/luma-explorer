# Luma 文件管理器与资源管理器的功能差距

本次从 r266 独立副本构建 24 开始核对，更新至构建 40。压缩支持单列 Windows 11 24H2。版本、语言、文件系统、编解码器和已安装扩展都会影响结果。旧审计只用于查找主题。本文列出代码路径，不将功能入口、单元测试或旧版客机结果当作 Windows 11 实机验证。

文中 F 指 [apps/luma-files/src](../apps/luma-files/src)，E 指 [crates/file-engine/src](../crates/file-engine/src)，U 指 [crates/luma-ui/src](../crates/luma-ui/src)。调用系统接口读取列、提供 OLE 或解码图片可以保持 Luma 界面。需打开外部窗口的操作另列。

## 浏览与交互

微软的[文件资源管理器指南](https://support.microsoft.com/en-au/windows/experience/fileexplorer/file-explorer-in-windows)覆盖主页、快速访问、视图和右键菜单。

| 项目 | 当前实现及依据 | 差距和优先级 |
| --- | --- | --- |
| 导航与主页 | F/state.rs 的 PaneState::navigate_to、go_back 和 go_forward 管理历史。F/main.rs 的 send_navigate、地址栏和面包屑处理导航。F/engine_worker.rs 的 InitPlaces 与 enumerate_known_shell_folder_items 装入部分系统位置。启动参数经 F/main.rs 的 should_forward_to_native_explorer 判断，控制面板和部分 CLSID 路径仍转交原生资源管理器 | P1 核对固定目录增删与系统快速访问同步。当前不能宣称已复刻主页、云账户推荐、库或任意 Shell 命名空间 |
| 标签页与双栏 | F/main.rs 的 start_tab_drag、build_merge_tab_payload、send_merge_tab_payload 支持标签拖动与合并。F/state.rs 有 add_tab、close_tab、reopen_last_closed_tab，双栏各有历史 | P1 需验证多窗口跨 DPI 合并、关闭再恢复后的滚动与选择状态。双栏是 Luma 自带功能 |
| 视图 | F/state.rs 的 ViewStyle、grid、row_layout 与 U/file_grid.rs 包含超大、大、中、小图标、列表、详细信息、平铺、内容和分列。F/config.rs 的 update_folder_view_atomic 保存目录视图 | P1 核对窄窗、滚轮缩放、长文件名与非整数 DPI。视图可按目录保存，详细列配置仍是全局的 |
| 详细信息列 | F/column_catalog.rs 的 enumerate 在工作线程对当前目录调用 [IShellFolder2::GetDetailsOf](https://learn.microsoft.com/en-us/windows/desktop/api/shobjidl_core/nf-shobjidl_core-ishellfolder2-getdetailsof)、[GetDefaultColumnState](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ishellfolder2-getdefaultcolumnstate) 和 MapColumnToSCID。F/property_columns.rs 的 query_file_properties_for_dir 读取值。U/column_chooser.rs 与 F/main.rs 的 column_command 实现搜索、草稿、应用、取消及排序 | P1 旧版的 135 项来自内置表，原已选数漏计基本列。新枚举失败时标明备用列表。固定名称，额外保留 Luma 标记及已选失效列。无规范键的私有列不枚举，保护上限 4096。还缺按目录模板保存及通用属性排序，不能用固定数量断言系统等价 |
| 排序、分组与标记 | F/state.rs 的 SortField、toggle_sort、compute_group_bucket、grouped_visible_entries 处理常用字段。F/tags.rs 的 Catalog、Store、submit 和 F/config.rs 的 update_folder_alias_atomic 管理标签与别名 | P1 排序仅支持名称、修改时间、类型、大小、标记。Luma 标记与 Windows 的 System.Keywords 独立，需验证改名、移动与跨盘后的关联 |
| 搜索 | F/engine_worker.rs 的 search_via_daemon_ipc、run_mft_and_walk_search 和 F/index_daemon.rs 的 start_index_coordinator、handle_request 使用 IPC、固定卷索引与遍历回退。E/ntfs_links.rs 的 link_records 和 links_for 与 E/index.rs 已支持硬链接多名 | P1 核对普通用户读受限卷的状态和回退、双别名新增改名删除及重启。未见完整 Windows Search 内容筛选、云结果或所有卷持续最小权限采集的依据 |
| 快捷键 | F/main.rs 的 WM_KEYDOWN、WM_SYSKEYDOWN、move_keyboard_selection 支持地址栏、搜索、后退前进、上一级、复制剪切粘贴、撤销、标签开关恢复、F2、F5、Shift+F10 和视图数字键。空格用于快速查看 | P1 对照[微软快捷键表](https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows)，主窗口未见 Ctrl+Tab、Ctrl+N 和 Ctrl+Shift+N 的完整处理。Alt+P 经 handle_preview_shortcut 调用同一预览按钮与配置保存路径，跳过输入、组合键、弹窗和长按重复，待客机验证 |
| 辅助功能 | F/renderer.rs 的 hit_test_with_rect 和主窗口键盘处理提供指针和部分键盘操作。U/widgets.rs 的 draw_checkbox_mark 与列选择器共用矢量复选框 | P1 F 中未见 WM_GETOBJECT 返回 UI Automation 提供程序或完整可访问子项树。按[讲述人使用资源管理器](https://support.microsoft.com/en-us/accessibility/windows/use-a-screen-reader-to-explore-and-navigate-file-explorer-in-windows)核对名称、角色、展开、选中、焦点和进度播报，另验高对比度与字号放大 |

## 文件操作与恢复

微软的 [IFileOperationProgressSink](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ifileoperationprogresssink)列出了逐项进度和结果通知。Luma 采用自己的传输和日志。验收应覆盖失败项、原件位置、撤销以及实际残留。

| 项目 | 当前实现及依据 | 差距和优先级 |
| --- | --- | --- |
| 复制、移动及同名冲突 | F/engine_worker.rs 的 CopyOrMove、wait_transfer、copy_single_file_cancellable、can_replace_copy 和 journaled_move。F/transfer_conflicts.rs 的 ask、CopyTree::copy 处理分层冲突，U/dialog.rs 提供选择 | P0 本地普通文件复制支持受限替换，目录复制可以逐层处理冲突。移动同名不允许通用覆盖。需逐项验证保留双方、跳过、取消后已完成子项和源目录的状态，防止把部分完成报告成全部成功 |
| 覆盖与元数据 | F/engine_worker.rs 的 publish_replacement 与 F/transfer_conflicts.rs 的 preserve_target_dacl、prepare、restore、clean_confirmed、review 负责提交、备份收据及恢复。已有 copy_preserves_ads_times_attributes_and_rejects_conflict 等回归 | P0 对照[复制和移动时的权限](https://learn.microsoft.com/en-us/troubleshoot/windows-client/windows-security/permissions-on-copying-moving-files)，分开检查同卷移动、跨卷移动、新建子项和替换。仅保护目标 DACL 无法保证所有者、SACL、EFS、压缩、稀疏、重解析点和跨文件系统元数据。收据和实物不匹配时应停止自动清理 |
| 跨卷移动与撤销 | E/operations/move_recovery.rs 的 prepare、restore、cross_volume_recovery_history、discard_cross_volume_backup 持久记录。F/engine_worker.rs 的 UndoById、DiscardCrossVolumeBackup 和 CrossVolumeBackupsLoaded 连接界面 | P0 两个真实卷分别验证移动后重启、还原后重启、盘符变化、空间不足、目标被占用和备份失配 |
| 回收站 | F/engine_worker.rs 的 recycle_path_win32 调用 SHFileOperationW。scan_direct_recycle_bin_entries、parse_recycle_bin_i_file、restore_recycle_item、restore_without_replace 和 RestoreRecycleItems 处理系统条目、同名避让和还原。DeletePermanent 另走永久删除 | P0 验证系统创建的原始条目、原父目录消失、损坏元数据与权限拒绝。网络、可移动介质及第三方回收站不宜套用本地卷结论 |
| ACL 与共享 | F/main.rs 的 open_custom_properties 展示属性。F/engine_worker.rs 使用 icacls.exe 查询权限。PropertiesNativeTab 进入 ShowProperties，经 ShellExecuteExW 或 NativeVerb::Properties 打开系统属性。E/interop.rs 提供 security_descriptor 查询 | P1 安全和共享编辑仍调用系统。文本解析受系统语言影响，缺少完整可编辑的显式和继承 ACE、有效访问及提交后复查 |

## 外部集成与预览

| 项目 | 当前实现及依据 | 差距和优先级 |
| --- | --- | --- |
| 右键菜单 | F/main.rs 的 open_file_menu、finish_menu，F/shell_ext.rs 的 fire_hover_prewarm_if_ready、request_menu、get_cached_live_context_menu_items_for_selection、publish_options、apply_options 负责预热、查询、缓存与独立开关，U/file_menu.rs 负责显示 | P1 参照 [Windows 上下文菜单处理程序](https://learn.microsoft.com/en-us/windows/win32/shell/context-menu-handlers)。冷请求等待预算 90 毫秒，到期一次展示，迟到仅填缓存。不能保证首次所有动态命令立即出现。验证同名不同来源、无稳定动词的 COM 项、多选、空白处和级联菜单，分别统计首次完整率与热命中耗时 |
| 拖放与剪贴板 | F/main.rs 的 should_trigger_external_ole_drag 与 E/interop.rs 的 start_drag 实现 OLE 拖出。主窗口 DragAcceptFiles 和 WM_DROPFILES 接收路径列表。E/interop.rs 另有 transfer_items、clipboard_items | P1 未见主窗口注册同级 RegisterDragDrop 目标。需双向验证资源管理器、邮件虚拟附件、压缩包和无路径 IDataObject 以及移动回执 |
| 网络与系统工具 | F/main.rs 的地址输入和 send_navigate 传路径。F/transfer_sources.rs 的 TransferSources::validate 限制根目录操作。F/engine_worker.rs 的 OpenSystemTool 经 rundll32.exe 调系统映射、断开、添加网络位置，经 control.exe 打开文件夹选项 | P1 对照[网络共享与映射](https://support.microsoft.com/en-gb/windows/experience/connectivity-networking/file-sharing-over-a-network-in-windows)。真实 UNC、凭据交互、离线重连、取消和写入失败需远端复查。网络工具仍使用系统窗口 |
| 手机与便携设备 | F/engine_worker.rs 的 is_shell_or_mtp_dest、check_transfer、copy_local_to_shell_sink 通过 BHID_Storage 和 IStorage 写入。sanitize_mtp_filename 处理文件名 | P1 仅支持普通单文件复制到适配的设备目标，目录和移动明确拒绝。需验证列举、双向复制、重名、拔线、空间耗尽和取消后的设备端结果 |
| 云文件 | E/interop.rs 的 cloud_state 使用 CfGetPlaceholderStateFromAttributeTag。F/index_daemon.rs 的 compute_dir_size_iterative 对部分离线项避开读取 | P1 对照 [OneDrive 按需文件](https://support.microsoft.com/en-us/onedrive/save-disk-space-with-onedrive-files-on-demand-for-windows)。主界面尚未确认完整状态、固定脱机、释放空间、召回进度和失败重试。提供商扩展菜单须单独验证 |
| 压缩包 | E/archive.rs 的 zip_create 和 zip_extract 处理 ZIP。F/engine_worker.rs 的 list_archive_virtual_dir 与 extract_archive_member_to_cache 可借助 7-Zip、WinRAR、UnRAR 或系统 tar.exe 浏览和抽取成员 | P1 对照[Windows 11 24H2 压缩格式说明](https://support.microsoft.com/en-us/windows/experience/storage-filemanagement/zip-and-unzip-files)。7z、RAR 可用性取决于程序与格式，不能据列表解析测试推定完整创建、更新及解压能力。需在无第三方软件的客机验证 |
| 静态预览 | F/engine_worker.rs 的 PreviewFile 连接 E/preview.rs 的 preview 和 preview_unavailable_hint。E/preview_images.rs 的 wic、embedded_images 与 E/preview_office.rs 的 preview、summary_preview 处理解码、内嵌图和静态文档。PDF 依赖部署的 PDFium | P1 对照 [Windows 预览处理程序](https://learn.microsoft.com/en-us/windows/win32/shell/preview-handlers)。格式、体积及系统解码器均有限制。Office 封面或文本不保证原排版，RAW 内嵌图不保证原始精度。F/registered_preview.rs 仅接入可通过标准系统代理和只读流工作的 IPreviewHandler，支持的本地文档可取静态帧。实际 Office、XPS 和第三方处理器兼容性待验，不能保证预览任意内容。媒体信息不能算完整播放 |
| 打开方式与关联 | F/engine_worker.rs 的 OpenDefault、OpenWithChoice、OpenDefaultAppsSettings 分派到系统关联及默认应用设置 | P2 建议给需离开 Luma 的操作统一标明“在系统中打开”，保留错误提示并在返回后刷新 |

## 建议使用同一批样本复测

- 在授权隔离环境记录系统版本、显示缩放、卷类型、提供商与安装扩展。原生资源管理器和 Luma 分别使用克隆样本，避免互相污染结果。
- 用普通、图片和音乐目录记录原生可见名称与规范键，分别列出相同项、Luma 专有项、无规范键项及不可用项。搜索、调整基本列和附加列顺序、取消、应用、重启，核对每行与表头和分隔线。复选框按同一 DPI 同一场景测量选中前后外框。
- 操作样本包含同名文件和嵌套目录、硬链接、带数据流文件、系统回收站条目和跨卷移动。区分完成、跳过、取消和失败，逐项比对文件数量、内容、权限、时间、收据和恢复路径。
- UNC 需远端读回，MTP 需设备端复查，云文件需同步状态与服务端复查，OLE 需对方应用实际接收。没有这些环境时保留待验收。
