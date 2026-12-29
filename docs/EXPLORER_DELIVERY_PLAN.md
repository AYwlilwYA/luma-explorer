# Luma 文件管理器开发计划

## 用户现在还做不到什么

以 Windows 10 文件资源管理器的日常操作为基准，分别记录版本、系统服务和第三方程序的差异。新增能力要能减少操作、提高成功率或解决实际问题。核对时记录从入口到结果需要几次点击、能否直接找到命令、失败后能否恢复。

右键菜单一次展开。普通右键直接列出适用命令，Shift 右键在同一菜单增加扩展命令。保留 7-Zip 等扩展自己的分组。禁止用“显示更多选项”重开菜单或按固定条数分页。仅在可用高度不足时滚动。验收需实际执行第 25、49 项并核对目标。

| 场景 | 缺少的操作或入口 | 已有基础与差距 |
|---|---|---|
| 找回常用文件 | 自选启动到主页或此电脑，主页最近、收藏与推荐，图库集合，库的多位置聚合 | 快速访问、重启后多窗口与标签恢复、导航树跟随仍需补齐 |
| 键盘与导航 | 新窗口、新建目录、按编号切换标签、前后标签、F6 焦点循环、F11、地址栏历史及补全 | 已有新标签和标签菜单，按钮与快捷键的落点要统一 |
| 文件夹选项 | 常规、查看、搜索三页，单击打开、隐私开关、应用到同类文件夹及重置 | 已有部分显示开关。每目录列宽、顺序、分组和模板需覆盖所有视图 |
| 看文件 | 独立详细信息窗格、共同属性批量编辑、缩略图选项 | 磁贴和内容视图信息不足。PDF、Office、RAW、HEIC 须按处理程序区分原版式与降级展示 |
| 搜索 | 查询历史、AQS 属性条件、布尔组合、范围、正文匹配和索引范围管理 | 文件名索引不能证明正文可搜。补结果翻页、权限提示、硬链接别名和更新验证 |
| 批量整理 | Ctrl+Y 重做、粘贴快捷方式、右拖选动作、Alt 拖建快捷方式、从邮件拖入虚拟附件 | 已支持可替换文件比较、任务内同类冲突选择、本地复制源被占用和暂存写入失败时重试。提供按选中项目分页的最近任务结果。缺发布后恢复、合并目录内逐文件清单和一致的撤销边界 |
| 回收站与恢复 | 每卷回收策略入口、失败逐项定位、安全重试 | 已有本地还原和清空，需测原生删除样本、原位置冲突、移动盘重接和异常中断 |
| 此电脑与驱动器 | 属性中的工具、硬件、共享、安全与配额，弹出、检查、优化、格式化和 BitLocker 管理入口 | 已有驱动器网格和容量摘要。状态栏有弹出操作，仍需文件窗口内入口与占用提示 |
| 右键与关联 | 按对象类型补命令、拖到打印机，明确关联程序缺失时的行为 | 分别验证空白、目录、驱动器、多选、虚拟项。图片打印已测单图和三图预览，关联差异另验 |
| 压缩与映像 | 创建 7z、TAR 等，补齐归档成员拖出、虚拟盘管理入口 | ZIP 已有基础，RAR 和 7z 依赖外部工具的路径需标明。ISO 挂载须先实测 |
| 共享与设备 | 系统分享、就近共享、共享状态、手机设备浏览、云文件离线保留与释放空间 | 共享权限、UNC 写入、MTP 批量传输、云同步状态要用真实对端验证 |
| 触摸与无障碍 | 读屏角色、名称与状态、文本缩放、键盘遍历 | 长按、滚动、拖动、高对比和混合 DPI 要按同一套交互逐页回归 |

## 口径与边界

原始矩阵以 `55dc434` 为基线。对比至 `ba69d92`，`apps/luma-files` 和 `crates/file-engine` 无文件差异。239 条静态对照含完整 27、部分 105、缺失 75、待核实 24、外调 8。原审查另列 43 条实现和文档问题。此处只核对分组、关键路径和现有客机证据，未逐项实机验收。

- 每一行代表一个可检查的操作或入口。16.2 和 18.4 共用 Alt 拖动逻辑，17.2 和 18.6 共用详细信息窗格，9.24 和 18.29 共用永久删除确认，1.9 和 18.33 共用 Win+E 验收。按用户操作保留不同入口，开发只做一份。
- 将 15.6 加密归档和 15.7 分卷归档另列增强。根据[微软的压缩格式说明](https://support.microsoft.com/en-us/windows/experience/storage-filemanagement/zip-and-unzip-files)，Windows 11 24H2 支持 ZIP、RAR、7z、TAR，加密归档需要其他软件。读取与创建分开测试。
- 共享、磁盘加密、设备驱动和文件类型命令须记录系统版本、提供程序和权限。可调用系统对话框，必须验证退出、返回和错误提示，特别是在没有常驻 explorer.exe 的会话中。不得靠偷偷拉起 Explorer 恢复功能。
- 日常快捷键以[微软 Windows 快捷键说明](https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows)和实际目标版本交叉核对。已在其他位置实现的动作先复用。
- 本地明细见 `.local/explorer-delivery.csv`，原始依据见 `.local/explorer-feature-matrix.md`。CSV 的“缺口与验收”保留旧版复现方式，修复后按下方预期结果判断。编号只用于回查。设备、组件或版本不具备时明确挂起。

## 建议的交付顺序

批次内的数字是对照行数，包含回归和核实工作。第一阶段先执行 [E1 动态右键菜单任务书](EXPLORER_DYNAMIC_MENU_TASK.md)，再接入 A1 和 B1 的独立提交。E1 属于 E 批次的提前交付部分，右键拖放与虚拟附件仍按原批次执行。A2、A3 分开开发与验收，不等待大型页面改版。

| 批次 | 行数 | 可交付结果与验收条件 |
|---|---:|---|
| A1 永久删除与回收站 | 7 | 先统一永久删除确认。再补回收站策略入口、原生删除样本还原、部分失败清单。普通删除继续进回收站，不可回收时不得无提示改为永久删除 |
| B1 日用快捷键 | 14 | 先交付 Ctrl+Shift+N、Ctrl+N、Ctrl+Tab、Ctrl+Shift+Tab、Ctrl+1…9。再补 F6、F11、展开树、列宽适配。编辑、输入法组合和模态窗口内不抢键 |
| A2 跨卷恢复 | 5 | 在复制前持久记录来源与目标身份，记录临时项和阶段。复制、提交、源处理、还原、清理五处中断后可识别状态并安全重试。卷变化或身份不符时禁止自动清理 |
| A3 替换保真 | 4 | 在临时副本核对权限、所有者、数据流、压缩、稀疏与加密。目标文件系统不支持或权限不足时提示并保留原件。分开验证复制和替换的继承规则 |
| A4 批量操作 | 13 | 基于 A2、A3 补冲突对比、按类统一应用、逐项结果与可逆操作重做。取消后统计与磁盘一致，新操作使旧重做失效 |
| B2 浏览和选项 | 66 | 先做三页文件夹选项和目录视图记忆，再做主页与快速访问、地址栏建议、库和图库。主页隐私关闭后不再展示历史，模板重置不影响其他类别 |
| C 搜索 | 9 | 先验证索引覆盖和权限，再做属性筛选、正文与历史。对固定样本集核对命中数量、别名、改名、删除、取消及无权访问 |
| D 此电脑与属性 | 30 | 先补驱动器菜单、属性、弹出和详细信息编辑，再接管理工具。只在临时虚拟盘验证有破坏性的命令，系统盘和占用卷必须受保护 |
| E 右键和拖放 | 35 | 校验命令适用范围、动态扩展、右拖、快捷方式、虚拟附件和文件类型动作。冷暖启动分开测首帧与可执行时间，菜单不得漂移或执行到旧选区 |
| F 详情、预览和归档 | 22 | 独立详情窗格与预览切换，验证版式、编解码器缺失和失效隔离。再补归档创建、目录浏览、拖出与挂载。解压路径不可逃出目标 |
| G 网络、云与便携设备 | 26 | 依赖 A2、E 的逐项结果与传输机制。先测 UNC 和共享，再测云占位、离线保留和手机。断网、拔线后能定位未完成项，浏览不触发整盘下载 |
| H 触摸和无障碍 | 6 | 从首批进入每次验收，最后集中复核长按、焦点、读屏、文本缩放、高对比和跨屏 DPI |
| 增补 | 2 | 加密及分卷归档按实际需求独立排期 |

## 第一轮可以直接开工的任务

### A1.1 永久删除确认

1. 从 `apps/luma-files/src/main.rs` 的 `dispatch_delete_selected` 入手。键盘、工具栏、右键均进入同一请求。先判定实际动作，再决定是否触发动画和发送命令。
2. 将待处理项快照与来源窗口、标签、路径和对象身份关联。提示展示数量、代表项及不可恢复后果。复用 `crates/luma-ui/src/dialog.rs` 的 `LumaDialog::open_guarded`，默认焦点取消。对话框关闭、Esc 或目标变化都不得发送删除命令。
3. 确认后只发送一次 `WorkerCmd::DeletePermanent`，在执行前复核身份。失败项目留在列表并明确原因。核对清空回收站走的 `SHEmptyRecycleBinW` 自带确认，避免重复弹框。
4. 在客机测试普通删除、Shift+Delete、回收站内 Delete、单选、多选、取消、连续按键、同名换物、占用和只读。检查实际文件及任务次数，不能只看动画。

### B1.1 快捷键

1. 将键盘命令复用到现有新建目录、窗口和标签激活动作。先处理弹窗、重命名、地址栏、搜索框和输入法，再让文件区接收快捷键。
2. 从实体目录新建窗口应保留当前位置。新建文件夹自动进入编辑，同名不覆盖。标签前后切换支持首尾循环，数字切换不得改变其他标签的选择与滚动位置。
3. 在单标签、多标签、双栏、此电脑、回收站和只读目录分别验证。写操作不可用时给出反馈，禁止落到上一个实体目录。

## 交付与回退

每个提交保留可单独回退的 Git 节点。新增控件与状态先进入 `crates/luma-ui` 和 UI Studio，再由应用绑定业务。统一命中区、鼠标打光、点击反馈、可打断动画与减少动效。后台操作记录结果、阶段、耗时及错误码，避免记录文件内容或凭据。

常规构建用 `cargo test --locked --release --no-run -p luma-files -p key-shell-file-engine -p luma-ui`。按项目固定验收流程在专用客机执行，保留前后截图、测试日志和恢复证据。完全接管、混合模式分别验收。跨卷要求两个独立测试卷，盘符映射不能代替。无真实外设时只报告软件侧证据。主机换版另行执行。

## 2026-12-26 日用回归批次

关键词　重做、文件夹、键盘、地址补全、正文搜索、磁盘、归档、减少动画

以下为原 239 行矩阵的增量。旧版的 75 个缺失入口不能直接当成当前剩余量。命令、入口、实际执行、后台程序是否依赖 Explorer 分开验收。

| 编号 | 可以使用的操作 | 暂未覆盖 |
|---|---|---|
| 9.21 | 在同一窗口对可逆的重命名、同卷移动执行 Ctrl+Z、Ctrl+Y。更多菜单显示重做。占位同名或原件被调换时拒绝重放 | 复制、删除、跨卷还原、跨窗口、重启后的重做 |
| 9.26 | 回收站空白处右键打开系统回收站属性，查看每卷容量与删除确认选项 | 纯壳登录与策略写回未验 |
| 1.1–1.5、3.3 | 新建、关闭与恢复标签，双栏复制。地址栏用上下键回看历史，输入路径前缀按 Tab 或 Shift+Tab 轮换候选 | 鼠标历史下拉、跨窗口拖动与长期历史 |
| 18.12–18.16、18.18、18.21、18.25、18.26 | Ctrl+N、Ctrl+数字、Ctrl+小键盘加、Ctrl+Shift+E、Ctrl+Shift+N、Ctrl+Shift+Tab、Ctrl+Tab、F6、F11。新目录成功落地后才进入改名 | F11 复用最大化与还原。混合 DPI、触摸与 IME 还需实测 |
| 8.1–8.9 | F3 或 Ctrl+E 搜索。输入 ext:txt content:winter 后回车。范围前缀 scope:here。组合例 (ext:pdf OR ext:md) NOT name:temp。Ctrl+Enter 加载更多。上下键回看本窗口已提交的查询。Ctrl+Shift+Delete 清除本窗口历史。单个结果可打开所在文件夹 | 高级条件后台遍历，正文限本地 UTF-8 或带 BOM 的 UTF-16 文本且不超过 2 MiB。未覆盖完整 AQS、IFilter、文档正文索引和云检索 |
| 7.1、7.7、12.3–12.8、12.11、12.15 | 更多菜单提供系统文件夹选项和索引选项。此电脑空白处打开磁盘管理、同步中心。单个驱动器可打开系统属性、优化、BitLocker 管理 | 外调系统。实测属性页显示工具、硬件、共享、安全和配额，未实测更改。不同系统版本和权限可用性不一 |
| 15.4、15.5 | 普通目录右键“压缩为”，原 ZIP、系统 TAR、7z 快速/标准/极限。独立暂存、取消检查、同名编号和无覆盖发布 | 7z 要求标准目录安装 7-Zip，TAR 依赖系统 tar。不同父目录、重解析点、加密与分卷不在本批范围 |

### 复验

1. 按固定客机流程，使用独立配置和合成文件。主机仅运行 cargo build --release --offline -p luma-files 和 cargo test --release --offline --no-run -p luma-files -p key-shell-file-engine --lib --bins。
2. 在两个文本文件中只向其一写入 winter。按 Ctrl+F 搜 ext:txt content:winter，回车核对仅一条。按 Ctrl+L 输入现有目录前缀，Tab、回车后应恢复完整目录。切标签和窗口，检查旧搜索不会覆盖当前页。
3. Ctrl+Shift+N，应有可编辑的真实新目录。将普通文件重命名，撤销、重做。另建同名文件重试，目标内容不得变化。
4. 关闭动画的环境中再次右击相同文件，核对无需额外点击即可出现菜单，悬停“压缩为”并选择 7z。对中文目录、空格、连字符开头的文件和同名目标执行归档再解开核对内容。
5. 回收站及此电脑仅打开属性并取消。不要在主机做操作验收。多版本同时运行时曾见 Windows 错误框，单版本基线未复现，原因未定。跨卷专用测试另用隔离的第二块 NTFS 卷。

仍开放的工作包括 A 类恢复与权限保真、主页图库及库、完整文件夹模板、文档和媒体预览、真实云盘手机共享、触摸及无障碍。该批不构成全矩阵通过。

## 2026-12-26 工作区和查看选项增量

基于 f1f1819，沿用原矩阵编号。保留历史评级，按可操作范围验收。

| 编号 | 当前可用范围 | 仍需补齐或验证 |
|---|---|---|
| 1.7 | 更多菜单切换默认、此电脑、主页。无参数启动使用设置，显式路径优先 | 纯壳下从外部调用的组合场景 |
| 2.1、7.2 | 主页平铺已知位置、从系统最近记录读取最多 24 个快捷方式。选项可隐藏最近项目 | 收藏、推荐来源、单击打开、企业隐私策略联动 |
| 2.2 | 图库递归读取本机图片库，排除隐藏、系统、重解析点和离线项，按修改时间降序。先回传 48 张，最多显示 8192 张 | 时间轴、完整翻页、集合筛选、手机和云端来源。仅在刷新或进入时枚举 |
| 2.5 | 库列出文档、音乐、图片、视频库实际本地位置，默认目录回退 | 自定义库、增删成员、更改保存位置和跨库搜索 |
| 7.3 | 常规选项将当前视图设为同模板默认，可重置。保留其他目录已显式保存的选择 | 跨已打开窗口同步、列宽与分组模板 |
| 7.5 | 仅显示图标开关，关闭网格媒体缩略图 | 缩略图角标、文件夹提示 |
| 17.2、18.6 | Alt+Shift+P 切换独立详情，Alt+P 切换预览。详情展示已加载属性，不递归读盘。多选标明未统计项 | 共享协作数据、元数据编辑与超长路径展开 |

组件由 crates/luma-ui/src/file_inspector.rs、side_nav.rs、widgets.rs 提供。apps/luma-files/src/renderer.rs 绑定右栏、侧栏和常规选项，apps/luma-ui-studio/src/main.rs 有检查器示例。数据读取放在 workspace.rs 的后台队列，日志目标 luma_files::workspace 仅记录页面和数量。

回归用固定 Win10 客机。在两份文本中切换详情、多选、空格预览。另建普通同类目录，切大图标后应用，进入第二个目录再重置。图片目录及子目录放不同纯色 PNG 和一个文本。核对两张缩略图后切仅图标并重启。主页取消最近访问后不应再显示测试文件。切换页面时检查旧结果不会覆盖当前页。

## 2026-12-26 第一阶段 · 跨卷复制中断

9.8、9.16、9.20 增量，提交 3830fd1。新建跨卷暂存目录后、复制子项前保存根目录身份。完成时核对同一对象，只有完整副本才可用于发布和撤销。重开“更多 → 跨卷移动备份管理”，中断项选择“核对原件”。核对通过后才可单独确认清理暂存。核对失败保留两侧原状。操作复用已有 luma-ui 按钮及确认状态，位于 renderer.rs 的跨卷备份页。

- 用例覆盖写入部分内容后取消、释放操作锁再打开日志、核算暂存容量、错误状态拒绝清理、确认后清理且原件仍在、原件失踪、暂存目录同名替换。
- 另用客机独立 NTFS 卷验证移动、回滚后重开、冲突、取消与清理。以上不代表真实断电、卷被拔出或跨文件系统的全覆盖。
- 旧记录缺身份时不推断来源。创建根与登记身份之间仍有极短空档。单文件复制中断和逐文件续传不在本次目录保护范围。根目录身份不能证明每个子项都未经修改，清理前仍需用户核对。
- Shell 助手在读取、写入和等待连接超时后等待取消完成才释放资源。日志目标 luma_files::shell_helper，只记阶段及状态。该改动不证明历史系统错误框已定位。

## 2026-12-26 第一阶段 · 复制替换与存储格式

矩阵 9.5、9.7、9.10、9.12 增量。适用范围为 Luma Files 的本地单文件复制及经此路径的文件夹合并。目标保留现有所有者、组、DACL 和目标独有的命名流。同名流以源为准。确认前记录源和目标的卷号、文件编号、长度和最后写入时间。复制前核对已打开的源句柄，从目标数据流核对到旧件改名持有同一目标句柄。

- 源或被覆盖的目标有 NTFS 压缩或稀疏属性时，在新暂存件上应用并回读。两种格式冲突或目标无法保留时停止，允许重新选择保留两者。新文件只向空暂存件写入。稀疏源按已分配范围分批读取，复制末尾显式设置逻辑长度。
- 复验时在冲突框出现后更换相同长度的源，选择替换应保留旧目标。压缩目标带独有数据流，覆盖后应同时保留压缩和该流。稀疏样本核对内容、尾部长度、实际分配大小及超过 64 个分配区间的分页。
- 不声称复制了所有安全属性。审计策略、EFS、目录级压缩继承、特殊文件系统、移动替换和其他复制路径须独立验证。文件身份和写入时间检查也不能替代内容快照。

### 2026-12-26 · P0 批量冲突与复制中断

- 复制和移动只在本任务内复用用户勾选的决定。可安全替换的同名文件和可合并的文件夹分别询问。无安全替换条件时继续逐项询问。取消、备份恢复、备份清理及文件占用均不参与批量决定。每个项目仍先判定资格，再核对各自的替换条件。
- 库组件位于 \`crates/luma-ui/src/dialog.rs\` 的 \`LumaDialog::enable_batch_choice\` 和 \`open_retry\`。文件管理器由 \`main.rs::show_next_conflict\` 绑定，UI Studio 的 \`OpenConflictDialog\` 提供比较示例。选择框支持鼠标、方向键、Tab 与空格。调试沿用 \`luma_files::conflict\`，记录选择和复用类型。
- 本地复制在打开源文件发生共享或锁定冲突时允许重试、跳过、取消。等待期间保留身份句柄，重试只读取同一文件对象的当前内容。已复制的兄弟项不回放。等待选择期间不再报告设备停顿或继续计算剩余时间，平均速度按采样扣除等待和暂停时间。
- 复验步骤：两个同名目录各放两个同名文本，目标内容不同。勾选批量合并，再勾选批量备份替换。核对四个新文件及四份原文。另起任务确认勾选重置，Esc 取消后核对数量和内容。再复制三个文件，独占第二个，确认进度停在 1/3。释放后重试，应仅有三份正确内容。替换被占用路径的样本应拒绝重试。
- 边界：未覆盖写入中途磁盘满、断网、移动发布失败的重试，也未新增整批事务撤销。已完成项目沿用原有备份和操作记录。等待时若源文件仍为同一对象但内容已更新，普通复制读取更新后的内容，覆盖替换仍执行原有时间、长度和身份校验。

### 2026-12-26 · P0 本地文件暂存失败重试

- 本地复制（含目录内文件）在创建暂存件、写入数据流、刷新或写入稀疏区间失败时区分目标盘空间不足、写保护、共享冲突与拒绝访问。复用 \`crates/luma-ui/src/dialog.rs\` 的 \`LumaDialog::open_retry\`，在 \`apps/luma-files/src/main.rs::show_next_conflict\` 显示失败文件、目标盘与处理建议。失败选择只影响此项。
- 只在发布前允许重试。暂存件已创建时先按句柄清理，关闭后检查路径消失，回退尚未提交的进度。持有源文件和目标目录句柄，重试前核对目录身份，重绕源文件并复用替换校验。校验、提交、清理失败和设备掉线不自动重放。调试日志 \`luma_files::conflict\` 的 \`stage_write_failed\` 带阶段及系统错误码。
- 复验时使用专用临时 NTFS 卷，留约 6 MiB，复制一小一大一小三个文件，中间文件 10 MiB。确认写满时只存在第一份，释放空间后重试，核对三份哈希和隐藏暂存件。覆盖场景分别检查跳过、取消、重试期间修改目标、成功重试后的旧版备份。
- 不涵盖移动、Shell 设备、网络连接恢复、整批事务重放及目录创建失败。源和目标均为本地盘且能锁定目标目录时才提供此重试。

### 2026-12-26 · P0 复制与移动的逐项结果

- 入口为文件管理器的“更多 → 最近复制与移动…”和 Ctrl+Shift+J。按完成顺序保留本窗口最近八批，关闭窗口释放记录。打开面板时固定当前顺序，新任务完成不打乱正在看的页。前后翻页可以跨任务，复制明细只复制当前批次全部源路径、目标目录、状态与异常原因。多页可用滚轮、左右键或 PageUp / PageDown，Ctrl+C 复制，Esc 关闭。冲突询问优先。
- 行按最初选中的条目统计。合并成功但存在跳过项的目录显示部分完成和内部跳过数。当前失败或取消的项目与其后未开始的项目分开，不能由失败状态推断目录内没有落盘内容。目标栏记录任务目标目录，保留两者产生的新名称不在源清单中。
- \`crates/luma-ui/src/dialog.rs\` 的 \`LumaDialog::open_report\` 负责布局、绘制、按钮与键盘，\`apps/luma-files/src/transfer_report.rs\` 保存业务状态、分页、生成明细。引擎仅在任务结束时投递一次，调试目标 \`luma_files::results\` 仅记录任务号与计数。
- 回归样本：复制九个文件，第二个跳过、第三个取消。预期一个成功、一个跳过、一个中止、六个未开始，复制的文本包含第九项。再做同名目录合并，跳过其中一个同名文件，核对非冲突项和旧版内容。前后翻页核对两批记录。
- 边界：覆盖走本地传输协调器的复制和移动。删除、解压、虚拟附件等独立管线、跨窗口和重启后历史、合并目录下逐个子文件重试仍待补齐。

## 日用前三项 · 2026-12-26

### 快速访问和收藏

- 对一个本地目录右键选“固定到快速访问”，或在所在目录按 Ctrl+Shift+D 切换固定。文件右键选“添加到收藏”。从侧栏单击文件走默认应用，单击目录导航。按住固定项拖动重排，右键也可移到顶部、取消固定或取消收藏。
- 当前窗口反复访问的位置按频次展示，最多四个。连续刷新不增加次数，已固定和主动移除的项目不重复推荐。关闭最近项目时清掉窗口内频次。只把显式固定项、顺序与隐藏选择写入用户的 folder-views.json。

### 目录视图

- 选择两个普通目录，分别调整列、拖动表头、改变排序与分组。返回、切页和重开窗口核对布局。优先使用该目录单独保存的值，随后是同类模板、内置类型和用户默认值。应用到同类保留其他目录的显式覆盖。重置模板会移除当前目录覆盖和同类自定义默认值。
- 下载默认按修改时间倒序分组，图片、音乐、视频、文档模板有对应的扩展列。已有自定义列优先。双窗格公用活动侧的列和排序控件，切换活动侧时恢复该侧配置。已打开的独立窗口不会实时同步其他窗口的改动。

### 批量改名与路径输入

- 多选本地项目按 F2，输入基础名，预览首尾编号。文件保留最后一个扩展名，目录不拆分名称。在实际执行前检查所有目标，已存在则不覆盖。执行时逐个复核身份，途中失败就停止并提示完成数。撤销按单个成功项目进行，整批不承诺原子回滚。
- Ctrl+L 输入路径，选择建议或直接回车提交原文。候选最多 256 条，方向键、滚轮、滚动条和点击均可使用。地址栏右侧下拉查看当前窗格历史，点地址段间的箭头切换同级目录。异步结果按标签、窗格、路径和输入会话核对。
- 实现入口为 apps/luma-files/src 下的 daily.rs、navigation.rs、menu_model.rs、main.rs、state.rs、renderer.rs、config.rs 和 engine_worker.rs。交互复用 crates/luma-ui/src 的 side_nav.rs、widgets.rs、scrollbar.rs 和 dialog.rs 中的 SideNavRow、浮层与按钮、ScrollBar 和 LumaDialog。调试目标为 luma_files::daily 和 luma_files::navigation。

## 2026-12-26 日用功能增量

基线为 a1dce24。本表按操作结果记录，不能将编译成功、模拟输入或仅显示菜单当作设备验收。快速访问、独立布局、F2 和地址栏沿用上一批。

| 入口 | 本轮可用范围 | 限制与复核 |
|---|---|---|
| 标签拖出与合并 | handoff.rs 按窗格传递历史、选中路径、锚点、滚动和查询。分离经标准输入传递 | 8 MiB 上限。单测覆盖快照与已删除项，跨窗口拖动及多页搜索恢复还需界面复测 |
| Ctrl+F | 历史与条件建议，按创建、修改、类型、大小、属性及正文搜索。支持中英文别名、布尔组合及部分 System.* 属性 | 显式正文搜索读取本地 PDF 文本层、较新 Office 和 ODF，输入最多 32 MiB，PDF 最多 512 页。没有 OCR、旧二进制 Office 全文或完整 Windows AQS。按需扫描，非持久全文索引 |
| Ctrl+Z 和 Ctrl+Y | 当前会话新建、独立复制、移到回收站的逆操作和重做。对象变化时拒绝覆盖，目录额外核对内容 | 以单个项目为单位。合并或替换不走普通复制撤销。保留替换备份和中断恢复，重开窗口不装载上次撤销栈 |
| Alt+Enter | 多选摘要可打开系统批量属性页 | 可写字段由格式和 Windows 属性处理器决定，缺少独立批量元数据编辑器 |
| 大图标、预览窗格 | 目录及更多文档请求 Shell 缩略图。媒体按钮按需播放及停止，切换选中项停止，不能解码时保留打开方式 | 只验无声 WAV 的按钮状态。视频画面、真实音频、Office 原版式、第三方缩略图和预览处理器需要目标环境 |
| ZIP | 可复制或拖入、显式确认同名文件写回和移除，保留原件备份。解压到当前位置或另一窗格复用复制冲突处理 | 暂存解压上限 512 MiB。未做外部编辑器自动回写。拒绝加密、链接及目录重名覆盖。ZIP64 成员长度读附加字段，不能用占位值充当文件大小 |
| 主页和图库 | 固定顺序、隐藏或恢复最近记录。文件夹菜单增减图库来源，图库更多菜单按修改月份浏览并分页 | 每页 512 张。读取本地图片库及自选目录，跳过隐藏、脱机、重解析点。按修改日期，未取 EXIF 拍摄日。翻页重新扫描，超大图库仍需优化 |
| 详细信息和选项 | 创建日期、扩展名、属性列可点击排序。Ctrl 单击这些表头填入搜索字段。单击打开、悬停选择可切换 | 属性列以展示字符串与纯整数排序，复杂单位、区域日期没有完整类型比较。悬停和单击实际体验待确认 |
| 驱动器和映像 | 可移动盘提供系统格式化对话框和弹出，光驱可弹出。ISO、VHD、VHDX 只读挂载和卸载后回读 | 未执行格式化或更改挂载。外置固定盘识别与占用程序枚举未覆盖 |
| 网络和云 | 目录共享属性页，已有网络发现和映射入口。根据文件属性显示联机占位等状态，保留或释放请求交给系统同步提供程序 | 共享权限依赖系统页。未验证真实共享、具体云提供程序、同步错误与释放空间结果。系统分享仍依赖注册命令，未完成独立就近共享闭环 |
| 手机和相机 | 更多菜单进入便携设备，Shell 枚举、两窗格间复制、确认后请求系统删除。仅解析进程内登记的设备引用 | 客机只验无设备提示。真实设备识别、断连、读写、删除需独立测试机与样本。设备删除不承诺回收站 |
| 触摸和辅助功能 | 文件区同窗格双指缩放，空白处按住 330 ms 后拖动框选，保留长按菜单与惯性。UIA 窗口名含选中信息 | 触摸用状态机单测，缺真机。窗口级 UIA，未实现逐行控件树。主要文字按启动时系统设置放大，上限 135%，更高比例重排未完成 |

### 实现、证据与复现

- 应用入口在 apps/luma-files/src/main.rs、renderer.rs、engine_worker.rs。交互复用 crates/luma-ui/src 下的 touch.rs、details_header.rs、side_nav.rs、scrollbar.rs、dialog.rs 和 LumaCanvas 的按钮、菜单及文档操作。窗口辅助功能由 crates/platform-win32 提供。日志目标包括 luma_files::handoff、luma_files::workspace、luma_files::zip、luma_files::device、luma_files::portable、luma_files::media。
- 主机仅编译，固定 Win10 17763 客机后台运行。vm-out/zipfix/check34 下 file-engine 44、files 235、ui 247、studio 12，共 538 通过，0 失败。6 项忽略涉及独立测试卷、写满及 7-Zip 与 tar。测试目录须隔离 APPDATA、LOCALAPPDATA，并将 LUMA_OPS_LAB 指向客机临时目录。
- gui27 验证复制、撤销、重做和 ext:txt。gui34 与 gui35 使用同一 Release 构建。g34menu、g34jan、g34feb 显示 518 张样本中一月 4 张、二月 514 张，二月第二页 2 张。g34still、g34stop 验 WAV 启停，UIA 读到 LumaShell.Files。g34result 和 g34removed 验 ZIP 添加 3 字节、移除及源文件仍在。g35sort、g35sort2、g35sort3、g35filter 验扩展名升降序、F5 保序、Ctrl 单击生成筛选前缀。
- gui29 混用上一轮残留助手时曾见 Windows 错误弹窗，关闭弹窗后上一版本助手退出。干净快照 gui30 没有复现，脚本未取到退出码，该断言未通过。helper31 直接启动并保留句柄，75 秒空闲退出码为 0。原弹窗根因未定，保留为待查问题。

### 2026-12-26 文件管理器选项、主题和浮层

- 基线为 fc270d5。原来的“系统文件夹选项”和“系统索引选项”分别调用 Windows 的 folders 与 Microsoft.IndexingOptions。现在更多菜单前两项直达文件夹选项和 Luma 搜索索引，独立运行和外壳接管时走同一入口。文件夹选项管理 Luma 的打开、选择、隐藏项、扩展名、缩略图和目录模板等偏好，不改 Explorer 配置。
- 搜索索引页由 main.rs 在后台查询本机 Luma 索引守护进程的 Status，显示已登记和排队的卷。切入和手动刷新时读取，服务未响应时可请求启动并重试，体验模式沿用禁止启动守护进程的规则。递归文件夹大小开关与常规页面共享配置。索引仅涉及文件名和路径，未添加正文索引、强制重建或更改索引范围。日志目标为 luma_files::index 和 luma_files::popup。
- appearance.rs 读取与设置相同的 LumaShell/config.json 和 ThemeMode，处理 ReloadShellConfig、ReloadColors 和 WM_SETTINGCHANGE。renderer.rs 按 LumaPalette 绘制文件列表、导航、预览、底栏及弹窗，传输窗从同一调色板取色。
- 库内 suggestion_flyout.rs 组合 FlyoutContainer、SideNavRow 和 ScrollBar。daily.rs 跨帧保存状态，state.rs 推进时间，renderer.rs 绑定地址建议、路径段、历史、搜索建议和裁剪后的命中区。关闭保留可见行画面，撤销交互。UI Studio 侧栏示例可悬停预览。flyout.rs 的 draw_modal_transition 用于选项、属性、详细信息列选择器和跨卷备份管理。退出方向校验保护新开的面板。设置页标签复用 widgets.rs 的 draw_segmented_control 和 motion.rs 的 SlideIndicator。
- 后台 Win10 17763 验收。主机仅构建。guestlab/zipfix/anim39.ps1 将测试移入客机运行，vm-out/zipfix/anim39 中 file-engine 44、files 237、ui 249、studio 12，共 542 通过、0 失败，独立卷、写满及归档工具条件相关 6 项忽略。首次 anim36 发现旧菜单关闭误清模态窗，修复后原用例与新增的四类面板退出测试通过。
- guestlab/zipfix/gui39.ps1 仅在客机进程环境隔离 APPDATA 和 LOCALAPPDATA，设置 LUMA_VM_MOTION=full。Release SHA256 为 110D8C0210AEA0F5B2D2515D2F8A88A1940A5D3D083B7548DEFD0C9DE4ADC545。证据在 vm-out/zipfix/gui39.log 与 g39*.png。切换 Light、Dark、Light 后文件区同点红通道为 239、46、239，底栏为 231、51、231。g39open、close、panel、exit、propclose 和 address 为连续帧。g39index 读到 C 盘同步变更中。g38reverse 曾复现 Esc 后立即 Ctrl+F 只聚焦，修改建议缓存后 g39reverse 与 g39click 均显示建议，g39narrowsearch 和 g39addressfull 覆盖 762×538 窗口。
- 此轮未实测多屏混合 DPI、服务离线重启、传输窗、列选择及跨卷管理窗口的逐帧视觉和 UI Studio 交互演示。真实设置应用写盘链路未操作，使用客机隔离配置和相同的重载消息验证文件管理器端。

### 2026-12-26 文件夹选项与更多菜单

- 参照 [Microsoft 文件资源管理器说明](https://support.microsoft.com/en-us/windows/experience/fileexplorer/file-explorer-in-windows) 中的启动位置、最近记录和查看偏好，Luma 提供常规、查看、搜索索引、右键菜单四页。立即写入 Luma 配置，启动位置下次打开时生效。查看页区分当前目录的布局记录、同类模板与常规视图。模板保留其他目录单独设置。
- crates/luma-ui/src/menu.rs 的 EmbeddedMenu::bind_toolbar_right 由 apps/luma-files/src/renderer.rs 调用，展开原点为右上，随窗口可用高度调整。其他右键菜单保留原来的定位。preference_group.rs 的 PreferenceGroup 使用 HoverDeck、图形视图样例、开关和按钮，复用库内 ScrollBar、SlideIndicator 和分段选择器。UI Studio 在侧栏示例下展示分组与视图示例。state.rs 保存动效状态，main.rs 绑定操作、重载消息和 --folder-options。
- apps/luma-settings/src/win_app/navigation.rs 和 panels.rs 将同一操作接入个性化中的文件管理器首页、布局与窗格以及全局搜索。运行中优先通知已有窗口，模态操作中保留当前操作。新旧配套使用时应一并更新文件管理器和设置。
- 固定 Win10 客机 vm-out/zipfix/opt43 四套 544 通过、6 忽略，opt44 设置导航与入口筛选测试 10 通过，95 未选。早期新增分类页普通设置项造成导航可达性测试失败，改为分类链接和布局页操作后通过。gui42 客机磁盘写满导致脚本未启动，复位后用体验模式隔离索引。gui43 验证长短窗口菜单、常规、查看、滚动和复用窗口。gui44 验证搜索和分类页点击。gui45 两个目录窗口，同步隐藏扩展名。真实混合 DPI、所有模板逐项跨窗口、拖动滚动条及 Studio 示例未逐项实测。
- gui47 确认独立启动 --folder-options 后直接显示常规页。gui46 脚本在截图前发送 Esc，已剔除。文件管理器哈希 11B1712119456B8CF538DE8386DD4F59BEC87D2130016E602B7A2497B89CC3DA，设置哈希 95ED9D86844376FB73DEE1F40EE3A9C1A5ABAA45E41A9C94E25CA32759DDB4A4。

### 文件夹类别和弹层点击边界（6408b76 后续）

- 文件管理器状态栏的当前目录按钮直达查看页。复用 crates/luma-ui/src/preference_group.rs 的 Section、Choices 和通用 draw_button，绑定于 apps/luma-files/src/renderer.rs。类别按手动、目录名、文件构成和常规回退判定。范围计数仅覆盖当前窗口已打开的唯一目录，排除搜索和虚拟位置。应用改变全局类别视图与布局，保留其他目录的单独设置。重置类别与重置目录独立。
- apps/luma-files/src/main.rs 在浮层显示期间监听外部鼠标按下，按主菜单和子菜单的屏幕位置判断，沿用关闭动画。apps/shell-host/src/main.rs 从托盘面板发起图标回调时保留面板，应用激活不再视为外部点击。
- Win10 17763 客机证据位于 vm-out/zipfix。class48 四套单测 545 通过、6 忽略。gui48/49 验证状态栏入口、图片自动识别、手动文档和两级菜单。gui50 验证文件夹菜单点击非激活窗口收起。gui52 右键 Album 名称展开压缩子菜单，桌面左右键分别关闭整组，右键继续显示桌面菜单。tray48 的 NotifyIcon 分别收到左右键回调，截图 2、3 保留面板，4 外部点击收起。未使用主机第三方应用做验收。

### 2026-12-26 日用五批 · 第一、二批阶段记录

- 新窗口拆分与已有窗口合并共用后台派送，接收端按标签与窗格请求号确认。结构化搜索等分页或结束，原标签发生变化、交接超时或接收端不支持回执时保留原标签。限制为 8 MiB，超过上限给出提示。调试使用 luma_files::handoff。
- 复制新项目、回收删除按一次操作中有凭据的项目成组撤销与重做。先检查整批再逐项复核，部分失败保留重试。目录快照共享相对路径，取消一万项硬上限。链接仍拒绝递归，覆盖替换、合并目录和移动不纳入此批成组操作。历史仅当前窗口有效。
- 复用 luma-ui 的 media_transport，在文件管理器和 UI Studio 中显示，播放线程维护会话。桌面按滚轮累积翻页，设置支持反向和重新打开，控制中心同一会话按设备重定位焦点与输入，关闭丢弃草稿。
- 客机 Win10 17763，vm-out/five/run.log 和各 *_tests.log 共 753 通过、9 忽略、0 失败。guestlab/five/run.ps1 用 LUMA_OPS_LAB 隔离样本，包含 10002 项末项变化、两轮批量撤销重做和预检失败。guestlab/zipfix/five-tabs.ps1 以 Ctrl+T 创建标签并选择文件拖出，tabs/app.log 记录恢复一项与回执，3 项通过。five-media.ps1 分别默认和 -Video，WAV 10 项、AVI 12 项通过，证据在 media 与 media/video。仅验受控样本，未验全部编码和音质。
- 仍需交互复测跨窗口合并、双窗格分页、超时失败、真实触控板、真实 Wi-Fi 网卡切换、混合 DPI。后三批继续，主机未换版。

### 第三批 · 全文与图库
- 搜索索引页按目录加入、排除、移除，手动更新、重建、暂停、清空。仅在用户选定本地目录后保留提取文本，位置为当前用户 LocalAppData 下 LumaShell/fulltext-v1。数据库包含可读正文，非加密库。服务运行时每 15 分钟重新核对，离线可手动更新。只对本地普通文件读取，变更或未登记时仍按需提取。名称索引与正文范围分离。正文表达式仍需枚举搜索范围，短词使用子串匹配。文本上限 2 MiB，PDF、OOXML 与 ODF 为 32 MiB，PDF 最多 512 页且需要文字层。
- 图库会话按来源缓存，监视目录变化、刷新和过期，月份与页码直接切片。有限读取 JPEG/TIFF 的 EXIF 拍摄日期，缺失时回落到修改时间。目录更新会再枚举，未变图片复用已读日期。未验超大图库和相机厂商私有格式。
- Win10 固定客机脚本 guestlab/third/run.ps1 及 guestlab/zipfix/third-ui.ps1。证据 vm-out/third，目录生命周期、521 项分页与变更，以及 60 文件正文搜索。测试隔离模式不启用卷服务，服务在线长期维护需另验。

### 第四批 · ZIP 元数据与第三批回归
- 修改 ZIP 前枚举具名备用流，逐个复制到同目录暂存文件，刷新、回读比对并再次确认流目录。任何失败保留原件。客机 zip_roundtrip 在加入、替换、移除成员后检查 Zone.Identifier 和自定义二进制流，旧身份拒绝替换。
- 2026-12-26 固定 Win10 客机 vm-out/third/run.log 对应文件管理器 245、UI 264 常规通过，文件管理器 6 项忽略中另跑正文与图库 2 项通过，余 4 项未跑。ui/report.log 客机 20:06 的执行对应 60 项建立、增量 0 项、重建 60 项、搜索核对 60 命中 1 项。确认清空与取消分居左右，确认截图见 ui/confirm.png。首轮脚本选目录后未按确定、第二轮日志未剥离颜色码，均修复重跑。外部编辑器保存后的写回提示尚未完成。

### 第四批 · ZIP 外部编辑
- 打开 ZIP 成员以独立副本交给关联程序，预览仍用临时缓存。回到窗口或重新启动后后台检查，更多菜单提供手动检查与副本位置。复用 luma-ui/dialog.rs 的 open_guarded，由 main.rs 的 ZipPending 调用，默认取消。按同一版本抑制重复提醒，确认前复查并锁住副本，原包变更拒绝覆盖。副本在当前用户本地 LumaShell/ZIP Edits 下，未改且未占用的副本满一天后才清理。大于 2 MiB 且时间、长度、身份全未变时需手动检查全文。多份编辑基于同一旧包时后续写回拒绝，需手动合并。
- Win10 客机 guestlab/four.cmd，vm-out/four/ui 验证记事本打开、脚本写入、取消保留、再次写回，确认图 prompt.png。单独运行 zip_external_roundtrip 覆盖同长度改写、再次保存、原包替换。常规回归另发现 session_recycle_roundtrip 偶发元数据锁失败。

### 第四批 · 列排序与撤销回归
- 系统详情列保留本地化标签并用 GetDetailsEx 读取有符号、无符号、日期与浮点原值，按原值排序，缺失项后置。无原值的第三方文本仍回落到字符串。回收站还原在工作线程对共享或锁冲突最多重试五次，累计等待上限 465 ms，维持原身份、路径与覆盖保护。
- 2026-12-26 客机 guestlab/four.cmd，证据 vm-out/four。常规 246 通过，8 忽略，其中单跑 zip_external_roundtrip、shell_property_keys 通过。真实 Shell 显示 2.08 KB 的样本返回 2137，修改日期返回独立排序键。临时独占 70 ms 及实际回收撤销均通过。ui/report.log 最后一次 20:24，4 项通过。

### 第五批 · 路径与导航
- 便携设备枚举保存共享的父级目录链，页签和路径段显示真实名称。上一级、Alt+↑ 共用导航动作并尝试选中刚离开的项目，退格回到历史位置。网络共享从“网络”进入，保留 UNC 前缀；共享根上一级回到网络。文件管理器 renderer.rs 调用 luma-ui/widgets.rs 的 breadcrumb_label 和 draw_button_rounded，按实际字体宽度缓存并限制点击反馈区域。
- Win10 客机 guestlab/five-nav.cmd，2026-12-26 20:34 vm-out/five-nav/report.log 6 项通过。VMware UNC 共享从两级目录打开、Alt+↑、退格、工具栏上一级、再次上一级、点击路径段，均核对地址栏完整值。初次上一级按钮坐标偏向刷新，已修正。vm-out/four 常规 247 项通过，8 忽略中单独跑 ZIP 与 Shell 属性通过。未覆盖真实 SMB 授权及断线、实体手机和相机。

### 第五批 · 打包应用激活与失败恢复
- shell-host 的 launch_placement::open 在单屏和多屏调用同一后台激活流程。系统返回未注册、管理器未运行或桌面激活失败时才尝试精确匹配的 WinRT 入口，拒绝访问、超时等不盲目重发。注册入口也失败时保留首个桌面错误。shell-input.log 的 app_activate 记录阶段和错误码。
- activation.rs 按应用替换失败提示，最多保留 8 条，直接启动成功或重试成功清除对应提示。main.rs 复用 luma-ui 的 notification_center.rs 和 notification_banner.rs 横幅、按钮和计时器。Windows 设置的失败卡片额外提供打开 Luma 设置按钮，只匹配系统设置 AUMID。设置 initial_bounds 避让同屏实际可见的状态栏，已预留工作区时不重复扣减。
- Win10 17763 固定客机，guestlab/activation.cmd，vm-out/activation。缺失应用返回 0x80270254，注册入口返回 0x80070490，点击重试产生第二次激活，失败后移出 5254 ms 收起。平台 apps_index 6 项通过。guestlab/mixedact.cmd 与 pureact.cmd 使用同版 AF7615A1 的 Dock 系统设置固定项做对照，混合模式在前台实际打开 Windows 设置，独立模式退出 Explorer 后 shell-host 持有桌面，系统返回 0x87B20C15，WinRT 入口返回 0x80004005。随后加上设置替代入口，最终版 3B7230E8 的独立模式回归在 vm-out/activation-pure 20:57，点击通知后确认前台 luma-settings，矩形 16,42,980,653，explorer=False，原生设置未启动。shell-host 常规 119 通过 2 忽略，设置窗口定位单测通过。截图 after.png 和 late.png。
- 独立模式仅在客机退出 Explorer 后用纯壳参数启动，没有改变登录策略。原生设置与商店在非受管独立桌面下的兼容仍未通过。未验证真实 Win11、设备管理登录、双屏、通知中心卡片内按钮及断网等场景。

### 第五批 · 云文件保留与释放

- 普通文件夹枚举和快速查找在工作线程作用域内请求显示占位标签，离开恢复。目录记录直接解码，无需逐个打开文件。文件类型排序保留原始类型，详情列与检查窗格显示存储状态。menu_model.rs 只在所选每一项都支持操作时添加命令，继续使用 renderer.rs 调用 crates/luma-ui/src/file_menu.rs 的 FileMenu，无独立绘制或新动画。
- cloud.rs 在后台以不召回内容的句柄检查文件和同步状态，同一句柄设置并回读保留意图。未同步拒绝释放。不递归目录，不强制移除本地数据。RUST_LOG=luma_files::cloud=debug 配合 LUMA_MENU_LOG_FILE 记录数量、出错阶段、错误码。
- 2026-12-26 固定 Win10 17763 客机，release 单测文件管理器 249 通过 9 忽略，文件引擎 45 通过 2 忽略。另跑忽略项 cloud_guest_roundtrip 通过。仅限专用客机，用 guestlab/cloud.cmd 创建临时 NTFS 同步目录，预置完整目录列表，创建 8192 字节的在线占位文件。vm-out/cloud 下 run.log 与 cloud_guest_roundtrip.log 可核对。首次未显式请求标签时 tag=0，按需枚举无提供程序时返回 0x8007016A。最终 Browser 和 FindFirstFileW 均得到 9000401a，属性依次 401620、481620、501620。保留位变更且文件始终在线，未把请求误报成下载完成。
- 尚未覆盖真实同步客户端传输、释放后实际空间变化、同步中断、目录递归和不同云商的独立扩展。没有带标签的查询结果不推断可操作。混选与菜单条件为代码测试，未做 GUI 手感验收。

### 第五批 · 便携设备逐项反馈

- 设备复制、确认删除复用本窗口最近 8 份操作记录。更多菜单“最近操作记录”或 Ctrl+Shift+J 调用 main.rs 的 show_transfer_reports，transfer_report.rs 调用 crates/luma-ui/src/dialog.rs 的 LumaDialog::open_report，继承翻页、复制清单与弹窗动画。记录展示设备目录链，不存内部令牌，不写入跨会话历史。
- 单个设备引用重新查询限时 12 秒，预检失败整批不提交。Windows 文件操作期间每个顶层项目持有独立 IFileOperationProgressSink，取消、跳过、失败和未确认分列。子项失败不会被随后成功的回调抹去。没有结果时不自动重试。操作本身受 Windows 与设备提供程序耗时影响。RUST_LOG=luma_files::portable=debug 配合 LUMA_MENU_LOG_FILE 查看批次计数。
- 客机脚本 guestlab/portable5.cmd，证据 vm-out/portable5。专用测试通过同一 Shell 回调链复制两个本地样本，核对中文空格文件名和内容。第二轮独占第二个文件，第一份核对成功，第二份返回 0x80270027，对应源文件占用。没有连接实体手机，此项不代表真实 MTP 读写、拔线、目录嵌套回调、同名冲突对话框或设备删除已通过。
- Win10 17763 客机 2026-12-26 21:23 最终版 luma_files_tests A269FE23 常规 251 通过 9 忽略，engine_tests E30BAED9 常规 46 通过 3 忽略，其中 portable_shell_receipts 单独通过。

### 第五批 · 网络共享属性页

- 文件夹属性 → 共享。原有三块固定文案和重复按钮迁至 crates/luma-ui/src/preference_group.rs 的 PreferenceGroup，属性分页由 widgets.rs 的 draw_segmented_control 与 motion.rs 的 SlideIndicator 控制，页脚用 draw_button。应用 renderer.rs 绑定行与命中，main.rs 处理切换与复制。共享查询用独立线程，按请求号丢弃过期回复，切回窗口和手动刷新均按 UNC 保持选中入口。RUST_LOG=luma_files::sharing=debug 搭配 LUMA_MENU_LOG_FILE 只记请求号、数量、错误码。
- 本机按 NetShareEnum 502 读取普通磁盘共享，排除系统管理共享，区分直接共享与通过上级共享。显示共享 DACL 的允许、拒绝与自定义掩码并可复制；不代表 NTFS 有效访问权限。权限不足及服务未运行显示独立状态。UNC 与映射路径只显示远程地址，不读取远程主机的共享列表。更改共享由 Windows 的共享属性页处理，应用不直接改共享或权限。
- 验收脚本 guestlab/share5.cmd，专用 Win10 17763 客机临时目录，当前客机用户直接共享只读、上级共享可更改。vm-out/share5 下 regular.log、sharing_guest.log、report.log、app.log 及 share、parent、native 截图。未验证双机网络登录、断网、映射盘重连、域用户、受限账户以及 Win11。该页未实现独立编辑共享 ACL。
- 2026-12-26 21:36，51A542B5。常规 254 通过、10 忽略，其中 sharing_guest 单独通过。GUI 六项通过，回读数量 2 → 2 → 1 → 0，确认直接路径、上级路径、从原生共享页返回保留选择、撤销一个共享后刷新、复制权限与撤销全部后清空。第一次刷新断言未去除日志 ANSI 控制符误报，修正验收脚本后原二进制复测通过。

### 第四批 · 工作簿预览

- XLSX/XLSB 工作簿优先展示可见工作表，隐藏表与图表页跳过。侧栏和空格预览共用 crates/luma-ui/src/sheet_grid.rs 的 Grid，apps/luma-files/src/renderer.rs 的 draw_sheet 绑定操作，luma-ui-studio 的 DemoSheet 可切表、翻列、选格。支持单元格复制和保持空格位的 TSV，不把表名插进数据。页切换失败保留上一表。截取上限 100 行、40 列、单元格 1024 字节。系统处理器的静态画面可选，工作表不做公式重算或样式还原。
- Win10 17763 客机运行 guestlab/book5.cmd。样本含缩略图、109 行、隐藏表和 8 行尾表。vm-out/book5 内 engine、files、ui、studio 各通过 47、255、265、12，合计 579，忽略 13。未实测 XLSB、Office 插件原版式或加密工作簿。
- 9D59354E 初跑遇客机存储通知，interrupted 保留截图。复位后 guestlab/bookgui.cmd 同一程序重跑 7/7 通过。report.log 与 app.log 记录可见页序号 0→1→0、滚动复制 Q1-010、切页 Ctrl+C 及第二张可见表 8 行 TSV。

### 第四批 · 多页 TIFF 和文档翻页

- file-engine 的 preview_images::tiff_page 调 WIC 逐帧读取，不用固定封面替换页面。侧栏和放大的文档页码共享，独立保存悬停和按压动画。文件管理器 renderer::document_controls 与 UI Studio 示例复用 crates/luma-ui/src/document.rs 的 Pager，颜色读取当前调色板。损坏页弹出读取失败提示并保持当前页。
- Win10 17763，guestlab/tiff5.cmd 的四套常规单测 48 + 255 + 12 + 265 = 580 通过、13 忽略。初次手工样本偏移多 6 字节，保留在 vm-out/tiff5/invalid 的为失败截图和报告。纠正样本后同一 31AF8578 用 guestlab/tifgui.cmd 复测，vm-out/tiff5/report.log 9/9 通过。三页红绿蓝，翻至末页再点不越界，回第二页放大仍为绿，再翻页蓝。第二个样本故意破坏第二帧，app.log 返回失败，bad2.png 仍为 1/3 红色且显示提示。
- 未测扫描仪厂商私有压缩、超大 TIFF、浅色视觉、混合 DPI、实际 PDF 翻页回归。单测另覆盖取消和越界。

### 第四批 · Photoshop 合并画面

- 依据 [Adobe Photoshop 文件格式](https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/)，PSD、PSB 从已确认身份的只读句柄跳过图层区，按扫描线读取合并画面。支持 8/16 位灰度、RGB、近似 CMYK，原始、PackBits、ZIP 和 ZIP 预测。按图层计数符号区分合并透明度与额外选区。源图按区域平均缩小，不放大。合并通道按 384 MiB 和 200 万通道行限制，层数据不计入此预算。没有可用合并图时尝试 1033/1036 内嵌 JPEG，并显示来源。
- 沿用文件管理器侧栏和空格预览，不增加独立窗口或控件。源标签和尺寸通过 state::document_source、renderer::render_preview_pane、render_popups 输出。RUST_LOG=key_shell_file_engine=debug 查看格式、颜色模式、尺寸和解码记录。
- 不重新合成图层、执行智能对象或加载外部资源。无 ICC 软打样，32 位 HDR、Lab 等仅尝试缩略图。客机使用合成样本，真实 Photoshop 输出及多 GB PSB 待验。
- Win10 17763，guestlab/psd5.cmd，vm-out/psd5，最终程序 22617FB1。engine_tests 54 通过、3 忽略，files_tests 255 通过、10 忽略。report.log 9/9 通过。逐像素检查原始 PSD、PSB RLE、放大、ZIP、ZIP 预测、坏文件清屏、跳过 40 MiB 图层区、无合并标记改用绿色缩略图和快速切换。thumbnail.png 与 broken.png 复核来源、尺寸和错误文案。样本验证读取逻辑，不能替代真实工程兼容性验收。

### 第一批 · 跨窗口合并复测

- Win10 17763 客机 guestlab/tab6.cmd，基线 acd9524。原脚本只测拆到新窗口。新增真实两窗口合并，vm-out/tab6/baseline/after.png 可见放到已有标签右边却插入最左、选中 30.txt 却显示空预览。原因是整窗等分估计落点、普通目录移交后未触发主选项预览。
- crates/luma-ui/src/tab_bar.rs 的 drop_index 以渲染后各标签中心定位，文件管理器 WM_COPYDATA 处理时复用。恢复成功后活跃窗格用已有 SharedAxisAnim 做 160 ms 淡入，已有转场不重启。同步输入与预览时跳过已经切换到其他标签的发送窗口。两窗格请求号任一变化都不能确认。未引入新绘制控件。
- vm-out/tab6/ansi 是中间版记录，日志内 ANSI 格式让三项字符串检查误报。最终脚本剥离控制符。无回执窗口用独立客机测试窗口接收 WM_COPYDATA 并返回已接收，但不发送恢复完成事件。
- 375AEA25 客机最终回归文件管理器 255 通过 10 忽略，UI 266 通过。18 项 GUI 检查通过。target.log 首次 insert_idx=1、滚动 528、三项选中、after.png 预览 30.txt。无回执超时保留 11.txt。双窗格 insert_idx=0，左、右各恢复一项，右侧滚动 396，收到完整回执后源窗口退出。未验跨屏混合 DPI 或双窗格结构化搜索跨页。

### 副屏底边临时主屏 Dock

- 入口为副屏底边停留，拖动窗口时的投放目标沿用独立逻辑。撤回本项可对照 rollback/dwell-3d98414。LUMA_DEBUG=dock 可查看开关、可用宽度及 DPI。
- crates/luma-ui/src/edge_shelf.rs 的 DwellRow 分配实际空隙，主左副右，主栏从屏幕底边进入。宽度不足时先借用另一栏空位，再按两侧实际容量分别滚动。连两侧最小宽度加间隔都不足时原位交替。连一栏都容不下时不唤出。DwellMotion 使用 280 ms 可反向时间轴；减少动画时直接落位。
- apps/shell-host/src/main.rs 的 render_all_docks、move_dwell_pair、poll_dwell_dock 共同处理宽度、热区、预览保持和退出。仅位移时复用已有窗口内容；按显示器底边裁剪，避免上下拼屏时穿出。离开 260 ms 收回，返回可打断。
- 验收路径为 Win10 固定客机 guestlab/dock6.cmd，记录见 vm-out/dock6。布局测试以 4 种最小宽度、6 种可用宽度、4 组内容宽度各采样 101 个进度点，覆盖负坐标、临界交换、同排间隙和无回弹，另测中途反向与关闭动画。只有单屏客机，实际双显示器混合 DPI 下仍需检验图标可点、滚动至尾项、上下拼接和连续反向的画面。
 - 最终客机 shell_tests 917B232D 通过 119、忽略 2，ui_tests 64AB3FFD 通过 268，失败 0。忽略项为应用激活探针和桌面图标设备重建。

### 正文索引增量维护与管理页

- 只订阅已选本地普通目录。文件引擎 watch_tree 逐段验证相对名，普通窗口继续使用单层通知。相邻事件合并 400 ms，持续写入最多攒 3 秒。改名核对两端，仅大小写变化枚举父级，父目录通知覆盖同批后代。目录事件可能重扫整个子树。队列溢出或事件不完整时回到范围核对。最多 32 个同时有效的根订阅，未能订阅的范围保留 15 分钟核对、手动更新及按需读取。服务未启动时不会自动订阅。
- 后台正文库更改保留范围代次校验，暂停后放下订阅，恢复时重新核对。普通索引页每 3 秒后台读取正文和卷状态，关闭时停止，不覆盖确认中的清空操作。复用原有 luma-ui 选项面板和操作行。日志目标 luma_files::fulltext，增量与全量分开计数。数据库日志回收阈值 128 页，磁盘故障重试间隔逐次增大到 5 分钟。
- 回退点 rollback/text-watch-1b0b448。Win10 固定客机用 guestlab/text6.cmd 与 text6g.cmd。初轮只改扩展名大小写时旧记录被保留，修后单条。vm-out/text6/lowspace 留存旧版低空间重建失败，客机剩余 905216 字节，原索引仍可检索。

- 正式版本 8CAA3C51 客机独立运行 --daemon，vm-out/text6/ui/report.log 四项通过。管理页 live.png 61 份，暂停期间另存后 pause-check.png 仍 61 份，resume.png 62 份，卷状态由同步变更中变为就绪。重建记录 changed=62，正文查询 found=3 skipped=0 index_checks=62。重建成功时客机已复位，不能据此判断低磁盘下能继续写入。未覆盖 15 分钟长时运行、多根上限、真实海量变更和空间耗尽后的长期退避时序。
- 最终客机 engine_tests 55 通过 3 忽略，luma_files_tests 255 通过 11 忽略，另选其中两个隔离用例 persistent_body_lifecycle 与 live_tree_changes 均通过。单次小样本各类操作 409–414 ms（测试驱动每 80 ms 检查一次，实际服务每 250 ms 检查，不作性能承诺）。界面由 crates/luma-ui/src/preference_group.rs 的 PreferenceGroup 在 apps/luma-files/src/renderer.rs 索引页复用。

### 图库增量与时间轴翻页

- 回退点 rollback/gallery-1957ffe。apps/luma-files/src/gallery.rs 复用 file_engine::watch_tree，单文件变化重新读取本项日期，整目录移入扫描新子树，移出剔除相应前缀。目录订阅上限和溢出仍可能退回全量；队列清空、手动刷新、来源变更和十分钟有效期触发重新核对。目录变化后仍需内存重排及重建月份范围。没有新增持久缓存。
- engine_worker 的工作区线程空闲时按 750 ms 检查变化。main.rs 只在无弹层和重命名时通知图库窗格，跳过搜索、交接和正在加载的页面。renderer.rs 底栏复用 crates/luma-ui/src/document.rs 的 Pager，单独保存悬停按压动画，窄窗和临时通知时保留更多菜单入口。页数按当前月份计算。日期取时间轴字段，优先拍摄时间，缺失时用修改时间。末页移空后回退到最近有效页。
- 客机复测脚本 guestlab/album7.cmd 和 album7g.cmd，分别验证 10000 个模拟路径的分页、真实变更与队列过载，以及 518 张小图的 GUI、日期、底栏翻页与末页回退。模拟路径仅测编目，不能证明万张高分辨率图的解码吞吐。待固定客机实际运行。
- 主机仅编译通过，正式程序 9CBBC6B7、文件管理器测试 8EAF3708、文件引擎测试 F1407AA6。两份脚本通过 PowerShell 解析。检测到 Unreal Editor，未启客机。

### 第四批 · 演示文稿静态翻页

- 对照 rollback/slides-5105add。PPTX 及其放映、模板和宏格式按演示文稿关系表翻页。读取页面尺寸、背景、主题色、布局占位、文本框、组合变换、简单表格和内嵌图片。禁用外部资源、宏和 OLE。首屏无法排版时沿用封面或文本，翻页失败保留上一页。静态排版不保证字体、图表、SmartArt、动画、母版装饰及复杂表格保真。
- 两个预览入口复用 crates/luma-ui/src/document.rs 的 Pager，由 apps/luma-files/src/renderer.rs 绘制和 main.rs 的 PdfStep 处理，沿用控件交互。分页结果优先于系统处理器的单帧回调。RUST_LOG=file_engine::preview::slides=debug 查看页码和对象计数。
- 仅编译通过，cargo test --offline --release -p luma-files -p key-shell-file-engine --lib --bins --no-run 和 cargo build --offline --release -p luma-files。待固定客机运行 guestlab/slides7.cmd，核对 vm-out/slides7 下 engine_tests、files_tests、report.log 与截图。样本按 3、1、2 页排列，应依次红绿蓝，末页不越界，速览保持页码，缺页仍保留红色首页。客机尚未运行本批。

### 第四批 · 分页预览连翻与反向

- 还原点 rollback/page-b5e5632。PDF、多页 TIFF 和演示文稿复用 crates/luma-ui/src/document.rs 的 Pager。等待时按目标页决定上下页可用性，回到当前页则取消在途请求。新页就绪再做 155 ms 短距离平移与淡入。应用或系统关闭动画后直接落位。UI Studio 的工作表示例用同一页码动效。
- apps/luma-files/src/main.rs 将速览左右、PageUp/Down、Home/End 接入 PdfStep。state.rs 发布请求代次，engine_worker.rs 跳过旧排队项，等待解析及预览期间每 24 ms 检查取消。归档提取和已进入外部解码器的工作不保证即时终止。renderer.rs 对移动的图片按预览边界裁剪。luma_files::pages=debug 追踪代次与页号。
- 编译通过，cargo test --offline --release -p luma-files -p luma-ui -p luma-ui-studio -p key-shell-file-engine --lib --bins --no-run 及 cargo build --offline --release -p luma-files。固定客机 slides7 增加 Home、End、上下翻页和连续左左右左右，预期依次红、蓝、绿、蓝、绿。UE 运行期间未启客机，尚待运行和截图核对。

### 第三、四批 · 2026-12-27 固定客机补验

- 5105add 的 guestlab/album7.cmd 普通测试 311 通过、15 忽略。再单独跑 pages_reuse_and_invalidate、large_live_gallery、live_tree_changes 均通过。vm-out/album7/large_live_gallery.log 记录 10,100 项冷建、翻页得到 10,000 个唯一文件、替换目录只扫描 100 项、溢出重建 10,300 项。文件为合成样本，不能据此推断真实照片解码耗时。
- guestlab/album7g.cmd 六项通过。核对 vm-out/album7/album7.log、gallery.log、clamp.png，518 张小图增减及底栏翻页生效，二月末页移走两张后显示 512 张、第 1/1 页。
- 26efd1b 的 guestlab/slides7.cmd 包含 b5e5632。vm-out/slides7 下 engine、files、studio、ui 单测分别 56、256、12、269 通过，合计 15 忽略。report.log 的 14 组像素检查通过，rapid.png 显示绿页 2/3。覆盖首尾、连翻反向、速览、坏页保留。未测真实复杂 PPTX 和动画中间帧。两轮结束均 Stop、Reset，Status 为 Running False 和 key-shell-clean。

### 第四批 · Word 静态排版

- 还原点 rollback/word-26efd1b。DOCX、DOCM、DOTX、DOTM 读取正文、纸张及页边距、显式分页与自动溢出、标题样式、字号和颜色、常用表格及内部位图。OOXML 关系限当前文档根，不执行宏或加载外链。首页无法排版时沿用封面或摘录，后续页失败不切回封面。file_engine::preview::word 只以 debug 记录页码、总数和图片数。
- 复用 crates/luma-ui/src/document.rs 的 Pager 和 SharedAxisAnim，apps/luma-files/src/state.rs 标识文档静态排版，renderer.rs 复用现有分页预览与速览。按估算字宽流式分页，尚不等同 Word 布局。多节尺寸、复杂编号、浮动对象、合并单元格、页眉页脚及公式可能缺失或不同。
- 首轮 guestlab/word7.cmd 在 Win10 固定客机执行，vm-out/word7 下 engine_tests 57 通过、3 忽略，files_tests 256 通过、12 忽略。word_pages_layout_and_cancellation 覆盖表格及图片像素、显式与自动分页、越界与取消。GUI 三页图文首轮 12 项有 7 项失败。second.png 显示页码等待 1→2，app.log 显示切页请求在排版后被后续输入取消。两次未取消请求从 layout 到切页约 1386、1864 ms，不能据此推断某一具体步骤耗时。
- 后续仅针对 Office 生成页启用双线性位图采样和不透明页快速 PNG 编码，透明页保留原去预乘处理。file_engine::preview::page 在 debug 下记录解析、绘制和编码耗时，不含路径和内容。待固定客机运行 guestlab/word7b.cmd，原样本、相同按键和检查间隔，检查 vm-out/word7b 下 report.log、app.log、首尾和速览截图。首轮失败保留，未换主机版本。

### 第四批 · 中文分页解析性能对照

- 还原点 rollback/word-speed-9195460。vm-out/word7b 确认字体及 SVG 解析阶段耗时 1327 至 2258 ms，绘制 9 至 13 ms，PNG 编码 1 至 3 ms。按原脚本 12 项失败 8 项，engine_tests 57 通过，files_tests 256 通过，合计忽略 15。
- resvg 使用已有 memmap-fonts 功能，fontdb 读取系统字体时按需映射，避免每次访问字形都读入整份字体文件。构建与测试二进制已离线编译。guestlab/word7c.cmd 保持同一 DOCX、相同点击位置和时限，guestlab/dense7.cmd 使用同一构建检查 12 章中文正文的首页、尾页和反向翻页。待客机运行。

### 第四批 · Word 列表与正文缩进

- 还原点 rollback/word-lists-4ecffad。preview_numbering.rs 解析内部 numbering 关系、模板与编号实例。独立计数，支持起始值覆盖、上级递进后重新编号、禁止重置、十进制、中文常用计数、拉丁字母、罗马数字和常见项目符号。preview_word.rs 对正文应用首行、悬挂与左右缩进，先计算前文再显示所请求页。数字仅由预览引擎生成，控件与翻页动画仍由 luma-ui 的 document::Pager 和 SharedAxisAnim 提供。
- 边界包括表格内部列表、完整样式继承、图片项目符号、复杂节分隔、少见语言数字和自定义制表位。不能把预览页码当成 Office 打印页码。
- guestlab/list7.cmd 样本三页，每页 7 个编号段落。检查 vm-out/list7 的 engine_tests.log 中 labels_follow_template_and_keep_instances_independent、word_numbers_draw_before_the_hanging_indent，以及 report.log 和 first、last、rapid 截图。预期第一、三、二页的首编号分别为 1、5、3，独立列表分别 7、9、8，悬挂缩进正文对齐。三个样本的 ZIP 校验、XML 解析、PowerShell 语法均已检查。客机运行尚待 UE 退出。

### 第四批 · 字体映射回归与 ZIP 多成员编辑

- 4ecffad，vm-out/word7c 同一份三页样本、原点击间隔，12/12 通过。10 次 raster 的 parse_ms 为 7 至 27，paint_ms 为 9 至 14，encode_ms 为 1 至 5。三段时间不包含输入、文档解包或窗口呈现。engine_tests 57 通过、3 忽略，files_tests 256 通过、12 忽略。
- vm-out/dense7 12 章 192 段落样本。脚本未清除 ANSI，原 report.log 4 项误报保留。对原 app.log 去掉颜色控制码后四个原断言均满足，页索引 0 → 11 → 0 → 3。rapid.png 为第 4/12 页。解析 43 至 67 ms，整页缩放下正文仍小。脚本已修正，尚未重跑。
- ZIP 还原点 rollback/zip-siblings-d8d2eba。编辑写回后仅用已核验的替换回执更新同路径、同旧身份、不同成员的编辑记录。保留其他副本的内容基线和时间。相同成员、外部替换、过期确认仍拒绝。取消后副本版本相同不重复提示，手动检查取最新回执。应用 main.rs 仍复用 luma-ui/dialog.rs 的 open_guarded。仅限本功能内部的连续单项写回，不对任意外部改包做合并。
- 已编译，待固定客机 guestlab/siblings7.cmd，检查 vm-out/siblings7 里的 zip_external_roundtrip、zip_external_siblings、ui/report.log 和 peer-result.png。独立样本覆盖三目录同名、同一成员双副本、此前确认已过期，界面验证记事本打开两份后分别写回。每次均保留替换备份。

### 第四批 · 文档与图片速览阅读

- 还原点 rollback/zoom-3258a4d。crates/luma-ui/src/document.rs 的 PageView 统一维护整页、适宽、加减、当前倍率、视口裁剪几何、手势及可反向动效。倍率以初始适配为 100%，最高 12 倍，不另发磁盘读取。不是原文件的实际打印比例。位图仍受当前预览解码上限约束。
- 文件管理器 renderer.rs 注册速览视口并绘制页面及工具栏。main.rs 的 reading_input 绑定 Ctrl+滚轮、双击、Ctrl 加减与 Ctrl+0、滚轮滚动、Shift 横滚、捕获拖动和取消。state.rs 管理页面到达、动效与选择重置。UI Studio 的 DemoView 使用同一工具栏和 sample 演示。分页不重置倍率，页到达时纵向回到页顶。
- 客机待验。运行 guestlab/zoom7.cmd，检查 vm-out/zoom7 的单测、report.log 与截图，含 reading_zoom_reverses_and_never_loses_the_page、适宽前后像素宽度、翻页保留缩放、Ctrl+滚轮、还原和按钮；对照 scroll、drag、last 的文本位置。测试样本与 dense7 一致。尚未验证触屏手势和混合 DPI。

### 文档速览和 ZIP 预览刷新（2026-12-27）

- luma-ui/document.rs 的 PageView 在溢出轴复用 ScrollBar 与 ScrollMetrics。文件管理器 renderer.rs 为底部滑轨预留空间。main.rs 的 finish_listing 在归档列表刷新后重新请求仍选中的成员，旧请求不得覆盖新结果。
- 固定客机 suite8.cmd，vm-out/zoom8 为文件管理器 256、UI 271、Studio 12 通过，13 个默认忽略，另跑 ZIP 外部编辑两项通过。速览 15 项覆盖适宽、横纵拖动、轨道点击、缩放、翻页和反向。vm-out/siblings8/ui 9 项包含两个副本分别改写、取消保留、写回后直接复制预览及重新选中第一项，截图与解包内容一致。回退基线 rollback/reader-47ce425。

### 双 Dock 的窄屏回退（2026-12-27）

- 副屏底边停留后，luma-ui/edge_shelf.rs 的 DwellRow::fit_slots 在原分配上核算整项容量。shell-host 的 render_all_docks 使用 GPU 布局同一套紧凑图标和详细卡片容量，按副屏缩放换算。只交换能多显示至少一项且另一侧不丢项的最少像素，等价时先给副屏。沿用 LUMA_DEBUG=dock 的可用宽度、DPI 和开关事件。
- 双栏均拥挤时各自滚动；不足两栏最低宽度和间距时同排交替，单栏也放不下时保持原状。沿用可打断的底边转场，无第二行。回退点 rollback/dwell-slots-47ce425。
- 固定客机脚本 guestlab/dock9.cmd，新增 spare_pixels_restore_slots_without_displacing_visible_apps 用逐像素枚举校验紧凑、详细模式，含临界宽度。固定客机 vm-out/dock9 中 shell-host 119 通过、2 忽略，luma-ui 272 通过，包含新增逐像素枚举测试。真实多屏混合 DPI 需另验。

### 第五批 · 直接共享的标准权限编辑（2026-12-27）

- 文件夹属性 → 共享 → 编辑权限。renderer.rs 用 luma-ui 的 PreferenceGroup、Choices、ActionRow 和 HoverDeck 呈现原规则、范围、三级选项、取消与独立确认。main.rs 在明确确认后才提交；同值不提供写入。仅本机直接共享且能识别账户的标准允许项可改。拒绝、自定义、上级目录、远程共享保留原有处理方式。添加、删除账户和创建共享仍经系统属性页。
- sharing.rs 的 Change 记录选中规则和完整 ACE 序列，engine_worker.rs 后台按名称、目录、共享类型和规则重读复核，仅更新选中掩码，提交后再次读取并核对。进程内写入串行，外部管理员在最后核对与提交之间的并发写入不具备原子保护。NTFS 权限不变。日志 luma_files::sharing 不输出账户与路径。回退点 rollback/share-edit-2e6198a。
- 专用客机 guestlab/share11.cmd 在临时目录验证同值不提交、过期规则拒绝、读取与更改往返，并用 Get-SmbShareAccess 核对 GUI 取消和保存。vm-out/share11 中单账户和第二账户改写及恢复均通过。未验证域账户、实际双机访问和 Win11。

### 第五批 · 多账户共享访问规则

- 文件夹属性 → 共享 → 查看账户，支持直接选择和复制完整共享权限列表。renderer.rs 复用 luma-ui 的 PreferenceGroup、ActionRow 和 Choices，每页四条，首尾循环，切页按钮与返回按钮位置固定。main.rs 绑定确认时的请求号、共享、规则和目标级别。sharing.rs 按同一共享内的 SID、类型和标记恢复唯一匹配，无法唯一定位时清空草稿并返回首项。账户可编辑性取决于系统解析结果，不依赖界面文案。回退点 rollback/share-list-28a0b0b。
- vm-out/share12 最初两项失败。最后一页只有一条规则时翻页按钮上移，固定坐标点空了。后续将导航放在列表上方，guestlab/share13.cmd 用一致的坐标往返第一页和末页，并读取系统共享权限核对。
- 固定 Win10 客机 vm-out/share13，EB8AE37A。19 项检查全过，包括常规 257 通过、13 忽略和单独执行 sharing_guest。page1.png、page2.png 复核导航固定，Get-SmbShareAccess 确认五条规则中只修改末页第五条，三条拒绝项保留，刷新与返回上级共享正确。未用真实域、双机网络或 Win11。

### 第五批 · 本机共享账户增删

- 属性 → 共享 → 查看账户 → 添加账户。luma-ui 的 PreferenceGroup、Choices 和 ActionRow 承担账户、选项、悬停、点击与确认，renderer.rs 编排，main.rs 绑定。engine_worker.rs 后台枚举本机用户和本地组，按请求与共享入口丢弃迟到结果。过滤停用用户和已有规则的账户。选择后默认只读；确认与进入按钮错开，避免连续点击直接提交。
- 编辑权限 → 移除规则，只允许移除该共享的标准允许项，不删除系统账户。sharing.rs 提交前重新解析新增账户并比较 SID，保留其他条目顺序，重建后回读逐条比对。删除最后一条时写入显式空 ACL。未限制访问的空指针、复杂规则、上级共享与远程共享不开放本地增删。进程外并发竞态仍存在，域用户、创建共享等保留系统入口。回退点 rollback/share-members-90912dc。
- 固定客机 guestlab/share14.cmd，B4485479，vm-out/share14/report.log 23 项检查通过。常规 257 通过、13 忽略；独立运行 sharing_guest 验证重复添加拒绝、移除最后一项后显式空列表、恢复原权限。界面测试对空本地组 00LumaTest 添加只读，取消移除及确认移除，Get-SmbShareAccess 复核原账户保留，五规则回归通过。未验双机访问和域环境。

### 第四批 · 视频预览原比例显示

- apps/luma-files/src/playback.rs 在播放线程向 MCI 读取源矩形。窗口变更后按 crates/luma-ui/src/media_transport.rs 的 Layout::video_fit 将源画面等比居中到扣除进度条的区域，renderer.rs 在播放、暂停时不再垫一张静态缩略图。无源尺寸的驱动沿用原有窗口尺寸。沿用 luma_files::media 与 LUMA_MEDIA_PROBE 记录尺寸，回退点 rollback/media-aspect-b7d8ec8。
- 固定 Win10 客机 guestlab/aspect15.cmd，3E245001，vm-out/aspect15。文件管理器 258 通过、13 忽略，UI 273、Studio 12 通过。横向和纵向无压缩 AVI 各 14 项、WAV 10 项通过。media/video 与 media/portrait 的 02-play.png 分别测到 224×140 和 129×206；横向缩小后 200×125。覆盖暂停定位、方向键、继续、菜单遮挡、调整窗口、停止再播与切文件。未覆盖像素非方形、旋转标记、硬件解码和所有编码。

### 第一批 · 普通多项移动的整组撤销与重做

- 入口为多选后剪切粘贴或移动，再按 Ctrl+Z / Ctrl+Y。engine_worker.rs 按一次传输收集普通顶层移动的连续凭据，transfer_conflicts.rs 将覆盖、递归合并与跨卷恢复记录隔开。遇到上述边界会先提交此前的普通组，保留独立恢复顺序。未改变重启后界面不加载旧历史的行为。
- session_ops.rs 的 Moves、Step 复用当前窗口的分组重放。crates/file-engine/src/operations.rs 在工作线程检查所有源身份、父目录和目标空闲状态。执行中仍逐项复核；部分完成时单独保留已完成项的逆操作和未完成的余项。占用、锁定、访问拒绝后仅当原件与目标再次核验通过才开放记录重试。日志 luma_files::history 记录批次数量与成功数量。回退点 rollback/move-group-40ecc68。
- 客机脚本 guestlab/move16.cmd，隔离 APPDATA、LOCALAPPDATA、LUMA_OPS_LAB。move_pair_retry_and_redo 覆盖文件与目录混选、撤销和重做前的同名冲突、两轮往返、中途文件占用及解锁重试；界面脚本检查剪切和粘贴、冲突预检和两轮快捷键。
- Win10 固定客机 vm-out/move16，8F03E1FA，文件管理器 259 通过、13 忽略，文件引擎 59 通过、3 忽略，move_pair_retry_and_redo 通过。GUI 七项通过，包括两轮各一次快捷键处理两项。截图另发现目录预览未刷新，单独跟进。

### 移动后目录预览（2026-12-27）

- 依据 move16/redo2.png 的旧内容修复。finish_listing 更新可见选中目录的预览代次，不先清空画面。engine_worker 最多采样 5000 项，失败不显示为空，部分读取明确标识。renderer 的 folder_body 与 state 的复制文本共用 folder_summary。
- release 编译及测试编译通过。guestlab/move17.cmd 检查两轮移动撤销、冲突、重做及大文件夹预览计数，待 UE 退出后在固定客机核对截图。
- 固定客机 move17 实测文件管理器 260 通过、13 忽略，文件引擎 59 通过、3 忽略，14 项 GUI 检查全过。vm-out/move17/tabs/redo2.png 只显示 blocker.txt，partial.png 显示已读取 5000 项。二进制 D61A7156。

### 双 Dock 滚动与最小化落点（2026-12-27）

- luma-ui 的 edge_shelf::dock_viewport 负责初次显示和收窄时的前台项保留。shell-host::render_all_docks 在合并、展开、详细三种模式下先排完整列表再截取，32 项只限制一帧绘制数量，用户滚动不追焦。dock_fallback_target 在溢出时用 viewport_slot 把整表位置换算为可见位置，屏外应用贴近对应边缘。日志沿用 dock，只有窗口数量与区间。回退点 rollback/dwell-overflow-ad6d4e7，单独撤销此提交即可保留文件管理器修复。
- guestlab/dock17.cmd 在固定客机执行，vm-out/dock17 下 shell_tests 120 通过、2 忽略，ui_tests 274 通过。双实例夹具验证重排后两端均能访问 70 个组，另覆盖 1 到 32 项容量、收窄、手动滚离、最小化估算和转场边界。单屏客机，真实双屏动画和不同缩放仍待验。

### 第一批 · 多选 F2 整组撤销与重做（2026-12-27）

- apps/luma-files/src/engine_worker.rs 的 RenameMany 按一次确认收集实际改名凭据，跳过同名项。session_ops.rs 的 record_renames 沿用 Step::Saved 与 Replay，在改名中途停止时也发布已成功部分。复用现有 luma-ui 对话框与撤销菜单，无新增控件。回退点 rollback/rename-group-0456596。
- guestlab/rename18.cmd 以隔离文件夹和文本文件运行，检查两个方向同名保护、连续往返、第二个项目占用时首项的撤销与重做。调试目标 luma_files::history 输出 rename group recorded 数量，luma_files::daily 记录 rename_many。构建 25E2630B，执行证据以 vm-out/rename18 为准。
- 固定客机 vm-out/rename18，文件管理器 261 通过、13 忽略，文件引擎 59 通过、3 忽略。tabs/report.log 12 项全通过，promptfirst.png 预览与文件名一致，app.log 成功 2 项与占用后仅成功 1 项的凭据数分别为 2、1。

### 第一批 · 搜索标签交接范围与草稿（2026-12-27）

- 旧 Snapshot 从未更新的 search_current_dir_only 读取范围，普通目录接收端会传 None，结构化检索会遍历本地固定盘。main.rs 的 send_search 现在统一使用各自窗格的当前路径，保留 shell:ThisPc 的全盘语义。handoff.rs 保留旧 local 字段供旧版接收，接收旧快照不依赖该标记。SearchStatus 续页增加 luma_files::handoff 调试计数，不记录路径和表达式。
- state.rs 区分编辑中的正文草稿与已提交搜索。未提交草稿不作为文件名过滤，不在交接时启动，输入框和底部状态沿用现有控件。重用 tab_delivery.rs 的双请求回执、SharedAxisAnim 和现有 luma-ui 搜索输入。回退点 rollback/search-tab-daf9df9。
- 固定客机 guestlab/tab19.cmd，输出 vm-out/tab19。三个路径分别准备 530 个同名样本，两窗格预期分别恢复 500 和 530 项，检查选中路径、加载下一页与未提交正文草稿。另含 content_draft_is_never_executed_by_receiver 和 pending_content_does_not_filter_filenames_or_drop_selection。
- 构建 AB3FCE3B 和测试 3A965F6F 编译通过，脚本语法检查通过。UE 连续启动，避让后客机关机，尚无本版运行结果。

### 第一批 · 双栏交换搜索状态与工具条（2026-12-27）

- luma-files/src/main.rs 的 PaneSwap 和跨窗口交接共用 resume_pane。每个窗格以新代次打开自己的路径并继续分页。handoff.rs 的 for_swap 保留未完成的分页、选中和锚点；若请求已变化则不用旧状态。输入延迟搜索绑定原标签、窗格、请求号。state.rs 切换窗格同步搜索框，点击栏标题同时切换预览。
- crates/luma-ui/src/toolbar.rs 的 pane_toolbar_layout、pane_toolbar_height、draw_pane_toolbar 复用 draw_button。renderer.rs 的 render_pane 按控件返回矩形绑定动作。应用和 UI Studio 共用组件、悬停及按压。窄窗按 42 DIP 整个槽位折行，标题过长时只留栏名，网格可视高度随之调整。UI Studio 在命令工具栏示例下方。回退点 rollback/dual-swap-34705f3。
- guestlab/tab20.cmd 包含 tab19 的跨窗和草稿检查，新增交换后完整路径、两边继续分页、narrow.png 窄窗检查。测试包含 pane_commands_fit_each_visible_width（98–1024 DIP）、activating_other_pane_updates_its_search_without_clearing_the_first、repeated_swap_preserves_waiting_page_until_request_changes。日志 luma_files::handoff 只记录交换与条数。

### 第三批 · 正文索引处理独占文件与目录重连（2026-12-27）

- apps/luma-files/src/fulltext.rs 的 Maintenance 在索引线程分别保存忙文件和未连上的根目录。遇到打开错误 32、33 或提取期间版本变化后重查，延迟为 1、3、10、30、90、300 秒，之后保持 300 秒。两张等待表各限 512 条，超出仍有周期校对。范围变更与暂停清除旧等待表。继续依赖当前读取权限和版本核验，旧内容不直接用于新文件。
- 订阅失败或关闭后每轮最多重连一个根，重新核实范围和普通本地目录条件，先订阅后补扫。保留文件引擎的 32 订阅上限。未启用常驻索引时没有后台重试。日志 luma_files::fulltext 仅记重连和等待数量。回退点 rollback/text-busy-2895a9c。
- 固定客机 guestlab/tab21.cmd 沿用双栏回归，增加文件独占后无二次通知、暂停与移除范围、根目录离线期间改写后重连与后续写入，另跑 persistent_body_lifecycle 与 live_tree_changes。结果目录 vm-out/tab21。
- 客机 986B95D6，常规文件管理器 266、UI 275、Studio 12 项通过，15 项默认忽略中单独执行上述 4 项全通过。live_tree_changes 记录创建、改写、改名、仅大小写、移入、移出和排除各 408–419 ms。未覆盖长时退避或超过 32 个根的实机情况。tab21/report.log 同轮双栏 GUI 失败 7 项，left.png 显示选中文件后光标仍在搜索框，另行修复。

### 双栏搜索焦点交接
- apps/luma-files/src/main.rs 鼠标按下文件行、名称、复选框或列表空白时结束地址栏或搜索框编辑，保留查询与松开时选中规则。由 guestlab/tab22.cmd 重跑 tab21 双栏交接、End、复制、交换和未提交草稿。固定客机 vm-out/tab22/report.log 中 18/18 通过，左右各保留第 500 与 530 项，续页、交换、复制及草稿均通过。未另测复选框。

### 双 Dock 避让时的缩放中心
- luma-ui/edge_shelf.rs 的 dock_group_bounds 只为两段及以上的常驻栏保存组边界。shell-host 的 render_all_docks 更新边界，move_dwell_pair 每帧移动副屏栏时由 dock_visual_left 用实时矩形，避免紧凑态沿用上一帧组中心。已有溢出、滚动、交替和减少动态效果策略不变。回退点 rollback/dwell-center22。
- guestlab/tab22.cmd 的 moving_local_dock_scales_at_live_center 覆盖负坐标 338、780、1500 px 各 101 帧及三段分组。另由 bounded_and_separate_throughout_entry 覆盖恰好并排。单屏夹具不代替物理双屏验证。
- 固定客机 vm-out/tab22：shell_tests 120、ui_tests 276、studio_tests 12、files_tests 266 通过，17 个默认忽略中 4 个全文索引用例另跑通过。双 Dock 4 项布局测试全过。结束后 Stop、Reset、Status 确认关机和 key-shell-clean。

### 第三批 · 大量独立目录与同名根替换
- apps/luma-files/src/fulltext.rs 的 TreeWatch 优先使用文件引擎精细订阅，32 个名额用完后改用 FindFirstChangeNotificationW 子树信号，先重新挂接再由原增量队列合并，校对发生变化的整棵根。超额目录没有逐目录线程，代价是变更后要重新枚举该根。包含索引库的上级目录优先分配精细订阅，不允许用粗信号监视自身写入。
- 每轮最多比对一个卷号与目录 ID，按约十秒一圈、最短间隔 250 ms 调度，取决于后台扫描耗时。原目录移走或身份变化走重连和校对。范围更改保留仍有效的精细订阅，暂停或清空释放订阅。日志只输出数量与状态。回退点 rollback/text-many-f729ce4。
- guestlab/text23.cmd 在固定客机分别执行默认测试和五项隔离索引测试，证据 vm-out/text23。新增 overflow_roots_follow_changes_and_pause 覆盖 36 个独立范围、跨根移动、改写、移出、同名目录替换和暂停。

### 正文索引订阅实况
- fulltext::Maintenance::report 按数据库包含目录顺序提供模式、待重试数和修订号。index_daemon 的 Status 可选字段 text 不含文件名和正文，由 main 的 TIMER_TEXT_STATUS 异步读取。renderer 沿用 luma-ui 选项的 Section、ActionRow，过期或缺失报告不声明自动更新。回退点 rollback/text-health23。
- 固定客机 text23：常规 266 项通过；36 根首次测试建立 32 个精细订阅和 4 个信号，混用路径分隔符查询超时。界面 busy.png 逐项更新、待重试数可见。客机磁盘写满，重建和索引命中数断言失败，实际搜索仍返回 3 个结果。Lookup 增加分隔符归一化，另行复测。

### 全卷文件名索引低空间保护
- file-engine/index.rs 在卷重建事务前、每 16384 条、构建名称索引前后检查数据库所在卷，低于 256 MiB 返回 Windows 112。worker.rs 将该错误与 SQLite DiskFull 映射到低空间状态，重试间隔设为 60 秒。luma-files 的 index_daemon 与 renderer 用已有卷状态行展示。检查点之间的外部写入、单条 SQL 的临时增长仍可能耗尽空间，此保护不是硬配额。回退点 rollback/text-space24。
- 固定客机 text25 的 UI 报告 4/4。live.png 显示索引盘不足且正文逐项更新；app.log 记录重建 62，搜索 found=3、index_checks=62。客机结束剩余 161464320 字节。36 根用例已通过新增、改写、跨根移动、移出，随后因客机开机未满 901 秒导致测试中 Instant 减法溢出。改以 last=None 触发周期校对。text26 单测另验拒绝重建后仍能查询原版本。
- text26 已编译和暂存，engine_tests E9BC98BB、files_tests 804AC45C。首次打开数据库或创建写锁遇到磁盘已满也保留重试。客机启动前再次检测到 UnrealEditor，本轮未执行 text26，待复测。text25 通过的界面结果不覆盖首次打开失败后自动恢复。

- 固定客机 text26 已于 13:42 复测，文件引擎 59、文件管理器 266 通过。默认忽略 20 个，另跑 6 个通过。36 个根中 4 个走根级信号，增改、跨根移动、移出各 408–495 ms，周期校对、同名替换和暂停释放通过。低空间拒绝重建后原检查点和原文件搜索有效。未实际扩容验证自动重试。VM 已关机复位。

### 文件名索引的范围与翻页
- worker::query_index 在检索前后经 ntfs::Visibility::search_scope 逐段打开实际目录，拒绝重解析点和非普通路径；索引按祖先 ID 和深度筛选，再分页。目录换身份时旧游标失效，继续逐项校验权限。日志沿用 file-engine 请求耗时。回退点 rollback/text-scope-b6331b2。
- text27 已编译，覆盖 NTFS 混合大小写硬链接目录，模拟大小写同名目录、同前缀相邻目录和分页身份变化。待客机验证。

### 普通目录文件名续页
- apps/luma-files 的 main::send_search 和 engine_worker 共用 search_expr::paged 判断。绝对路径下的单词先用 Browser::search_committed_index，卷状态非就绪、超时或游标失效则在查询线程继续枚举，已交付路径去重。每次 250 项，Ctrl+Enter 只续页；保留原词，OR 等单词按字面搜索。此电脑的跨卷简单查询仍沿用原入口。日志 luma_files::query 只记数量、时间与是否还有下一页。回退点 rollback/name-pages27。
- 文件引擎 SearchFilter::exclude_attributes 在分页前检查选定根以下的祖先和候选项。已打开隐藏根本身不屏蔽全部结果。客机 guestlab/text28.cmd 覆盖目录身份与游标、硬链接目录、属性过滤和续扫去重，GUI 以 record 搜索并跨窗交接，低空间客机不验证完整全卷冷建。

- text28 合并验证 text27 与普通目录续页，文件引擎 61、管理器 266、另跑 6 项均通过，包含真实 NTFS 混合大小写目录。GUI 直接输入 record 后 18/18 通过，运行于隔离环境，验证无常驻索引时的续页。left.png 发现 End 定位的第 500 行被底栏部分遮挡，另行修复。

### 列表键盘定位与末行遮挡
- text28/left.png 中 End 选择第 500 项但名称被状态栏遮挡。crates/luma-ui/src/file_grid.rs 的 FileRows 按窗格可见高度、列头、行高及内边距计算滚动范围和翻页步长，renderer 复用列头及行起点。main::move_keyboard_selection 和 ensure_path_visible_in_pane 共用定位；翻页留一行上下文，远跳只对尾段做惯性过渡，关闭动效直接落位。沿用原键盘日志。回退点 rollback/reveal28。
- guestlab/text29.cmd 增加详情双栏 970×500、紧凑行模式的 PageUp 500→492、PageDown 492→500、Home、End 与跨窗恢复。对照 vm-out/text28/left.png 和 text29 的 left、end、home、pageup 截图。
- text29 脚本误写只读 HOME，修正后以 guestlab/text30.cmd 完整重跑。vm-out/text30/report.log 22/22，home、end、left 截图可见首尾文件。管理器 266、UI 278、Studio 12 通过，管理器默认忽略 16 项中另跑 4 项通过。

### 双 Dock 让位与入场衔接
- 公共库 crates/luma-ui/src/edge_shelf.rs 的 DwellRow::positions 用左侧空间缺口占让位行程的比例计算开始上升的时间。副屏只需略移时两栏同步入场，完全挤满时先横移，收起沿原轨迹返回。shell-host::render_all_docks 与 move_dwell_pair 共用，保留原 280ms、减少动效、独立滚动和极窄同排交替。沿用 LUMA_DEBUG=dock。回退点 rollback/dwell-rise29。
- 固定客机 guestlab/text30.cmd，vm-out/text30/ui_tests.log 中 dwell_row_tests 五项通过，含只差一像素时两栏同时在动、移动中不相交、反向与无动效。shell_tests 120 通过、2 忽略。为单屏布局模拟，双屏不同缩放下的实际画面待验。

### 此电脑普通搜索跨卷续页
- 旧入口在 Ctrl+Enter 时将原词改写为括号表达式，清空结果。现在 shell:ThisPc 普通搜索也走 search_expr::paged，沿用原查询、选择、跨窗恢复和页尾提示。全机范围沿用 roots 的本地固定非云盘，外接或网络路径请在目标目录搜索。回退点 rollback/thispc30。
- engine_worker::merge_name_pages 轮询就绪卷，每卷独立游标，合并每 250 项等待继续。已完成的卷不再枚举，未就绪及中途失败的卷在索引结果之后补扫，按已发路径去重并补足未满页。luma_files::query 仅记录数量。
- guestlab/text31.cmd 已编译并备好。四卷夹具测试三卷轮询、第二页失效和未就绪卷，GUI 用 530 个文件检查此电脑 250/500/530 和原词，回归双栏交接。引擎占用期间未开机，客机执行与真实多卷索引待验。

### 跨卷检索与目录读取隔离
- 引擎守护进程、普通搜索和旧检索回退共用 fixed_drive_letters。通过 GetLogicalDrives 过滤空盘符，先看驱动器类型，再读固定盘标识。搜索无需查容量，云端驱动器与云盘均排除。云盘识别仍依赖 Shell 标签，不能覆盖所有第三方虚拟盘。显式目录可在本目录内继续搜索。回退点 rollback/search-disks31。
- Browser::submit_search 按需启动独立的两条检索线程，队列上限 8，保留原有浏览队列。poll_name_page 每次只等 8ms，最多同时发两卷，超过 2 秒仍未就绪才回退。取消后丢弃请求，由 Request::drop 通知工作线程。沿用 search_committed_index 和 luma_files::query 日志。
- guestlab/text32.cmd 覆盖 text31 及 slow_index_jobs_leave_browsing_available、slow_volume_yields_and_cancel_stops_all_volumes、skip_remote_probes_and_cloud_types。前者用实际队列，其余两项为受控回调。固定客机及真实多卷、断开的网络盘待验。
- text32 合并验收 text31 与隔离队列。固定客机 26/26 GUI 通过，按 Ctrl+A 和 Ctrl+C 核对 250、500、530 条独立路径与未改写原词。engine 62、files 269、ui 278、studio 12 通过，另跑 6 个默认忽略用例通过。含实际检索线程饱和时普通读取可用、四卷模拟及慢卷取消。GUI 使用隔离 APPDATA 的无常驻索引回退。pc500.png 另发现选中仍在、预览被清空。Stop→Reset→Status 已确认关机和基线。

### 搜索加载更多保留预览
- text32/pc500.png 中仍选中 250 项，右侧已回到空提示。此前每批追加会重置预览代次，且此电脑内的选项不会恢复。main::sync_preview_for_active_tab 与直接选中合用请求逻辑，按路径区分磁盘、普通文件和归档。切换搜索词时立即清除失效的选中预览。
- PaneState::apply_search_rows 追加后台已去重的分页结果时保留滚动、主选、阅读位置。SearchResults 只在替换时重新同步预览，沿用 luma_files::query 的数量和代次日志。回退点 rollback/search-preview32。
- 固定客机 vm-out/text33 全部 30 项 GUI 通过。此电脑 250→500→530 的两次追加均保留第一项，first500/pc500 与 first530/pc530 文本区域均有 63 个亮像素，差 0。单测 engine 62、files 270、ui 278、studio 12 通过，默认忽略 20 项中另跑 6 项通过。已关机复位。PDF 翻页和视频续播需要专项验证。

### 搜索预览续页与暂停画面
- 固定客机 read34 测试包缺少 PDFium，read35 按 installer/runtime.sha256 核对 preview-runtime/pdfium.dll 后重跑。双页 PDF 到第二页继续加载 250→500→521，页码和预览代次不变。视频暂停时间仍为 3474ms，但 paused521.png 已空白，时间戳不能证明画面可见。
- 文件管理器主窗口增加 WS_CLIPCHILDREN，避免主窗口重绘覆盖 MCI 子窗口。保持 playback.rs 的布局、遮挡和停止生命周期，使用 luma_ui::media_transport::Layout::video_fit。回退点 rollback/read35。日志仅在客机打开 LUMA_MEDIA_PROBE 与 luma_files::query。
- guestlab/read36.cmd 使用 970×650 窗口，固定 PDF 第二页和 30 秒 128×80 AVI，每组配 520 个同关键词文本。vm-out/read36 暂停续页前后时间均为 3534ms，画面 858 个彩色采样点，缩为 900×600 再恢复仍为 858。播放恢复到 4413ms。
- 扩展 read37 发现独立右键菜单关闭后进度保留但视频帧消失。read38 重绘命令返回成功却没有画面。read39 按位置重新定位仍为空且回退 80ms。read40 移出客户区未能保留画面。以上三种尝试未保留。
- 现对拥有独立 HWND 的浮动菜单由系统负责叠放，不再隐藏视频子窗口。冲突框及窗口内弹层仍需隐藏。guestlab/read41.cmd 已编译备测，检查两次弹出、实际重叠、暂停帧、零时间偏移、缩放恢复、续播和切换文件。引擎重启后固定客机已关机复位。read36 的 15 项结果仅覆盖窗口裁剪改动，独立菜单策略尚待客机复测。真正隐藏子窗口再显示的暂停帧仍有风险。
- read41 实测右键按下即重复发起同一项预览，在独立菜单出现前触发 17ms 的隐藏再显示，仍丢暂停帧。独立窗口策略单独不足以解决问题。对同一窗格同一主选项保留已有预览，其他目标继续更新。read42.cmd 加入 PDF 第二页右键、视频两处右键（含覆盖视频位置）、时间和帧对比。待引擎释放后复测。未覆盖内嵌弹层。
- 最终复测 c342b00 在 vm-out/read42 共 24/24 通过。PDF 第二页右键关闭及 500/521 续页均保留同一页。视频播放中由 1584ms 到 3187ms，暂停续页、两次右键（overlap.png 确认菜单覆盖视频，after_overlap.png 核实复原）均为 3467ms，858 个画面采样点完整。缩放还原、恢复播放至 4394ms、换文件停播均通过。客机已 Stop→Reset→Status 确认为关机基线。专项只覆盖 PDFium 和本地 AVI，内嵌弹层另验。

### 双 Dock 滚动与让位边界
- 沿用 DwellRow 布局。先比较两栏自然宽度与状态区之间的可用宽度，挤满时按整项容量让位并独立滚动。放不下两个最小栏和间距时同排交替，连一栏也放不下时保留副屏原状。紧凑栏最少 92 DIP，详细栏 160 DIP。
- crates/luma-ui/src/edge_shelf.rs 的 DockWheel 由 apps/shell-host/src/main.rs 的 dock_wnd_proc 调用。每 120 单位移动一项，按实际输入累计，反向清余量。跨栏或溢出状态改变后吞掉惯性，连续 220ms 无输入再开始新手势。滚动后重置旧悬浮轨迹与轮换下标。沿用 LUMA_DEBUG=dock，wheel viewport 仅含位置和步数。回退点 rollback/dwell-wheel43。
- cargo test --offline --locked --release -p luma-ui -p shell-host --bins --lib --no-run 编译通过。guestlab/wheel43.cmd 备测 dock_wheel 两项、dwell_row_tests、壳层回归。UnrealEditor 在启动检查中出现，客机未启动，实测与双屏混合 DPI 画面待验。

### 工具栏浮层与视频暂停帧
- 回退点 rollback/toolbar44。移除文件管理器内嵌的视图、排序、更多菜单。FilesRenderer::floating_model 绑定操作、快捷键、勾选和禁用态，按钮按实际命中框定位。公共库 crates/luma-ui/src/file_menu.rs 的 FileMenu::on_screen 处理左右对齐、向上翻转、屏幕限高和滚动。由 sync_floating_ctx_menu 复用独立菜单窗口、动效、键盘、触摸与外部点击关闭，日志沿用 luma_files::menu。
- 固定客机 guestlab/read44.cmd，vm-out/read44 记录 files 271、shell 120、studio 12、ui 281 通过，18 忽略。含 DockWheel 两项、负坐标 96/120/144/192 DPI 工具栏布局和菜单状态绑定。单屏布局测试不能代替真实双屏。
- 970×650 窗口 GUI 39/39。视频暂停 3437ms，独立右键、更多、视图、排序、关闭后画面采样均保留 858 点，继续播放至 4340ms。PDF 第 2 页续页和右键保留。更多右沿 960，视图右沿 784，排序左沿 482，三者顶部 114。End 选末项时 last_more.png 仍有向下箭头，单列处理。未覆盖真正隐藏播放器子窗口的其他模态界面。客机已关机复位。

### 菜单键盘滚动末行
- read44 的 last_more.png 显示末行已获焦，向下箭头仍在。FileMenuLayout::push 计算键盘滚动时计入 2 DIP 行间空白，主菜单与子菜单一致。只改变导航偏移，鼠标命中仍排除行间隙。回退点 rollback/menu-end45。
- guestlab/read45.cmd 已备好，增加更多菜单首屏/End 后箭头蓝色像素对比、主菜单首尾偏移及子菜单末项断言。release 编译通过，UnrealEditor 运行中，客机待复测。沿用 luma_files::menu。
- 固定客机 vm-out/read45：files 271、ui 281、studio 12 通过，16 忽略。主菜单与子菜单末项偏移断言均通过。首屏箭头 27 个蓝色采样点，End 后 0，菜单屏幕坐标不变。扩展此轮的媒体对照后总计 47 PASS、2 FAIL，两个失败都是暂停帧在文件夹选项关闭后消失。

### 内嵌弹层与视频子窗口
- 复现基线 7e4e42a。guestlab/read45.cmd 在 970×650 窗口播放 128×80 AVI，暂停后采样 858 点。客机直接对子窗设空区域再恢复、ShowWindow 隐藏再恢复均保留 858 点。进入更多→文件夹选项后按 Esc 连续两次均为 0 点，位置一直是 3381ms，继续播放至 4305ms 恢复。见 vm-out/read45 的 raw_hide、raw_show、folder1、modal_return1 和 report.log。
- 回退点 rollback/paused-surface46。播放线程用 MCI_DGV_STATUS_HWND 查询解码器窗口并校验本进程与直接父窗口。遮挡期间隐藏子窗口，恢复时再次核对身份并无激活显示，位置未变化不重发 put。无有效窗口时保留 MCI 驱动路径。沿用 luma_ui::media_transport::Layout::video_fit，日志 LUMA_MEDIA_PROBE / luma_files::media 仅记录遮挡模式与位置，不存帧。
- 版本 F862F381，固定客机 guestlab/read46.cmd。vm-out/read46 的 files 271、ui 281、studio 12 通过，16 忽略。GUI 51/51。打开文件夹选项两次，第二次在弹层内缩到 900×600，关闭后恢复至 970×650。两次暂停位置均保持 3275ms，逐次比对 2340 点 diff=0、bleed=0。modal_narrow.png 核实中间尺寸正常。日志两次 paused=true direct=true。
- 同一版本 guestlab/read47.cmd 在 vm-out/read47 扩展到 56/56。暂停保持 3800ms，恢复播放 4841ms，播放中打开选项 7056ms，关闭后 8111ms，点击进度条定位至 22013ms，画面采样仍 858 点，切换到文本后结束。客机已 Stop→Reset→Status，Running False / key-shell-clean。只覆盖 Win10 虚拟机本地 AVI 和文件夹选项，未验证第三方解码器、拒绝窗口查询的 MCI 设备、硬件解码和所有模态框。

### 第三批 · 图库来源掉线与跨窗口更新
- 回退点 rollback/gallery48。workspace::gallery::Sources 保留暂时不可用的本机来源，工作区线程空闲时每 750ms 轮查一个目录及配置文件版本。目录身份复用 fulltext::directory_identity，各调用方保留自己的路径校验。当前识别本机固定盘、可移动盘、光盘和内存盘，排除网络映射与隐藏、脱机和重解析目录。容量很大时变更来源仍会重编目录。
- 来源变更后失效本进程缓存，其他窗口通过配置变化发现来源变化。menu_model 分离 gallery_add 与 gallery_remove，QuickConfig::set_gallery_root 按打开菜单时的意图更新最新配置，重复同一命令不翻转结果。沿用 luma-ui FileMenu、底部 document::Pager 与原有切页动画，来源同步不重播切页动画。RUST_LOG=luma_files::gallery=debug 仅记录来源数和编目量。
- 固定 Win10 客机 guestlab/album49.cmd，777C5306，vm-out/album49。files 272、ui 281、studio 12 通过，17 个默认忽略中另跑 pages_reuse_and_invalidate、large_live_gallery、reconnect_and_replace_gallery_root 三项通过。模拟 10,100 个条目冷编目 81ms，翻页 106ms 得到 10,000 唯一路径，目录替换只扫 100 项，溢出后重建 10,300 项。
- GUI 11/11。518 张 8×8 透明 PNG 验证翻页、增删、末页回退。保持图库页面打开并修改隔离配置，添加来源、移走、恢复、同名替换、删除来源依次 517/516/517/519/516 项，558–1062ms。截图 replacement.png 有 new1–3，source_removed.png 无三项，底栏总数一致。模拟双窗口操作意图用单测，未实际并开两窗口点菜单。掉线用本地目录改名模拟，非真实拔盘。未验证真实高分辨率万图解码、多根长期运行。客机已关机复位。

### 第五批 · 完全接管时的计算器入口与已运行应用
- 回退点 rollback/activate50。CAL 键从 pure_shortcuts 进入 launch_placement::open_calculator。工作线程查询当前账户的 WindowsCalculator 包，有包走统一激活和原有通知重试，无包或查询不可用时只启动一次系统目录的 calc.exe。传统入口仅确认进程创建。
- open_package 在系统返回 0x87B20C15 或 0x80270257 时尝试找回同一应用。icon_extract::matches_package_window 仅接受完整包应用标识，框架窗取唯一内容进程，排除失去响应、隐藏及不适合显示的窗口。两秒内有效，后续启动或鼠标左键操作使请求失效。取消、拒绝访问等错误保留原通知。恢复判定要求前台窗口相同且已退出最小化。沿用 app_activate 可关闭日志，成功为 stage=resumed。
- 不改登录策略，不启动 Explorer。窗口复用不能解决纯壳无应用管理服务时的 UWP 冷启动。无新绘制组件，沿用原通知卡片。
- 固定 Win10 客机 guestlab/activate50.cmd，vm-out/activate50/run.log 两项通过。真实设置窗口最小化后恢复至同一 HWND，错误标识与过期请求未触发恢复。普通桌面下直接调用恢复逻辑，未模拟整套纯壳登录。该机 calculator_registered=Ok(false)，未测现代计算器或物理键。已关机复位。

### 第四批 · Word 页眉、页脚和当前页码

- 回退点 rollback/word51。preview_word::render 完成分页后由 preview_word_margins::draw 在单节 DOCX 系列文档上按首页、奇偶页和普通页关系查找内部部件。复用字体、段落对齐、图片和表格排版以及图片预算。独立限制页边可用高度，越界或解析失败时舍弃对应页眉或页脚，保留正文。只读取包内关系，不执行外部域。日志 RUST_LOG=file_engine::preview::word=debug，记录 margin 类型、页序与变体。
- 普通页眉页脚段落支持简单和复合 PAGE、NUMPAGES、SECTIONPAGES 域，按预览页数生成，支持当前节起始编号、罗马数字等。其他域仅保留已有显示结果。应用仍由 renderer.rs 的侧栏和速览使用 luma-ui 的 document::Pager、SharedAxisAnim，没有新增控件或改变翻页命中区域。
- 固定 Win10 客机 guestlab/word51.cmd 与 vm-out/word51/run.log。两项通过。三页样本对照首页、偶数页、普通页的不同页眉颜色和正文位置，页脚内嵌内容控件的缓存值为 999/888，逐页像素与手写 1/3、2/3、3/3 的参照文档一致。原正文分页、图片、表格和取消测试通过。
- 限制：多节不套用末节页眉页脚，表格内域不重算，浮动图形、复杂制表位、特殊字段开关及实际 Office 印刷分页不保证一致。未在安装 Word 的设备对照打印渲染。

### 第四批 · 工作表按真实行列浏览

- 回退点 rollback/book52。取代前 100 行、40 列、单格 1024 字节限制。XLSX、XLSM、XLSB 流式读取，按原始坐标保存非空值，切换目标时检查取消标识。保留压缩包展开总量 32 MiB 限制，单表最多扫描 1,048,576 条单元格记录，保存 524,288 项或 16 MiB 文本。超出时显示摘录，不承诺重算公式、还原格式或参数无限大。
- crates/luma-ui/src/sheet_grid.rs 的 Grid 按可见范围查询单格，双轴复用 scrollbar::ScrollBar 的命中、拖动、悬停和收起动画。renderer.rs 的 draw_sheet 同时用于侧栏及空格速览，main.rs 的 sheet_input 绑定方向键、Page Up/Down、Home/End、Ctrl+Home/End、Ctrl+C。UI Studio 通过 DemoSheet 使用同一网格。复制 TSV 保持中间空格和空行，转义引号与分隔符，整个矩形超过 16 MiB 时可单独复制选中值。
- RUST_LOG=file_engine::preview::sheet=debug,luma_files::workbook=debug 可查读取量、页序、滚动偏移和选格坐标，不记录内容。验收入口 guestlab/book52.cmd，使用 AX510 和 A510 样本，定位远端、拖动双轴、跨隐藏工作表和复制，另查 XFD1048576 稀疏坐标与复制保护。
- 构建 F444A296。固定 Win10 客机 vm-out/book52/engine_tests.log 与 ui_tests.log 定向 3+2 项通过，覆盖稀疏存储、TSV 转义与空行、隐藏工作表、选格和键盘定位边界。GUI 脚本路径检查已修正，重跑前 UnrealEditor 重启，已关机复位。保留 guestlab/grid52.cmd 仅续测 GUI，不重跑以上用例。未完成真实鼠标拖动、剪贴板与 XLSB 验收。

### 第五批 · 直接应用快捷方式

- 对照 irondes/winrust 的 [应用激活](https://github.com/irondes/winrust/blob/de8f62f60f25a223788ff1ed04c414da57fe912f/plugins/topbar/src/main.rs#L2323-L2361)和[原生设置](https://github.com/irondes/winrust/blob/de8f62f60f25a223788ff1ed04c414da57fe912f/common/src/settings.rs#L115-L190)，其失败路径依赖 Explorer。Luma 保留零 Explorer 约束，不复制临时恢复系统桌面的做法。
- rollback/uwplink54。apps_index::packaged_shortcut 检查本地无参快捷方式的目标是否直接属于 AppsFolder，再用完整包族与清单 ID 激活。launch_placement::open 保留点击屏、失败通知和重试，沿用 app_activate 日志的 stage=shortcut。普通链接与需特殊启动语义的链接仍按原文件打开。无新增 UI。
- 固定 Win10 客机 guestlab/uwp54.cmd 用已安装的系统设置生成实际链接与带参反例。vm-out/uwp54/run.log 两项通过，未启动目标应用。入口解析不能初始化缺失的系统应用管理器，原生纯壳冷启动仍待解决。

### 第五批 · 纯壳激活实验 55

目标是在没有 Explorer、没有 Shell Launcher 的桌面上冷启设置等打包应用。参考 [Nickel 的独立宿主](https://github.com/shortontech/nickel/tree/5f17016f6c281feedef607075aedf5bb7b0abd32/crates/nickel-uwu)。只在实验目录编译，不随产品发布。它需要在桌面窗口未被注册时取得所有权。若后续接入，必须在 Login::from_args 和 prepare_recovery 完成检查后再初始化，退出和故障时结束自有宿主，不放宽登录监护条件。

- 离线检查两份系统模块的 CodeView 与公开符号标识，再按名称匹配控制器、窗口创建、呈现回调和窗口包装四组。Win11 Pro 样本分别为 4/4、2/2、13/13、4/4。Win10 17763 为 3/4、1/2、6/13、0/4。这个检查只覆盖选取的符号，不能保证对象布局、启动和交互正确。
- 实验程序分两个构建。Win11 保留上游自动呈现，17763 采用旧版构建器接口并关闭新版组件过滤和自动呈现。两者只读取匹配的本地符号，无诊断注入模块。两者离线编译通过。17763 后续实验结果见第 65 节。
- 固定客机先确认没有已启动的设置，再正常退出 Explorer。独立进程通过本轮私有目录中的就绪文件报告 PID，另核对桌面所有者。冷启和关窗重开分别核对激活结果、窗口与内容进程对应关系、前台、可见性、响应和连续截图。最后两次采样均需从内容窗口找到至少两个可见可用的交互控件。关闭前复核内容窗口身份。该检查不能代替页面操作验证。若系统回退、仅启动进程或只看到空框，都不能算通过。旧版客机结果不能代替 Win11 验证。商店、计算器、窗口缩放、关闭和二次打开仍需单独验证。

#### Win11 Pro 当前会话试验

用户指定在主机运行。使用同一版本的公开符号离线解析，未切换登录策略，也未启动 Shell Launcher。试验前没有注册桌面所有者，Luma 管理托盘。保留了两个已有的 Explorer 文件 COM 进程，不能外推到零 Explorer 进程登录。实验程序单独运行，仅处理指定应用，未装入日用版。

| 场景 | 实际结果 | 结论 |
| --- | --- | --- |
| 设置冷启动 | 系统接受激活，连续四次看到有响应的前台内容和 24–26 个可用控件，用户也看到了设置 | 可以冷启。宿主退出后曾短暂可见，稍后外框消失，内容被隐藏 |
| 计算器和商店 | 两者激活均成功，分别观察到 30 和 11–21 个可用控件 | 验证了窗口显示。未测计算、购买、安装或键盘 CAL 键 |
| 设置隐藏后再启动宿主 | 新旧进程一度同时存在，窗口关联失败，约 40 秒后返回 0x80040904 | 热恢复失败。保留窗口归属检查，不强配另一个进程的窗口 |
| 设置再次冷启，宿主持续运行 | 激活返回后约 121 秒仍为同一外框和内容窗口，转至后台仍响应，末次检查有 21 个可交互控件 | 支持会话级宿主方案，尚不足以判定上次消失的唯一原因 |

生产接入需管理宿主整个桌面会话的生命周期。不能将成功激活视为应用已可见，也不能在打开后立即关停宿主。实际启动、前台与内容检查分开记账。需进一步验证原窗复用、关闭再开、休眠唤醒和宿主意外退出。

#### 第五批 · 桌面会话宿主 56

- 先前实验结束后，系统设置的外框可响应，但内容窗口一次探测超出 500 毫秒，后续探测未返回成功。仅凭进程 Responding 不能认定页面可用。
- 完全接管登录通过恢复检查后，在 shell-host 的独立子进程中运行兼容模块。混合桌面、已注册桌面、Shell Launcher 不接入。父进程用专属作业对象约束生命周期，子进程先等待启动管道，控制器和消息循环准备好后才在自有窗口标记就绪。25 秒只限制启动。正常退出先关闭管道，请求 STA 释放桌面，之后才恢复原生桌面。异常退出不自动反复重启。
- 通过既有输入日志开关查看 uwp_session 分类的 starting、ready、exit、disabled 和 stop_timeout。保留原始登录和救援入口。暂不支持其他系统文件组合，离线表只对匹配的两个 Win11 x64 模块启用，系统更新后应重新验证。无独立 UI。
- 编译检查 cargo check --offline --locked -p shell-host。cargo test --offline --locked -p nickel-uwu --lib 的 22 项单测通过，独立编译的生命周期单测 1 项通过。尚未验证正式登录、切换和故障回退。先前的限时主机实验不等同于本版已部署或已验收。

#### 第五批 · 首次启动与设置窗口识别 57

- 纯壳菜单、快捷方式、计算器在应用激活工作线程等候当前宿主就绪，最多 8 秒。按完整应用标识合并同一时段未结束的启动请求，保留最后一次点击的位置和第一次请求的进程时间下界。不同应用分开处理，50 秒后允许新请求替换未返回的旧请求。通过 app_activate 的 stage=coalesced 和 stage=host_unavailable 区分重复点击与宿主超时。
- Luma 设置不再凭进程或任意弹窗判断 Windows 设置启动成功。只有连续两次观察到相同外框、相同内容窗口和进程，且两层均可见、能响应，才报告成功。沿用 LUMA_SETTINGS_TRACE。该检查用于启动反馈，不代表之后所有交互正常。
- 主机观察到实验结束后的设置进程仍被列为正在响应。以源码的页面识别逻辑只读复核，两次都未判为可用。独立用例覆盖残留弹窗、换窗、进程变化、同应用合并和跨应用并行。未对旧窗口发出关闭请求。

#### 第五批 · 系统设置请求与回读 59

- 系统设置协议请求最长轮询 6 秒，留出时间确认内容窗口。超过截止时间请求取消，记录 LUMA_SETTINGS_TRACE 的 protocol_timeout，直接返回当前页面重试提示。只在明确失败且 Windows 桌面持有 Shell 时保留协议回退。系统取消是尽力请求，不能保证第三方组件或同步系统调用立即返回。
- 验证时分别检查同步拒绝、正常接受、长时间未返回三类结果。长请求到期后不应重复发出 URI。启动成功仍需两个连续的内容窗口响应样本，页面滚动与切换需在实际纯壳登录后独立检查。

#### 第五批 · 云文件下载与取消 60

- 文件右键用 luma-ui 的 FileMenu 提供“立即下载”。下载只取回数据，不设置长期固定。只对同步完成的云文件提供下载和释放，普通文件与云文件混选时隐藏命令。文件状态在操作前按句柄重新核对。
- 每个窗口一次云操作。通过工具栏“…”菜单可查看处理数量、请求取消。下载等待超过 15 秒时注明仍在等待云盘响应。关闭窗口也会请求取消。内核返回之前保持异步请求和句柄存活。已经成功的项目不回滚。Ctrl+Shift+J 在现有操作记录中显示失败原因、等待同步、跳过、中止、未开始的项目。
- 释放空间先请求同步应用取消固定。仅当文件已同步且联机可用、取消固定已确认、驻留数据与修改数据都为零时标记完成。无法确认时提示等待同步。日志沿用 luma_files::cloud，记录阶段、状态码和数量，不写文件名。
- 固定客机 vm-out/cloud60，文件管理器常规测试 271 项通过，17 项忽略。另跑离线 cloud_guest_roundtrip，通过 Windows 官方占位接口注册隔离目录，离线下载报告需要启动同步应用，保留状态切换后核对本地数据。未接入真实云盘账户。
- 客机 vm-out/cloud61 使用启用 CorrelationVector 的测试构建，常规 cloud 筛选 6 项通过，隔离项另跑 1 项通过。重跑时在固定客机设置 LUMA_CLOUD_VM 为脚本 PID、LUMA_OPS_LAB 为 C:\cloud-<PID>，运行 luma_files_tests.exe --ignored --test-threads=1 --nocapture cloud_guest_roundtrip。以 Rust 日志的 test result 为准，PowerShell 限时脚本的 exit 字段为空。
- 样本注册受控的 CfConnectSyncRoot 回调。第一笔实际 FETCH_DATA 发出后请求取消，返回 Stopped，目录枚举仍为联机。第二笔由 CfExecute 提交 8192 字节，返回 Complete，读回未固定、本机可用、同步完成，文件内容逐字节匹配。未覆盖真实提供程序长时网络、主动回收已下载数据、目录递归及 GUI 手感。

#### 第五批 · 地址栏与共享路径 62

- 地址栏路径展开与元数据读取转入独立线程。UNC 与盘符路径分别最多 4 笔未返回请求。编辑、取消、切换窗格或后续提交后，迟到结果无权打开文件或导航。超过 700 毫秒用既有状态栏动效提示 Esc，8 秒后允许 Enter 重试。取消只丢弃结果，正在进行的系统调用仍占名额直到返回。
- main.rs 绑定既有地址输入框、提示与错误抖动，未新增自绘控件。按错误码区分权限、网络不可达、共享名、设备、登录和不存在，沿用 LUMA_LOCATION_PROBE 与 luma_files::address。普通调试日志只记录序号或错误码。
- guestlab/address62.cmd → vm-out/address62，5 个地址测试通过。客机实测中文目录、真实 VMware UNC 共享、错误输入保留，2 秒延迟取消后 apply=0，连续提交仅最新一次 apply=1，9.8 秒延迟超时后旧结果 apply=0，Enter 可再提交。等待时间用 LUMA_TEST_ADDRESS_DELAY_MS 模拟。未实测断网 SMB、域登录、目录成功解析后的全部枚举耗时。

#### 第五批 · 网络发现 63

- 网络视图由独立线程枚举 Windows Shell 返回的网络项目，去掉逐台读取文件属性。8 秒后提示可重试或直接输入路径，最多两次未结束的系统枚举；视图切换检查请求代号，回收站元数据流程保持原样。调试用 luma_files::network，只记请求代号、数量和成功状态。
- 地址栏超时后保持当前编辑文本，下一次编辑前抑制自动建议重新弹出。使用既有 luma-ui 输入和提示控件。
- release 编译通过，固定客机 guestlab/net63.cmd，vm-out/net63/tests.log 常规 274 项通过，17 项忽略。包含隔离超时与第二笔重试。network.png 是无设备空列表，可返回本地目录。timeout.png 确认建议栏未重新弹出，日志显示迟到结果未应用。发现窄窗下空列表文案被裁切，随后缩为“未发现设备，按 F5 刷新”，新文案未重拍。未验证真实 SMB 服务器及发现服务关闭时的差异。

#### 第五批 · 打包应用窗口确认 64

- 受管宿主下，设置、计算器、商店在系统返回激活结果后最多额外等 6 秒，连续两次确认前台窗口与实际内容的进程、线程、包身份、尺寸及消息响应。框架窗口必须包含应用的 CoreWindow。只有目标、用户操作序号仍匹配时才上报超时，用户已切走不抢焦点。日志为 app_activate 下的 window_unconfirmed、window_superseded。复用 activation.rs 的通知与重试按钮，无新增控件。
- guestlab/act64.cmd 在正常 Win10 桌面启动 Windows 设置，vm-out/act64 三项通过。真实窗口恢复、最小化时拒绝、错误 PID 和计算器标识拒绝、再次恢复且获得前台。尚未验证当前 Win11 纯壳的实际启动、商店与计算器。窗口能响应 WM_NULL 不代表具体设置页面操作已验证。6 秒观察期也不限制 Windows 激活接口本身的耗时。

#### 第五批 · Win10 17763 独立宿主对照 65

- 独立实验，未部署。固定客机先用正常桌面复核 Windows 设置的内容窗口和还原，再回到干净快照。通过系统托盘菜单退出 Explorer 并确认 GetShellWindow 为空。
- vm-out/uwp55 的首份实验程序对旧系统传入空视图句柄，在 SetShellWindowEx 返回错误 1400。仅在实验构建把视图改为本进程同一窗口，重置后再跑 guestlab/uwp65.cmd。
- vm-out/uwp65/host.log 证实 SetShellWindowEx 成功且桌面所有者是测试进程，CreateController 返回成功。最后阶段为控制器启动，failed.png 显示 Unknown Hard Error，report.log 在 42 秒仍未收到就绪信号。未激活设置、未进行关窗重开，不能判为兼容。没有修改产品支持的系统版本。该结果不适用于 Win11 的已匹配版本。

### 66. 完全接管下的应用启动等待和重试

- 受管启动和设置、商店、计算器共用同应用请求合并。Windows 激活调用单独等待最多 8 秒，宿主就绪和内容窗口检测另计。超时不取消 Windows 已接收的请求。底层调用退出前保留该应用的占位，同时最多 8 个，拒绝重复派发。迟到结果不再触发 Luma 跟踪或通知，进入 WinRT 备用启动前检查期限。
- 横幅和通知中心的本地启动失败卡片按原始 ID、版本和来源复核，重试走 launch_placement::open。打开 Luma 设置的独立入口保留。输入日志 app_activate 下可查 notification_retry、coalesced、failed 和 HRESULT。
- cargo test --offline --locked --release -p shell-host --no-run 已编译。固定客机待跑 guestlab/act66.cmd，检查 vm-out/act66 中 activation、launch_placement 与实际设置恢复。需额外验证两处重试交互和 Win11 完全接管下的冷启、重开及超时。不可凭编译判断 Windows 设置可用。

### 日用五批进度账 · 2026-12-27 追加效率改进

按 Win10 常用命令直接可达、Luma UI 统一反馈设计。保留实用扩展和多级业务菜单。原五批 17 个方向（3+3+3+4+4），以下八项单独计数。源码、客机交互和日用替换分列。0d06cdb 已移除显示更多选项及强制每 24 项分页，未换主机版本。

|编号|用户操作与完成条件|进度|
|---|---|---|
|效率 01|文件右键只出现一组剪切、复制、重命名、删除，保留多选、标记和快捷键|单文件客机核对通过，多选实图待验|
|效率 02|普通右键直接包含可用经典及现代扩展，按动词去重，Shift 仅增加扩展动词，执行目标不漂移|已统一助手与命令来源，冷开 Shift 静态重复项复验通过，真实打包扩展待验|
|效率 03|常用命令就近展示，窄窗按优先级收纳，保证文字、热区和键盘焦点同步|已迁移到共用组件，宽窄窗口已验，优先级和收纳互斥单测通过|
|效率 04|撤销与重做直接上工具栏，显示动作名称、可用状态与快捷键|客机粘贴文件撤销和重做实测通过|
|效率 05|此电脑直接添加网络位置、映射和断开网络驱动器，普通目录不挤占空间|此电脑三入口已显示，真实网络操作未测|
|效率 06|工具栏提供明确文件夹选项入口，能看到当前模板和设置范围|客机直接打开常规页通过，模板范围待复核|
|效率 07|详细信息与预览并列，可直接切换并保持正确选中反馈|预览和详情直接互切实测通过|
|效率 08|按实际使用场景逐项替换系统设置跳转，先覆盖文件和设备设置，外调明确标注并保留失败恢复|打印队列迁入 Luma，驱动偏好仍外调。完全接管下的应用激活未闭环|

### 67. Windows 设置复用与第 66 项回归

- 无参数设置入口先按应用身份和内容响应查找原窗口。最小化恢复允许前台与内容异步就绪。输入过期不再继续恢复。独立 URI、多实例计算器不走这条路径。日志 app_activate 下记录 settings_reused、restore_unconfirmed。
- Win10 17763 普通桌面，guestlab/act67.cmd 首轮真实窗口误判失败。改为恢复期间连续观察后，guestlab/act67b.cmd 与 vm-out/act67b 实测 4+8+1 通过，含慢调用占位、卡片版本、过期点击拒绝、原 HWND 恢复和内容响应。仅一次恢复成功，不据此宣称 Win11 独立桌面重开或通知点击已经通过。

### 68. 效率 01 与五批未结项

- 文件管理器 renderer.rs 的 file_menu_model 对普通项目使用 luma-ui FileMenu 的无快捷栏布局，驱动器保留原宽。crates/luma-ui/src/file_menu.rs 按真实头部高度定位标记，避免占用第一条命令热区。复用原行点击、键盘、动画与 luma_files::menu 日志。guestlab/files68.cmd 待在无 UE 时执行，另需核对单选、多选和狭小工作区实际截图。
- 第一批，标签交接、会话撤销、预览播放生命周期。仍需核对异常中断、混合 DPI、合并目录及覆盖的恢复边界。没有跨启动保留普通撤销记录的需求。
- 第二批，桌面滚轮、公共动效反向、控制中心状态。实际触控板、真实无线设备切换、跨屏动效仍缺使用验证。
- 第三批，正文、索引管理、图库。长时增量维护、大图库实测和扫描型 PDF 正文覆盖仍有边界。
- 第四批，ZIP 写回、播放、属性、专业格式。静态排版与 Office 的差异、复杂媒体和格式专属属性仍需核对。
- 第五批，完全接管激活、云盘、便携设备、网络共享。独立 Win11 无 Explorer 下实际交互、真实提供程序、手机断连和跨机共享权限未闭环。

### 69. 日用工具栏与文件菜单

- crates/luma-ui/src/toolbar.rs 的 command_slots、draw_command_slot、workspace_widths 负责分组折叠、统一热区、悬停打光、按下反馈、焦点与空间分配。apps/luma-files/src/renderer.rs 的 file_commands 提供业务命令，floating_model 收纳放不下的按钮，main.rs 复用 dispatch_hit_target 和已有操作。保留通用点击反馈和菜单展开方向。窗口小于 820 时也能使用右侧窗格，空间不足时暂让出侧栏，偏好值不变。
- 固定 Win10 客机 guestlab/files69.cmd，vm-out/files69/file_menu.log 20 通过，menu_model.log 19 通过。normal、narrow、more 为 986、744 宽和收纳菜单。folder、detail、preview、pc 分别核对文件夹选项、详情、预览与此电脑。item.png 点到空白，只作背景菜单参照。补测 files69b.cmd 使用同轮目录，real-item.png 单文件无重复快捷栏且标记在首项之上。more.log 确认外部粘贴样本后按工具栏撤销和重做，目标存在状态依次为真、假、真。未动主机。
- 截图复核后把复制与粘贴排在重命名和删除前，按剪贴板公布的文件格式更新工具栏可用性，并补中文复制文件路径的内置动词别名，未知第三方动词保留。上述末次调整不在 39 项结果中。真实共享操作、不同 DPI 和多选菜单仍需验证。客机已关机复位。

### 70–72. 效率 02，普通菜单与 Shift 扩展

- apps/luma-files/src/main.rs 在打开菜单时确定是否请求扩展动词，连同会话传给排队、查询和结果读取。Shift+F10 走普通 Shell 查询，Shift+右键增加扩展动词。shell_ext.rs 取消跨窗口的全局按键状态，普通预热、Shift 查询独立缓存。两个入口复用常驻助手的 visit_selection，单选保留打包命令，多选仍只执行能接收整组选中项的处理程序。助手协议与互斥量升至 v2，避免旧进程忽略 extended 参数。原 luma_files::menu 日志的 menu query 记录来源、extended 和数量。展示仍由 luma-ui FileMenu 完成。
- guestlab/menu70.cmd 旧脚本按固定序号误点创建快捷方式，污染后续行号，未计入通过。另发现系统动词 CopyPath 与 CopyAsPath 均表示复制路径。按命令标识定位并修复实时菜单别名后，用独立复位客机 guestlab/menu71.cmd。vm-out/menu71/unit.txt 中 24 passed，含第 69 项工具栏、缓存分离、未知同名动词保留。report.log 的 rust 行因 PowerShell 进程退出码为空标为失败，保留原记录。普通菜单无重复项和 Shift 专用项，Shift 点击实际写入正确样本标记，再开普通无泄漏。25 和 49 个扩展在同一级滚动至尾部创建对应快捷方式成功。五次首帧 7933、5348、4291、6895、3806 微秒，Shift 助手查询补齐 39 毫秒。样本量不足以判断所有应用的速度。
- 同轮 Shift 初始注册表命令仍多一项复制文件路径，ext_total=4，助手返回 3。已在静态扫描过滤 CopyPath 和 CopyAsPath，guestlab/menu72.cmd 已在固定客机复测，vm-out/menu72 的 24 项单测及 15 项场景通过。Shift ext_total=3，普通菜单 2，25 与 49 项均在同级滚至末项并执行成功。未实测 Win11 打包扩展、真实多选第三方程序和长时无响应助手。无主机部署。


### 73. 效率 08 与日用交付边界

- apps/luma-settings/src/win_app/targets.rs 有 55 个 ms-settings 目标映射，含重复 URI、备用和用户主动打开 Windows 的入口。不能据此认定缺 55 个功能。优先处理没有本地操作且失去 Explorer 后阻塞日常使用的入口，保留主动打开系统设置与驱动专用页。
- 打印机卡片的队列按钮从 PrintUI /o 转到 PrintQueue 子页。win_app/navigation.rs 和 panels.rs 复用原页面导航、转场及刷新，win_app/printers.rs 使用共享设置行和按钮。platform-win32/src/printers.rs 在工作线程读取队列、核对任务身份、暂停、继续或取消。取消时原位置变为保留，避免连点误删。设备调用无强制超时，网络打印服务无响应时队列读取仍可能等待。回退点 rollback/settings73。
- 共用组件 crates/luma-ui/src/control_panel 由 apps/luma-settings/src/win_app/view.rs 调用。release 构建和两套测试编译通过。队列交互及新增测试未跑，guestlab/queue73.cmd 启动前检测到 UnrealEditor，停止并复位客机。未部署。

### 74–75. 第五批 · 设置前台校验和无桌面冷启动对照

- apps/luma-settings/src/win_app/system_launch.rs 仅承认前台、可见、有客户区、可响应且内容身份连续一致的系统设置页。无 Explorer 时仅首页明确拒绝且请求窗口仍为前台才尝试应用激活，超时、切走、指定子页不重投。首页调用未返回期间避免堆积。LUMA_SETTINGS_TRACE=1 输出 root_activation 和失败 HRESULT。沿用原 luma-ui control_panel 页面和反馈。回退点 rollback/activation74。
- 固定 Win10 17763 客机 guestlab/queue73.cmd，vm-out/queue73。设置 6 项、打印平台 1 项通过。普通桌面单独调用备用应用激活路径，2.01 秒前台可响应，root74.png。printers.png 点击 Microsoft Print to PDF 队列进入 queue.png，实测空队列。截图发现刷新重复，移除行内刷新，保留顶栏和 F5。调整后单测通过，未重拍。未实际暂停、恢复、删除打印任务。
- 复位后 guestlab/root75.cmd，vm-out/root75。常规 6 项通过。确认无已有 SystemSettings，原生退出 Explorer 后 shell=0x0、explorer=False。直接调用同一应用激活路径失败，0.44 秒返回 0x87B20C15。只说明无桌面所有者时此路径不足，既有 pureact 的 Luma 桌面所有者场景也曾返回相同错误。未实测 Win11 受管宿主、商店、计算器，也未证明指定 URI 打开了准确子页。后续聚焦独立宿主的就绪和生命周期，勿反复改用同一应用入口。客机关机复位完成，未部署。

### 76. 第五批 · 独立宿主就绪时序

- vendor/nickel-uwu/src/lib.rs 在消息循环处理第一次定时器且 presenter.tick 返回后，复核退出信号及桌面所有者再发布就绪。apps/shell-host/src/uwp_session.rs 将 PID 与启动时间一起记录，校验同一 HWND 的所有者和就绪标记。启动中的请求共享宿主自启动起 25 秒期限，原为各等 8 秒。启动慢时等待可能增加，消息循环不参与等待。已就绪直接通过，未就绪退出记录 uwp_session 下的 activation_wait_ended。未改变支持的 Windows 版本、登录和恢复策略。回退点 rollback/uwp76。
- 固定 Win10 客机 guestlab/act76.cmd，vm-out/act76。生命周期 2、请求合并与超时 3、nickel 22 项单测通过。未运行受限于 Win11 版本的真实宿主，不能据此判定独立登录可以激活 UWP。未部署。

### 77. 日用右键与第三批卷索引空间

- apps/luma-files/src/shell_ext.rs 的 CtxScheduler 共享缓存与同目标请求，点击和后台预热分开取任务，分别使用独立管道、互斥体及助手 STA。两者仍各自空闲退出。同一目标已在预热时保留单次查询，故慢处理程序本身仍可能晚到。沿用 luma_files::menu，menu query 增加 lane、queued_us、query_us、total_us、received，不写入路径。未更改菜单组件和布局。
- crates/file-engine/src/index.rs 和 worker.rs 只在卷索引写入连接设置 8 MiB journal_size_limit。写入线程首轮、重建提交后及轮询间隔至少 60 秒检查物理日志超过保留量时，交由 SQLite 执行 wal_checkpoint(TRUNCATE)。不等待读者释放锁，忙时留给下轮，不截断文件句柄。日志用原 tracing 的 index WAL 分类。上限针对重置后，非正在使用的事务硬上限。不做 VACUUM，不主动清理离线卷，不涉及操作历史和正文索引。
- 只读采样约 14.04 GiB，主库 7.376、WAL 6.656、共享内存 0.007。多次采样总数不变，部分有效帧数变化。离线盘与盘符变更占用已包含在统计内。旧库未改动，未在主机部署。回退点 rollback/menu77。
- 本轮 release 文件管理器、文件管理器与引擎测试包编译通过。guestlab/menu77.cmd 已备，目标覆盖持有读事务、释放后回收、校验一致性与慢预热隔离。UnrealEditor 运行中，未启动客机，以上运行结果待验。

### 78. 第三批 · 卷索引空间明细

- apps/luma-files/src/index_storage.rs 只读取本地索引目录的文件元数据。严格匹配 mft-单个字母.db、-wal、-shm，不合并操作历史、锁文件和独立正文库。统计文件逻辑长度，非占用簇数，也非可回收估计。读取不全时标记已统计。后台 files-index-overview 和 files-text-status 返回快照，luma_files::index 的 volume storage 日志仅记录总量、日志字节及完整性。
- 文件夹选项的索引页通过 apps/luma-files/src/renderer.rs 绑定 crates/luma-ui/src/preference_group.rs 中的 StorageRow。沿用原视口裁剪、滚动、主题和页面动效。共同标尺为占用最大的单卷，强调色为主库和共享内存，灰色为日志。盘符缺失单独标离线，盘符可见但服务无记录标未跟踪或服务离线，均不自动删除。仅凭盘符不能判定原卷已回归，此页不提供按盘符删除。后续空间整理须基于完整卷身份和写锁确认。
- 回退点 rollback/index78。guestlab/index78.cmd 仅在固定客机运行，隔离目录中模拟缺失盘及主库、日志、共享内存，检查汇总、窄窗口末行、状态刷新和卷信息。另有 guestlab/menu77.cmd 验证索引读事务与后台日志收缩。未在主机执行任何索引整理。

- 第 77 项补验。vm-out/menu77/wal.txt、wal.err 验证读者持有旧快照时保留 12693752 字节，读者释放后收缩为 0，新检查点和样本数据可读且 quick_check 正常。4 项索引与硬链接单测通过。阻塞预热助手管道时由另一进程 313 ms 返回 25 项且预热随后恢复。首轮脚本重复复制测试文件被拒，移除重复复制后用 menu77b.cmd 接续同一客机样本，文件管理器 26 项测试通过，实际 Shift 和 25、49 项菜单均可执行到末项。5 次首帧 12.5–34.7 ms，Shift 请求排队 6.5 ms，查询 343 ms。未验证任意第三方处理程序或同一文件慢查询的完成时间。
- 第 78 项客机实测。vm-out/index78/ui 的界面与统计 3 项单测通过，显示总计 6.5 MiB，日志 2.0 MiB，主库 4.5 MiB，共享内存 32 KiB。首次窄窗脚本仍点原位置，落到右键菜单页，many 结果未计入。修正后 index78b.cmd 的 narrow/bottom.png 显示 778 × 665 窗口中十个离线样本可滚动到 Z 盘及底部操作，未遮挡。客机已关机、复位，未部署。

### 副屏居中与桌面收起（2026-12-27）
- DwellRow::new 优先给副屏保留自然宽度。临时栏按左侧空位加短行程分配，排不下的图标独立滚动。DwellRow::positions 只推开缺口，临时栏沿固定竖线入场。render_all_docks 和 move_dwell_pair 共用。保留极窄交替与中途反向。
- 桌面文件夹关闭前记录动画状态，末帧跳过悬停限帧并清除旧图标缓存。LUMA_DEBUG 的 desktop 分类记录 folder_close restore_grid，dock 分类记录 dwell open、viewport。
- 回退点 rollback/dwell-local-center-805396c。复测 dwell_row_tests、dock_dwell::、desktop_grid::、folder_click::。外部点击关闭后不动鼠标，原图标应恢复。副屏底部停留后检查本地栏始终贴底、左侧够宽时位置不变。

### 81. 第五批 · 纯壳应用宿主恢复
- shell-host 的 Supervisor 在独立线程监视随桌面启动的 UWP 宿主。仅已就绪后失效且没有其他桌面所有者时可恢复，两次等待为 500 和 2000 毫秒。连续稳定运行五分钟后重置次数。启动未就绪、其他桌面接手、退出时停止。沿用 uwp_session 事件 recovery_wait、recovery_stopped，不记录应用名或启动参数。
- launch_placement 按宿主启动时间区分激活请求。等待恢复时新点击可等候，仍共用 25 秒启动期限。旧请求不在新宿主上重放，旧结果不能移除新的同名请求。未修改登录策略或兼容的 Windows 版本。
- 回退点 rollback/uwp-recovery81。release 构建和测试程序编译通过。guestlab/act81.cmd 已备，测试通过启动管道与作业对象运行隔离子进程，模拟注册状态及桌面归属，另覆盖请求合并与超时。UnrealEditor 运行中，未启动客机，未实测 Win11 商店、设置和计算器，未部署。

### 82. 第五批 · 网络共享读取
- 回退点 rollback/unc-read82。file-engine 的 Browser 按 UNC 或扩展 UNC 前缀分流，首次访问创建两条读取线程，最多排队 8 个请求。覆盖目录解析、共享短名展开、目录分页、文件目标解析。盘符形式的映射网络驱动器暂不分流。
- luma-files 的 share_read::Load 由 engine_worker 每轮最多取一页，等待中按 16ms 唤醒或提前响应命令。共享首屏最多 40 项，后续每页 1000 项。解析、首屏、后续页分别限时 8、20、10 秒。请求丢弃会协作取消，无法打断正在内核中等待的调用。中途失败保留已收到的行，提示重试。共享不直接展示旧目录缓存。
- 沿用原 luma-ui 列表、加载和导航动效。luma_files::network 记录阶段、代号、耗时和完成状态。固定客机脚本 guestlab/unc82.cmd 含真实 VMware UNC 65 文件、两路阻塞与本地并行、地址与激活请求回归。
- vm-out/act81/uwp_session__.log 记录 4 项通过、1 个管道子夹具按设计由父测试单独启动。旧脚本错误读取 PowerShell 子进程退出码，第二组未运行，已将脚本更换为直接读取原生退出码。

### 83. 第五批 · 映射网络盘
- 基于 377b374。Browser::is_share_path 由 engine_worker 的 Navigate、load_pane 及 Browser 共用。用 QueryDosDeviceW 查询本次盘符绑定，仅检查多字符串当前目标，识别 MUP、LanmanRedirector、WebDAV、Hgfs、VBoxMiniRdr 和直接指向 UNC 的目标。未识别提供程序、嵌套替代盘和查询失败沿用本地队列。没有更改主机映射或登录设置。
- 单测 share_queue_tests::mapped_drive_uses_only_current_redirector 覆盖旧映射残留与相似设备名。真实 SMB、断线重连、混合映射和域环境仍待验。回退点 rollback/mapped83。

### 84. 共享目录定位与可见区域
- 固定客机 vm-out/unc82/run2.log，13 项通过。应用请求合并 4 项，队列与映射 2 项，VMware UNC 实际读取 65 项（取消重开、首屏 40、余页 25、无重名、定位目标与订阅）1 项，地址和发现回归 6 项。首轮 run.log 因 PowerShell 对窗口程序未捕获输出中止，复跑改为显式读取标准输出、错误和退出码。
- 9409dab 实机界面证据 vm-out/map83。临时 Z 盘共享目标 Device/hgfs，mapped.png 中已选 item-045.txt 并显示内容，local.png 切回本地，unc.png 重新显示 65 项。fil_mapped.log 记录两次网络完成。mapped.png 目标行下半部被状态栏裁掉，不能按完整体验通过。
- 修复由 crates/luma-ui/src/toolbar.rs 提供统一工作区边界与窗格宽高。apps/luma-files/src/renderer.rs 绘制和 main.rs 的 grid_viewport 共用，reflow_revealed_file 仅在定位后选中未变、未滚动且可见尺寸变化时校正。沿用 LUMA_LOCATION_PROBE。回退点 rollback/reveal84。guestlab/map84.cmd 备测缩放前后与切换，非真实 SMB。
- 00bd683 客机 vm-out/map84。mapped.png、shorter.png 对比，996×705 和 888×562 的双栏均完整显示第 45 项，选中行距底栏约 8 px，预览保留。manual.png 仍为第 45 项，不能证明 Ctrl+Home 手动滚动。地址日志有本地与 UNC 两次切换。ui.log 两项目标及另外两个同名过滤命中项均通过。report.log 末尾报错源于脚本断言恰好 2 项，已改为查具体名称。客机关机复位。

### 85. 第五批 · 设备传输中断回执
- 回退点 rollback/portable85。file-engine 的 portable_batch 同时保留整批结果和逐项回调。明确取消、返回错误码和无法确认中止状态分别处理。整批有异常但全部条目都报成功时仍按未确认处理。逐项成功和失败并存时不改写原回执。
- luma-files 的 portable::interruption_reason 与 transfer_report::device_failure 供完成提示、最近操作和复制报告使用，复用 luma-ui 的 LumaDialog::open_report。沿用 luma_files::portable 调试日志，仅记录中断类型和数量。未知落盘状态不自动清理或重试，尤其不自动重试永久删除。
- guestlab/portable85.cmd 备测中断分类、真实 Shell 复制与文件独占、设备报告和第 84 项两条定位测试。物理 MTP 拔线、设备端残留、厂商驱动回报差异待实测。

### 86. 第五批 · 便携设备读取隔离
- 回退点 rollback/portable86。设备枚举、设备目录行转换及传输前校验使用独立的两线程读池，最多再排 8 个请求。设备页不再占用图库工作线程。每个窗格保留当前请求，切换、搜索或关标签时释放，超时后可刷新。取消无法强制终止驱动正在执行的 COM 调用。沿用 luma_files::portable 日志记录数量、耗时与失败状态。
- 固定 Win10 客机 guestlab/portable85.cmd，vm-out/portable85 的 run.log 完成。5 项队列和回执，1 项真实 Shell 本地样本复制，6 项设备与报告，2 项定位，1 项此电脑入口重开，共 15 项通过。两条模拟阻塞任务同时运行时本地读取及共享队列探针成功；真实样本第二项独占，第一项成功，第二项及整批同时记录 0x80270027。入口四次取消后第 5 次重新读取，设备数为零。未接入真实 MTP，不证明实际拔线、重连或驱动阻塞恢复。
- 补录第 81 项 vm-out/act81/uwp_session__.log 中 4 项通过，模拟注册与桌面归属。未验证真实 Win11 商店、计算器和设置持续可交互。

### 87. 第五批 · 兼容宿主恢复后同一应用再次启动
- 只读核对当次主机会话。GetShellWindow 归属 Luma 子进程 93396，自有就绪标记为 1。两个 Explorer 进程命令行都有 factory 和 Embedding 标志。不能因存在 Explorer 进程推断它接管桌面，也不能据此声称零 Explorer 常驻。
- 回退点 rollback/activation87。原先请求合并区分宿主代次，但实际 COM 并发名额按应用标识独占，旧宿主的挂起调用会拦新点击。pending::bounded 改用应用和宿主代次组合，仍有 8 个总名额。旧调用结束只释放自己的名额。不会自动重投，已进入系统的调用无法强制撤回。
- launch_placement 在启动、窗口确认及接收结果时核对宿主。platform-win32 的 activate_packaged_guarded 在创建激活管理器后、备用应用入口查询与真正派发前再次核对。沿用 app_activate 日志，过期记录 host_changed_during_activation。未修改登录、自启或现有通知外观。
- guestlab/act87.cmd。初轮客机启动后 UE 重新运行，为避让已关机复位，未取得结果。真实 Win11 宿主异常恢复、商店和计算器多次启动未验。
- 两个 release 测试程序已编译，放在 guestlab/act87。主机没有执行用例，未部署。
- 00893bb 复跑。UE 退出后固定 Win10 客机 vm-out/act87/run.log 完成。启动与通知 14 项，平台检查 2 项，真实设置窗口还原 1 项通过。旧 COM 占位由通道阻塞模拟。真实设置在原生桌面下最小化后约 58 ms 恢复，前台句柄一致、可响应。客机无计算器包。未实测无 Explorer 的 Win11 环境。已关机复位。

### 89. 大图标缩略图的按压反馈
- 回退点 rollback/thumbnail89。luma-ui::file_grid::FileGrid::draw 对缩略图固定图像和命中位置。文件管理器 main.rs 绑定按下、释放及取消，state.rs 的 step_ui_anims 推进公共 HoverDeck，renderer.rs 按窗格和行传入 press_amount。原有选中框、微光和点击晕染沿用。普通图标升降也改为连续值。
- 固定 Win10 客机，vm-out/thumb89/measure.txt。将主机在用程序复制到客机运行，第一张图片顶部空闲 142、悬停 141、按住 143、松开 141、移走 142。原脚本第二次替换客机文件遇占用，未计入。复位后 guestlab/verify89.cmd 独立运行修复版，15 张采样中图像 x=229..324、y=142..213 均与静止时相同。卡片底色采样 B 通道按下 51→54→65→82→83，松开进入选中后 109→100→96→92→90。未部署。

### 88. 从通知打开打包应用
- 回退点 rollback/notification88。通知与常规入口共用 dispatch_package，使用原通知倒计时、存活凭证与发起时宿主代次。设置、商店、计算器须核实前台内容。沿用 notif 的 open_stale 和打开失败反馈。已派发的 Windows 操作不能保证撤回。
- vm-out/act88，19 项通过，Win10 原生桌面从通知处理入口冷启真实设置约 779 ms。首次随即最小化后 resume_guest_settings 在 2.2 ms 返回失败；同一客机再由通知入口打开约 332 ms，原窗口还原约 111 ms。间歇失败仍需追踪，不能视为已解决。未实测整组通知交互及 Win11 无 Explorer。未部署。

### 90. 第五批 · 系统设置原窗还原
- a7af1f5 在最小化前记录已确认的设置外框和内容窗口。还原前检查身份，恢复后等待连续前台采样一致。固定 Win10 客机原生桌面 vm-out/act90c 日志显示通知冷启、热启、首页与显示页分别八次还原通过。缺少最后的 restored.png，不能确认最后画面。此测试有 Explorer。

### 91. 第五批 · 纯壳启动顺序
- 基线 a7af1f5。vm-out/act91/report.log 记录 Explorer 已退出，系统桌面句柄与接收最小化消息的窗口相同。shell-input.log 记录宿主退出码 2、原生设置激活失败 0x87B20C15。cold.png 显示重试及打开 Luma 设置。旧版退出码无法区分作业、管道或桌面归属，不能据此判定唯一根因。
- 子进程收到管道信号后才检查作业，再检查桌面归属。输入日志 uwp_session 分别记录 startup_pipe_invalid、startup_no_job、startup_owner。最小化接收窗口延后登记到宿主就绪或退出，由原有消息循环检查，接管关闭可取消。minimize 的 taskman_deferred 记录登记前后句柄。
- shell-host release 构建及测试编译通过。客机已关机还原，UE 运行期间未重新启动。待通过 guestlab/act91.cmd 验证启动管道、登记顺序、Dock 点击和失败回退，结果目录 vm-out/act92。仅 Win11 匹配组件启用原生宿主。Win10 客机回退成功也不能算原生设置启动通过。
- 复测 vm-out/act92。首次脚本未取得子进程退出码，改为直接读取 Process 后重跑，宿主 6 项通过，管道夹具由父测试调用。退出 Explorer 后桌面归属为空，兼容宿主退出码 4（不支持的系统文件组合）。随后 taskman_deferred 记录桌面句柄从空变为 Luma 广播窗口。原生设置仍报 0x87B20C15，点击通知的备用入口，前台进程及 fallback.png 确认进入 Luma 设置。FALLBACK_ONLY，不计原生激活通过。已关机复位。

### 93–96. 第五批 · 设置快速最小化后还原
- 基线 f669f16。act93 首页第六次还原，前台外框相同但内容不响应。act94 在同一会话再探测，内容窗口与外框均可见却无父子关系，通知激活等待 6 秒仍无法确认。屏幕上看到首页不能说明控件可操作。
- launch_placement 在已核实的设置窗口最小化后，最多等待 160 ms 让内容移出外框，再复核身份并还原。取得焦点后只被动检查最多 3 秒。仅没有可还原窗口时进入常规启动。旧请求失效或已获得焦点后切走不再补发启动。pending::Ticket::settle 处理还原期间合并的新点击，沿用 app_activate 输入日志，记录 restore_handoff、restore_content_ready、restore_unconfirmed、restore_superseded。
- guestlab/act96.cmd，固定 Win10 原生桌面。vm-out/act96/run.log 记录 26 项通过、3 项单独调用，通知冷启和热启通过。首页与显示页各 8 次原窗还原通过，耗时约 228–377 ms。两页均另测还原后撤销请求（以 IsIconic 状态变化模拟撤销），日志 cancel_after_restore=Superseded。最终内容父句柄与外框一致，restored.png 显示正确的显示页，定向客机回车后 detail.png 显示夜间模式设置页，未调整设置。没有覆盖真人切窗、混合 DPI 或 Win11 独立登录。

### 97. 第五批 · 云文件固定后的本地可用性
- 基线 9a97dc5。“始终保留在此设备上”确认固定后，如果仍为已同步的联机文件，在原工作线程复用同一句柄发起可取消下载。保留策略未变、本地已可用且同步完成才报告完成。未同步不主动取数。下载取消或失败不会撤销已生效的固定意愿，Ctrl+Shift+J 可看逐项原因。界面沿用 luma-ui::FileMenu 和 LumaDialog 的操作记录。
- 固定 Win10 客机 guestlab/cloud97.cmd，vm-out/cloud97/cloud.log 六项通过，另在隔离 NTFS 根执行 cloud_guest_roundtrip。离线保留返回等待同步并提示启动同步应用，释放原空占位后检查固定状态，主动下载取消及重试通过。新建独立 keep.bin，单次保留触发一次实际取数，重复保留跳过，8192 字节逐字节一致，读取没有新增取数。测试程序输出中文经客机 PowerShell 转码后乱码，离线提示用 Rust 断言核验。未接入真实供应商账户，未实测保留期间取消或磁盘满。

### 98. 第五批 · 传输记录与设备中断
- engine_worker::spawn_decoupled_transfer 用 transfer_report::Receipts 逐项保留结果。线程异常退出时已完成项仍可查，进行中的标为未确认，未开始的分列，不自动重试或删除。
- 基线 6b8e226。luma-ui 的 LumaDialog::open_report 提供筛选及行过渡，文件管理器 History::toggle_filter 切换本批未完成项，再切回保留原页。F 或 Tab 后 Enter 操作，Ctrl+C 复制当前筛选的跨页明细。日志 luma_files::results 不记文件名。
- 固定 Win10 客机 guestlab/report98.cmd，vm-out/report98/run.log 中对话框 14 项、传输与设备 8 项通过，另单跑设备根枚举通过，设备数为零。UI Studio --demo-transfer-report 的 full、filtered、narrow 截图中筛选后由三行变两行，恢复后按钮与三行可见。线程中断为模拟，未验证真实手机拔线。

### 99. 第五批 · 地址栏映射盘与本地访问隔离
- engine_worker::start_address_probe 通过 reserve_address_slot 复用 Browser::is_share_path 对解析后的路径分流。网络与本地各限四个未返回调用，AddressSlot 析构释放。沿用地址栏原有等待、取消和重试反馈。luma_files::address 在并发满时记录远程标记，不含路径。
- 回退点 rollback/address99。固定客机 guestlab/addr99.cmd，vm-out/addr99/run.log。真实 VMware 共享映射校验文件后受控占用四个网络名额，UNC 与映射盘均拒绝额外请求，本地可执行文件仍返回 Open，释放后两类共享均可再申请。该项单跑通过，地址回归另五项通过。未模拟真实 SMB 断网，未启动目标程序。

### 100. 第五批 · 目录分页中断与跨窗交接
- 后续页错误随 PanePageAppended 按标签、窗格、请求、路径校验，只有当前窗格提示。PaneState::finish_listing_page 在末页前保持加载中，已有行时保留内容，活动窗格原状态栏提示未加载完整和 F5 重试。沿用 luma-ui 原有列表、提示及动效，无新增控件。错误状态交给 restore_delivery 与 Snapshot::restore 拒绝成功交接。日志 luma_files::network 记录请求和窗格，不含路径。
- 回退点 rollback/partial100。Win10 客机 guestlab/part100.cmd，vm-out/part100/run.log。交接、超时、部分加载状态 6 项和共享 2 项通过。真实 VMware 共享读取首批 40 行后直接调用 Load::fail 模拟后续页失败，事件只到原右窗格，保留 40 行且不套用原滚动位置。独立取消重开读回 40+25 项。未实测 SMB 物理断网、跨窗拖动、状态栏视觉与 F5 点击链路。

### 101. 第五批 · 共享目录刷新保留现场
- share_read::Load 首次打开仍分屏返回，同路径重读时在工作线程暂存分页结果，齐全后一次交给 PaneLoaded。PaneState::retain_on_refresh_error 在同一绝对目录刷新无结果且报错时保留已有行、滚动、选择和预览，排除切换目录、搜索与标签交接。沿用既有列表和状态栏，标明上次内容及 F5 重试。luma_files::network 记录窗格与代号，不记录路径。
- 回退点 rollback/refresh101。正式版及测试版编译通过。固定 Win10 客机 guestlab/c101.cmd，vm-out/retry101c 下 7+2 项通过，覆盖分页中断不发半页及重试。双栏 GUI 实测暂时改名可写共享样本目录，F5 后 failed.png 保留 65 项、第 45 项选中及预览，底栏提示刷新失败。恢复原名后 F5，before、online、recovered 三图 SHA256 相同。另 vm-out/retry101 解除盘符映射时按设备移除返回此电脑；retry101b 在只读共享改名失败，未计入成功。未验证真实 SMB 服务中断。刷新期间额外占用一份新列表内存。

### 102. 第五批 · 便携设备操作后的定向刷新
- portable::changed_directories 复制取目标，删除取进程内设备枚举记录的父目录，整批未开始不刷新。PortableChanged 与 portable_refresh_jobs 只刷新当前窗口匹配的标签和窗格，跳过搜索与隐藏右栏。加载或两栏交接中按请求号及路径合并等待项。存储层为空提示解锁并允许文件传输，普通空目录仍按空目录显示。沿用原列表和状态栏，已有内容刷新报错时保留并提示 F5。luma_files::portable 记录目录和窗格数量。
- 回退点 rollback/portable102。首轮 vm-out/dev102/run.log 11 通过、2 失败、2 忽略，随后脚本停止。两项测试默认 pending_navigation 为真、默认左右栏同路径，和用例预期不符。修改初始化并增加等待断言后 release 测试程序编译通过。因 Unreal Editor 再次运行，已停机复位，guestlab/dev102b.cmd 待复测，证据目录 vm-out/dev102b。设备父目录用受控 Shell 样本，不证明真实手机解锁、断线和重连。
- 复测结果 f580ad4。固定客机 guestlab/dev102b.cmd，vm-out/dev102b/run.log 与 partial.log、pages.log。13 项通过，2 项隔离用例在第二组与另 2 项共享测试一起运行，4 项均通过。覆盖后台窗格更新、跳过搜索、双栏交接后合并刷新、设备存储为空与普通空目录、父目录去重。父目录测试由本地 Shell 项目模拟设备目录层级，未接实体手机。

### 103. 第五批 · 云文件操作后保留搜索与选择
- cloud::apply_observed 在工作线程用原文件句柄核验状态，失败或取消后同样尝试读回。perform 每项结束时检查距上批时间，满 350ms 或任务结束批量发布有效结果。CloudChanged 由 LumaFilesState::apply_cloud_updates 在当前窗口各栏匹配完整路径，更新状态与占位标记。沿用原列表、文件类型和详情呈现，不再重新导航两栏。luma_files::cloud 记录回读和变更数量，不含路径。
- 回退点 rollback/cloud103。固定 Win10 客机 guestlab/cloud103.cmd，vm-out/cloud103/run.log 常规 7 项及单跑隔离 NTFS 云占位测试 1 项通过。状态测试覆盖后台同路径、异盘同名、重复更新、搜索请求号、选区和滚动位置。受控提供程序记录 keep=Complete fetch_delta=1 reported_local=true，读回 8192 字节未再次下载。未验证真实供应商账户和桌面 GUI。状态读取失败时保留原标记，依赖提供程序后续通知或手动刷新。

### 104. 第五批 · 打包应用激活后重新点击
- launch_placement::confirm_launch 与 pending::Ticket::follow_latest 在前台检查期间识别新请求，锁内只核对代次和点击信息，锁外等待窗口。再次明确点设置可还原已有窗口，商店和计算器继续按系统派发结果确认，不重复派发 COM。沿用 app_activate 日志 retry_existing_settings 与原提示。
- 回退点 rollback/activate104。Win10 17763 默认桌面 guestlab/act104.cmd，vm-out/act104/run.log 常规 28 项通过，另分别运行通知冷启、热启和首页、显示页还原。两页各 8 次最小化还原，另测还原后撤销及模拟请求合并，resume.err 和 display.err 均记录 confirmation_retry_same_frame=true。restored.png 显示页，定向客机回车后 interactive.png 夜间模式设置。未调整设置。客机缺计算器包，未覆盖真实商店与 Win11 接管。UE 再启动已停机复位，guestlab/warm104.cmd 待测无 Explorer 下已打开的设置。

### 105. 第五批 · 无 Explorer 还原已运行的 Windows 设置
- 通知 Pending::launch 捕获桌面宿主代次、启动序号与点击时间。notification_package 对无页面参数的设置先尝试 restore_before，原窗口已恢复则无需系统再次激活。通知过期、点击被替代或还原未确认不再补发。页面 URI 保留原路由。沿用通知交互动效与 app_activate 日志 notification_settings_reused。
- 回退点 rollback/notice105。固定 Win10 17763 客机 guestlab/act105.cmd，vm-out/act105/run.log 有 28 项常规通过。Explorer 存在时先冷启设置，control.err 8 次还原，随后 report.log 确认 explorer_exit_ok=True shell=0x0 explorer=False，warm.err 8 次还原。两组均验证旧点击失效、通知还原同一外框和合并点击。无 Explorer 后独立通知入口 notice.log 约 101ms，notice.err 记录复用。after.png、tab2.png、interactive.png 展示还原后客机键盘从首页进入系统显示页。未变更设置。此对照没有启动 Luma 桌面进程，不能说明纯壳登录后的首次激活、Win11、商店和计算器已通过。

### 106. 第五批 · 设置备用启动取消与冷启动协议对照
- Luma 设置在备用激活每次派发前复核前台窗口和本进程，切走后取消未派发请求。LUMA_SETTINGS_TRACE=1 可查看 root_activation_cancelled。已派发的系统操作无法撤回。回退点 rollback/protocol106。
- Win10 17763 固定客机运行 guestlab/proto106.cmd 和 proto106c.cmd。相同测试程序直接对 ms-settings:display 调用 ActivateForProtocol。退出 Explorer 后 vm-out/proto106/protocol.err 在激活阶段 292ms 返回 0x87B20C15，未启动设置，测试失败。正常桌面 vm-out/proto106c/result.png 确认显示页，激活 1841ms，窗口验证通过。settings.log 6 通过，1 忽略。保留仅客机显式运行的测试，不在产品增加该重试。尚未解决无 Explorer 冷启动，未验 Win11。

### 107. 第五批 · 通知直达 Luma 设置并核对目标页
- 回退点 rollback/notification107。通知、开始菜单、壳层链接共用 settings_routes::uri。更新状态与历史分别走 39、40，显式系统按钮保留 Windows 入口。通知后台通过注册窗口消息核对目标页、前台、可见性和遮挡状态，未确认走既有通知失败反馈。需同步升级 shell-host 与 luma-settings，旧版无法应答。沿用通知打开结果日志。未映射的系统协议仍依赖系统。
- 固定 Win10 客机 guestlab/pages107.cmd，vm-out/pages107/run.log 13 项常规通过。退出 Explorer 后，guest_update_notification_pages 从通知目标解析到 Pending::launch 依次确认状态、历史、状态，pages.err 三次确认，now.png 为最后页面，关闭窗口后重定向日志才返回，report.log 收尾进程数为 0。没有真实系统推送或 PID 连续性证据。未覆盖原生 UWP 冷启动。
- 后续将一次性检查改用 crates/luma-ui/src/control_panel.rs 的 PanelWidget::Button 和 Info，调用点 win_app/panels.rs Row::control 与 view.rs。后台查询期间显示秒数，回写结果不走开关校验。检查不安装更新。补充 update_check_is_a_command 与 check_progress 用例。后续版 release 与 test --no-run 编译通过，UnrealEditor 运行，按钮、检查结果及新版回归待客机复测。

### 108. 第五批 · 计算器和商店的最小化窗口交接
- 回退点 rollback/package108。对设置、计算器、商店分开记录最近核实的前台框架与内容，复用句柄时作废旧配对。分离后复核进程、线程、窗口类、应用标识和父子关系。计算器和商店继续先请求系统启动，通知仅在两秒内返回应用服务不可用的两类错误时尝试恢复，点击已过期则不再拉起。沿用 app_activate 日志 restore_detached_package 和 notification_package_reused。没有改桌面权限、系统设置或宿主适配范围。
- shell-host release 测试编译成功。guestlab/frames108.cmd 已准备更新按钮、窗口配对、原生设置交接及 Luma 窗口复用复测。UE 运行中未启动虚拟机。真实商店与计算器仍需对应系统安装包实测，本项不能解决无 Explorer 的原生应用冷启动。

### 109. 第五批 · 完全接管的应用兼容服务状态
- 回退点 rollback/host109。桌面进程保留兼容宿主未就绪就退出的原因。桌面接管页后台核实本安装广播窗口，查询前后均检查身份，等待上限 120ms，未响应和旧版本显示未确认。兼容状态只作提示，不改变模式、权限或登录设置。激活失败通知保留错误码，不覆盖应用注册错误和拒绝访问。已有 uwp_session 日志新增 unsupported_image。设置使用 win_app/takeover.rs 的 desktop_rows 与 luma-ui/src/takeover_cards.rs 信息卡。
- 107/108 复测见 vm-out/frames108。4 项设置用例、29 项启动相关用例通过，5 忽略。原生设置预先启动再退出 Explorer，warm.err 8 轮最小化还原 261–286ms；通知激活约 100ms。Luma 设置三次 39、40、39 均 PID 4736 窗口 131380，tab39_5036.png 确认检查按钮，tab40_5024.png 确认历史。没有联网检查或验证真实商店、计算器。
- 109 见 vm-out/host109。首次缺守护程序未启动，补齐后 11 项壳层、6 项设置用例通过、1 忽略。17763 退出 Explorer，Luma 纯壳参数启动后兼容服务退出码 4，原生设置 0x87B20C15。cold.png 确认版本提示，备用入口进入 Luma，host.png 读到版本不匹配。截图也暴露警告卡重复显示无法读取，随后改成仅未知状态使用该样式。未验证真实 Winlogon 与 Win11，不能据此宣称解决原生激活。客机已关机复位。

### 110. 第五批 · 按传输回执选中未完成源项
- 回退点 rollback/reselect110。在源目录用 Ctrl+Shift+J 打开当前窗口记录，F 筛选当前任务未完成项，S 或“选中源项”跨分页选择当前窗格内匹配的可见源路径。保留搜索、标签和折叠分组，首项滚入视野并联动预览。零匹配保留原选区与报告，部分匹配提示数量。设备按本次会话键匹配，导出仍用可读路径。只做选择，不自动复制、覆盖、移动或删除。原路径的文件若已被替换，仍需人工核对。日志 luma_files::results reselect_visible 仅记数量。
- crates/luma-ui/src/dialog.rs 的 ReportSelect 使用共用按压、悬浮、焦点、开合及报告切换动效，apps/luma-ui-studio/src/main.rs 与 apps/luma-files/src/main.rs 接入。guestlab/select110.cmd，vm-out/select110/run.log 有 14 个对话框、12 个文件、1 个接管状态测试通过，2 忽略。UI Studio short.png、select.png 与文件管理器 incomplete.png、picked.png。真实复制 a.txt 成功、b.txt 冲突取消，选择后 Ctrl+C 仅回读源 b.txt，预览 source，目标 b.txt 内容仍为 existing，c.txt 未误选。设备键为单测，未接手机或跨机网络。已 Stop、Reset、Status。

### 111. 第五批 · 取消设备传输
- 在文件管理器的更多菜单查看本窗口设备批次进度并取消。设备和云文件命令在开菜单时绑定原任务，结束后保留禁用行，避免误点下一批。沿用 luma-ui 的 file_menu，renderer.rs 编排，state.rs 保存弱引用，main.rs 派发。transfer_report.rs 持有取消信号，portable.rs 检查来源，file-engine 的 portable_transfer.rs 在 Windows 逐项复制与删除前复核。已经执行的项目不回滚，在途项目仍可能完成。日志 luma_files::portable 记录 cancel_requested。
- 固定客机运行 guestlab/device111.cmd，见 vm-out/device111/run.log。四组分别通过 3、1、16、1 项。Windows Shell 临时目录两项复制取消第二项后仅 one.txt（7 字节）。覆盖旧菜单禁用、新批次隔离、取消后不派发删除。设备根枚举为 0，未验证实体手机、断线或实际设备删除。已关机复位。

### 112. 第五批 · 设备传输核对失败定位
- file-engine 的 portable_transfer.rs 区分来源序号、目标目录和整批准备错误。luma-files 的 portable.rs 和 transfer_report.rs 将第一个核对失败的源项标为失败，其余未开始，目标错误与取消不归咎源项。沿用 luma-ui 报告列表、失败色和复制筛选结果。luma_files::portable 的 source_check_failed 仅记序号与数量。执行阶段仍使用 Shell 逐项回执。
- 固定客机运行 guestlab/device112.cmd，vm-out/device112/run.log 四组通过 3、1、17、1 项。过期令牌验证整批未提交，中间来源与取消用构造的错误验证，Windows Shell 临时文件实测第二项占用保留第一项成功。未连接真实 MTP，未实测设备拔出。虚幻引擎重启后已 Stop、Reset、Status 确认关机复位。

### 113. 第五批 · 共享预览与目录切换分离
- apps/luma-files 的 engine_worker.rs 改为轮询 preview_job.rs。目录读取、归档成员提取、文件解析等待离开命令循环。本地和网络各最多两个并发读取，只有当前选区可继续排队或回显，12 秒超时丢弃结果。阻塞中的系统调用可能继续占用本类名额。file-engine 的 browse.rs、operations.rs 和 preview.rs 按目标目录把共享解码与本地解码、共享浏览分开。main.rs 在预览窗格与速览都不可见时停止发起预览，重新打开按当前选区读取。沿用原预览呈现与动效。日志 luma_files::pages 的 preview_timeout、preview_finished 只记代次、类型、排队和耗时。
- 回退点 rollback/preview113。固定客机运行 guestlab/p113.cmd，vm-out/p113/run.log 4+4+1 通过。两条模拟网络读取阻塞，100 个待处理请求被替换或超时，旧结果不回显；两条解码阻塞时本地解码与网络目录请求均能返回。实读 VMware 共享目录、共享文本、本地文本、再读共享文本依次 9、15、5、20 ms（工作队列测量，非界面帧延迟）。未测真实 SMB 断线、隐藏窗格与速览 GUI、归档慢盘。客机已关机复位。

### 114. 共享文件连续选中与速览反向
- apps/luma-files/src/preview_job.rs 首次选中共享文件立即读取，间隔小于 150 ms 的连续请求等待 80 ms 再启动，本地不延迟。state.rs 在同一次速览关闭中重新展开时保留位置和进度，沿用 shell-core 的 PopupOriginAnim，其他弹窗保持独立起点。日志沿用 luma_files::pages preview_finished。
- 回退点 rollback/preview114。固定 Win10 客机 guestlab/q114.cmd 与 q114b.cmd，见 vm-out/q114、q114b 的 report.log、fil_gui.log、run.log。共享目录真实键盘交互，Alt+P 关闭后下移无新完成记录，短按速览 BRAVO，长按显示 CHARLIE、松开收起，重新打开窗格后连续上下 15 次，完成数从 12 次（4→16）降到 2 次（4→6），最终 BRAVO；关闭后再打开 ALPHA 并中途反向，Esc 退出。12 张稳定帧前后 SHA256 逐张相同。单测 7 项和共享读取 1 项均过，动画进度与原点连续由单测确认，未逐帧测帧率。VMware 共享不代表真实 SMB 延迟。已 Stop、Reset、Status 关机复位。

### 115. 第五批 · 云文件夹保留策略
- 单个真实云目录在 menu_model.rs 提供“保留文件夹及其内容”和“取消保留文件夹及其内容”。main.rs 通过 engine_worker.rs 的 CloudFolderReady 接收核对结果，复核标签、窗格和选中路径。复用 crates/luma-ui/src/dialog.rs 的 LumaDialog::open_guarded、取消焦点与动效，明确递归范围和中止影响。cloud.rs 确认前、执行前核对卷号和 128 位文件 ID，仅对原目录句柄请求递归，遇错停止，取消不回滚。策略提交不代表全目录已下载或已释放。state.rs 仅对打开的关联目录安排刷新，搜索页不重载。日志 luma_files::cloud 记录阶段和错误码。
- 回退点 rollback/cloud115。接口依据 https://learn.microsoft.com/en-us/windows/win32/api/cfapi/nf-cfapi-cfsetpinstate 。首轮 vm-out/cf115 中 8 项通过，刷新测试漏设导航结束，受控目录未禁用按需枚举导致创建报 0x8007017C。调整夹具，复测入口 guestlab/cf115b.cmd。未覆盖实际云盘账户。
- cf115b 初次运行中旧的单文件下载测试遇到 CfExecute 回调结果与文件就绪先后不定，已改成单独等回调（最多 2 秒）。最终 guestlab/cf115c.cmd 在 17763 客机同次启动内运行 3 次独立进程，每次 9 项及 1 项临时 NTFS 提供程序测试通过。vm-out/cf115c/run1.log 至 run3.log 均记录目录与子文件固定值同为 1，取消保留后同为 2，同名替换拒绝。包含执行前取消、导航期间延迟刷新与正常页刷新。尚未实测确认框视觉、执行中取消、多层异步下载和真实账户空间释放。已 Stop、Reset、Status。

### 116 云文件夹菜单和预览状态
- 窄窗预览优先显示云状态。crates/luma-ui/src/open_with.rs 的 draw_document_availability 和 icons.rs 云图标由 apps/luma-files/src/renderer.rs 调用。shell_ext.rs 过滤快速访问系统重复项，保留有独立动词的同名扩展。
- 回退点 rollback/cloud116。Win10 17763 客机 guestlab/cf116b.cmd，vm-out/cf116b/tests.log 三项通过，trace.log 受控 Cloud Files 提供程序通过。report.log 与 menu、s1 至 s5 截图核对默认回车取消、Tab 确认保留、鼠标取消保留，父子策略由 0/0 到 1/1 再到 2/2。未验证真实云账户或滚动区以下的菜单条目。已关机复位。

### 117 保留策略和云内容可用性分开显示
- apps/luma-files/src/cloud.rs 目录枚举和句柄读回都区分默认、保留、明确取消保留。不同步时优先提示尚未同步。文件按实际可用性展示，目录只表达保留策略。继续沿用 luma_files::cloud 操作日志。
- crates/luma-ui/src/open_with.rs 提供 draw_document_type_cell，apps/luma-files/src/renderer.rs 详情类型列调用。窄列保留图标和类型，宽度足够才出现完整状态。双击调整列宽预留图标空间。
- 回退点 rollback/cloud117。固定客机入口 guestlab/cf117.cmd，证据目录 vm-out/cf117。检查默认、保留及取消保留，F5、关闭并重开后核对目录标签，核对父子策略值。cf117/batch.log 10 项通过，另行运行隔离提供程序 1 项通过。首次窄列裁字已修，guestlab/cf117b.cmd 复测 vm-out/cf117b/report.log DONE，refresh3.png 与 wide.png 核对窄列和拖宽后的类型与状态。父子策略一致，重开后仍正确。客机已关机复位。真实云账户未验。

### 118 云类型列复用排版
- 回退点 rollback/cloud118。luma-ui 的 type_layout.rs 在每个 LumaCanvas 保留最多 96 组类型与状态的完整和短布局，open_with.rs 使用原生字符省略，luma-files 的 renderer.rs 自动列宽复用同一测量。测试模式输出创建数量，不在生产滚动路径记录文字或路径。
- 客机入口 guestlab/cf118.cmd，vm-out/cf118/tests.log 核对三种状态 10000 次变宽布局请求，另核对窄列、拖宽、刷新、重开。已编译，待客机。

### 119 共享子目录的多层盘符
- 回退点 rollback/share119。crates/file-engine/src/browse.rs 由 Browser::is_share_path 逐层识别 SUBST 别名，只读当前映射，每次最多 26 个字母，重复盘符立即退出。沿用网络日志，不输出远程路径。无法识别的提供程序和失效别名保持原有本地分流策略。
- 客机入口 guestlab/map119.cmd 先跑 cf118，再执行 share_queue_tests 与 VMware 映射盘双层别名，核对 vm-out/map119 的 engine.log、report.log、fil_mapped.log 和映射盘、本地、UNC 截图。编译通过，客机待验。未覆盖真实跨机 SMB 故障。

### 118–119 客机复核与 120 激活等待
- 17763 客机 vm-out/cf118/tests.log 三种状态 10000 次变宽请求共建 6 个布局，1753 微秒仅代表测试循环。refresh3.png 窄列、wide.png 宽列复核通过。vm-out/map119/engine.log 5 项通过。report.log 实测 Q 指向 R，R 指向 Z 的子目录，Z 指向 VMware 共享。fil_mapped.log 共享读取完成，mapped.png 定位 item-045，随后地址栏进入本地及 UNC。侧栏 Q、R 误报断开，另列 121。客机已关机复位。
- 回退点 rollback/activation120。uwp_session.rs 兼容宿主停止或系统不支持时，launch_placement.rs 将其他打包应用也纳入原有 8 秒等待、同应用在途合并和最大 8 个 COM 名额。仅限制等待，不会终止系统调用。混合和系统管理模式沿用原策略。沿用 app_activate 日志。未解决缺失兼容宿主时的系统冷启动。待测 guestlab/map121.cmd。

### 121 共享别名显示及 120 回归
- file-engine 的 Browser::share_alias_root 只返回替代盘最终指向的网络盘符。luma-files 的 engine_worker.rs 在能读取容量时显示共享目录和来源盘。renderer.rs 在后台提取来源盘图标，保留原缓存键、导航及操作路径。未加新的 UI 控件。回退 6383210。
- 17763 客机 guestlab/map121.cmd，vm-out/map121/engine.log 5 项、activation.log 14 项通过，覆盖激活限制策略、超时占位和旧请求隔离。对照 map119 和 map121 的 mapped.png，Q、R 由断开红叉变为正常图标和来源 Z。左栏 65 项已定位 item-045，右栏仍为本地，fil_mapped.log 两次共享读取 complete=true。未验证真实断线 SMB、实际第三方应用挂起和原生应用纯壳冷启动。已 Stop、Reset、Status。

### 122 完全接管的应用兼容服务响应状态
- 回退点 rollback/host122。vendor/nickel-uwu/src/lib.rs 在呈现后复核所有者，apps/shell-host/src/uwp_session.rs 在当前子进程自有 Shell 窗口更新单调时间。超过 5000ms 未更新提示响应超时，按原有等待路径再给 1200ms 恢复机会，不因休眠或卡帧强退进程。退出或宿主更换时不重放旧请求。沿用 uwp_session 的 ready 和 activation_wait_ended 日志。
- crates/platform-win32/src/takeover.rs 状态值 6 对应响应超时。设置页 win_app/takeover.rs 的 desktop_rows 仍使用 luma-ui/src/takeover_cards.rs 信息与警告组件。激活通知区分超时与版本不匹配，不覆盖权限错误。无登录策略和支持版本变化。

- 17763 客机首轮 host122 发现普通超时误归因为版本不兼容，已恢复原错误语义。vm-out/host122b/unit.log 21 通过、1 子夹具忽略，settings.log 6 通过。消息窗口测试使用真实窗口属性和模拟时间，未验证匹配系统上的实际休眠恢复。report.log 记录 Explorer 退出、原生设置冷启动失败，cold.png 显示 0x87B20C15。检测到 UnrealEditor，立即 Stop、Reset、Status，未完成备用按钮与设置截图。后续检查发现 Warning 卡额外标注“无法读取”，已改用 Info，编译通过，待 guestlab/host122c.cmd 复核。

### 123 无 Explorer 时直接打开已有设置页
- 122 补测 vm-out/host122c：壳层 21 通过 1 子夹具忽略，设置 6 通过。客机无 Explorer 时 Windows 设置仍未启动；通知备用按钮打开 Luma 设置，host.png 确认接管页只显示“版本不匹配”，report.log 为 FALLBACK_ONLY。
- 回退点 rollback/routes123。shell-core 的 suite_apps::settings_page 为 about、printers、network-wifisettings、connecteddevices、personalization 精确路由到现有页面，沿用 luma-settings 的导航、页面动效和单实例。显式系统入口、带参链接和无对应页的 Windows 功能保持原行为。通知仅接受校验过的设置 URI，验证实际前台目标页。platform-win32 的 start_settings_page 通过指定同目录可执行文件与数字页面编号启动，禁止继承句柄。壳层 spawn_settings 继续跟随鼠标所在屏。沿用 settings_route 和通知打开结果日志。
- guestlab/pages123.cmd 在 17763 客机退出 Explorer 后验证 36、35、34、6、3、36，vm-out/pages123/report.log 均为 PID 3996、HWND 131358，无 SystemSettings。页面截图确认打印机和已保存网络，客机 WLAN 服务未运行，未测试真实连接。首轮重定向输出在关闭设置后才读完，后续用 pages123b 加入窗口仍响应时读完管道的断言。

- pages123b 中仅将标准流设为空仍触发 stdio held open。改用 CreateProcessW 显式关闭句柄继承，保留启动进程身份和定位规则。壳、设置、文件管理器 release 联合构建通过。guestlab/pages123c.cmd 已备好，UnrealEditor 运行中，待验证最终启动路径、管道关闭与切页。

### 124 网络盘探测不占用浏览线程
- 123 补验 vm-out/pages123c，退出 Explorer 后本地设置 36→35→34→6→3→36 复用 PID 508、HWND 131362，窗口存活时 7 ms 读完管道。合计 15 passed，3 ignored。未测试 Win11 原生设置冷启动。
- 回退点 rollback/drives124。apps/luma-files/src/drive_probe.rs 将已识别的共享盘符先显示为网络驱动器，三条独立线程按盘符合并查询。engine_worker.rs 分别发布侧栏与此电脑的初始内容，main.rs 按目标窗格、请求和 state.rs 侧栏代次原位补齐。日志 RUST_LOG=luma_files::network=debug 记录耗时，不记录路径。
- 固定 Win10 客机执行 guestlab/map124.cmd 后同一会话执行 map124b.cmd。初次共享路径直接运行测试无输出，改为复制到客机校验再执行。100 次刷新合并单测通过，vm-out/map124b/drives.png 可见 Q→R→Z 的名称及三盘一致的 189 GB 可用 / 932 GB，本地与 UNC 均可继续导航。未实测跨机器 SMB 断线。三个系统查询同时长时间阻塞仍会延后其他映射盘的容量补齐。

### 125 映射盘容量探测超时与刷新
- 回退点 rollback/drives125。apps/luma-files/src/drive_probe.rs 在三个后台槽位中以当前程序的 --luma-network-volume 单盘符入口隔离网络提供程序。main.rs 在普通窗口启动前分流。每次启动后限时 4 秒，排队时间另计。查询失败、容量不可用、超时均保留盘符和 F5 重试提示。engine_worker.rs 将未知容量作为 None，沿用 renderer.rs 的 render_pane 和 crates/luma-ui/src/device_grid.rs 的 Cell::draw，避免显示空的容量条。RUST_LOG=luma_files::network=debug 记录结果和时长。
- Win10 固定客机 guestlab/map125.cmd，vm-out/map125/tests.log 中三项通过，独立睡眠夹具由超时用例调用，短时限 400ms。fil_mapped.log 初始三个查询 627–720ms，进入此电脑 137–239ms，F5 后 179–229ms，均在子进程正常退出后解析成功。refresh.png 三盘容量一致，report.log 切至本地与 UNC 后 DONE。同名进程总数含其他用途，不能当作探测进程数量。尚未验证真实 SMB 掉线及超时画面。客机已 Stop、Reset、Status 关机。

### 126 设备操作进度与底栏取消
- 回退点 rollback/device126。crates/file-engine/src/portable_transfer.rs 在复制和删除前回调写入来源序号。嵌套文件不重复计数，序号不代表成功数量。apps/luma-files/src/portable.rs 和 transfer_report.rs 分开显示核对、准备、当前序号与取消中。main.rs 仅在派发后启动 150ms 轮询，状态改变时刷新，结束后停止。底栏按批次 ID 校验取消，更多菜单保留原弱引用，已执行的项目不回滚。日志 luma_files::portable 仅记批次号。
- 复用 crates/luma-ui/src/widgets.rs 的 draw_button，apps/luma-files/src/renderer.rs 在复制路径左侧绑定带悬浮过渡、按压和提示的按钮。客机 guestlab/device126.cmd 的 sink/operation/files/browse 分别通过 4/1/18/1 项。Shell 临时目录真实双文件复制回调到 2，取消第二项保留第一项，第二项被占用时回执为 Done、Failed。首轮隐藏启动使 GUI 无法定位，改用 guestlab/d126.cmd 单独运行界面测试。vm-out/device126/hover.png、stopping.png、after.png 和 stdout.txt 确认模拟进度第 3/12 项、点击取消、禁用、移除，footer_cancelled=true。客机未连接 MTP 设备，拔线和真实手机传输仍待验。已关机复位。

### 127 云盘和设备并发任务
- 回退点 rollback/cloud127。apps/luma-files/src/cloud.rs 为云文件任务绑定批次 ID，区分核对、等待确认、执行、等待同步应用与取消。文件夹确认期间隐藏对应按钮。main.rs 共用 150ms 计时器，状态变化刷新底栏和更多菜单，两类任务都结束后停止计时。日志 luma_files::cloud 记录取消的批次号。renderer.rs、transfer_report.rs 使用 crates/luma-ui/src/widgets.rs 的 draw_button、量字、悬停及按压反馈。宽度不足时先收起目录类别、缩短文案，再保留操作名。云盘数字按已处理项目计，设备数字为当前来源序号，成功数以报告为准。
- 固定客机 guestlab/c127.cmd，vm-out/cloud127/provider.log 的 Windows Cloud Files 受控提供程序验证离线、首次取数取消、重试完成、保留和取消固定、文件夹替换拒绝。并发界面用模拟任务，先取消云盘，waiting.png 到 deviceonly.png 设备从第 3 项推进到第 5 项。第二轮压缩文案后 guestlab/c127b.cmd，vm-out/cloud127b/tests.log 16 通过，stdout.txt 两项分别取消。narrow.png 530px 同时显示云盘下载 2/12 和设备复制 1/12，cloudonly.png 确认先取消设备后云盘仍等待。生产构建通过，客机已关机复位。未使用真实云盘账户和实体手机。

### 128–131 完全接管前已最小化的 Windows 设置
- 回退点 rollback/rejoin131。固定 Win10 17763 客机先打开设置，最小化等待内容窗口脱离，再退出 Explorer。与 108 先退出 Explorer 再最小化分开验收。通过条件包括原进程和外框不变、内容重新挂接、前台焦点可用、按 Tab 后设置页内焦点实际移动。排除状态栏时钟、光标和 Dock 的变化。
- 128/129 使用未合入的窗口配对探针。Explorer 在场时原窗口恢复成功。无桌面宿主，以及由 Luma 完全接管两种情况下，外框都能回到前台，内容窗口仍无父窗口。vm-out/rejoin129/run.log 与 rejoin.err 记录 window_unconfirmed。after.png 与 tab.png 相同，tab2.png 仅顶栏变化。不能据此认定设置可操作。
- 130 对照试验读取到一个 AppListEntry。完全接管下调用前原设置进程 20 个线程均挂起，LaunchAsync 返回 false，1.5 秒后已找不到原进程，最小化外框仍在。未证明退出原因，不将此调用加入自动重试。
- 131 固定客机 guestlab/r131.cmd，21/21 个设置线程处于挂起。vm-out/rejoin131/report.log 在 16:27:58 进入包恢复试验，到 16:29:03 仍未记录调用结果，resume_wait.png 未出现设置页。取样未区分 COM 对象创建、Resume 和释放耗时。未启用调试，未接入产品。客机已关机复位。

### 132 双栏传输记录定位
- 回退点 rollback/rejoin131。沿用 crates/luma-ui/src/dialog.rs 的 ReportSelect 按钮、S 键、悬停与按压反馈。apps/luma-files/src/main.rs 调用 state.rs 的 select_unfinished_sources，先按当前栏实际行布局查找，无匹配时才检查可见的另一栏。沿用切栏、滚动定位、首选项预览与提示。保持非目标栏选择，不跨标签，不自动重试或删除。luma_files::results 的 reselect_visible 调试日志增加窗格标识，不记录路径。
- 验收入口 guestlab/s132.cmd。设备错误回执使用样本，验证单栏隐藏、另一栏过滤、切换焦点、选中位置、原栏选择保留和两栏同时匹配时的优先级。
- 固定 Win10 客机 vm-out/select132/files.log 17 项通过，2 项需独立设备夹具的用例跳过。studio.log 12 项通过。覆盖状态逻辑，尚未实测鼠标点击后的双栏滚动、真实手机或云同步故障。客机已关机复位。

### 133–134 完全接管下设置包恢复的分段计时
- 固定客机 guestlab/r133.cmd，vm-out/rejoin133/native_stages.log 的 Explorer 对照组调用 Resume 约 47 ms 返回 S_FALSE。接管后的样本没有挂起线程，不作为挂起恢复依据。
- 重置后 guestlab/r134.cmd 仅在确认原进程全部 21 个线程挂起时运行。vm-out/rejoin134/pure.log 显示组件创建与接口查询约 16 ms，已进入 Resume，至观测结束未记录返回。report.log 显示首次等待 2500 ms 超时，之后未找到原设置进程，原框架未恢复。不能由时间顺序推断进程退出原因。不调用此方法作为日用恢复方案。

### 135 设置等待期间撤销旧启动
- 回退点 rollback/intent135。apps/shell-host/src/launch_placement.rs 和 pending.rs 在等待兼容宿主、派发前与系统备用入口复核设置的启动序号和点击时刻。若检查已拒绝，只有合并进来的新请求可以继续。区分系统实际返回的取消和派发前撤销，避免自动重放。沿用 app_activate 输入日志，新增 dispatch_superseded。不会取消已经进入系统执行的调用。
- Release 构建通过。固定客机 guestlab/i135.cmd，vm-out/intent135/launch.log 34 通过、6 忽略，含工作线程撤销与合并新点击测试。另运行 cold、control、warm、notice。先打开设置再退出 Explorer，warm.err 8 次还原约 263–294 ms。restored.png 搜索框焦点，focused.png 两次 Tab 后系统项有焦点，定向客机按回车后 system.png 进入显示页。未更改显示参数。客机已关机复位。
- 实际窗口测试覆盖已运行且交接时在前台的设置。延迟期间撤销使用模拟序号验证。仍缺已挂起状态交接、纯壳登录冷启动、实际计算器和商店验证。

### 136 副屏 Dock 起飞、挤入和回弹

- 回退点 rollback/dock136。luma-ui 的 edge_shelf::DwellRow::frame 和 DwellMotion 取代先让位后上升的 280ms 轨迹。480ms 开启，主栏上冲 18%，回落时侧推，碰壁向内回弹，320ms 原轨迹退出，可中断。左侧不足时先等比缩放，极窄时交替显示。低动效直接到位。
- shell-host 的 move_dwell_pair 与完整渲染共用轨迹，gpu-raw 以左下角缩放。dock_hover、dock_spring、dock_entry_lift 接入悬停、重排、分组和预览，UI Studio 分组示例复用。沿用 dock 调试日志。
- 固定客机 d136.cmd，vm-out/dock136 首轮 GPU 40、shell 146、Studio 12、UI 293 通过，8 忽略。覆盖负坐标、空间边界、反向、30/60/144Hz。单屏模拟几何，无真实双屏观感结论。补充拖动唤出、缩放期落点、紧凑态回弹后 Release 构建和测试编译通过。

### 137 桌面分组整批拖入与组内插入

- 回退点 rollback/folder137。desktop_grid::update_drag/end_drag 按分组可见区域接收选中项，按列追加，禁止分组嵌套。shell-host folder_click::Press 预览插入和确认，复用桌面大分组与展开层现有鼠标命中和 hover。按住移动超过 6 DIP 不再启动，拖出大分组外 8 DIP 延续移出，展开层拖空白取消。沿用 desktop_folder 日志的 reorder tile、reorder overlay。
- 固定客机 f137.cmd 用 6 项分组，Ctrl 选中 App7/8/9，从 App8 拖到分组边缘。9 项全部保存。大分组 App1 插入第七位，展开层 App9 插至首位，拖至展开层外未改顺序，无误启动。f137b.cmd 重新启动客机内测试壳，vm-out/f137b/reload.png 显示 9、2、3、4、5、6、7、1、8。首轮单测错误选中目标分组，纠正夹具后 core 44 通过，shell 146 通过 8 忽略。客机已关机复位。跨页拖动未实测。

### 138 兼容宿主未适配时的首次点击
- 回退点 rollback/activation138。launch_placement 和 pending::Ticket 仅在等待期间明确 Unsupported 且原宿主已退出时原子转交尚未派发的请求，交给有超时限制的正常激活入口。保留最新点击，遇已替换的票据即退出。沿用 app_activate 日志的 unsupported_before_dispatch。无跨代重放。
- 固定客机 guestlab/i138.cmd，vm-out/intent138/launch.log 35 通过 7 忽略。模拟兼容宿主退出，实际调用 Windows。未安装的包返回 0x80270254。Explorer 在场时设置约 1.04s 后确认前台，focused.png 显示两次 Tab 后系统项获得焦点。UE 重开后未运行 p138.cmd 的无 Explorer 对照，不证明独立登录时原生设置冷启动可用。

### 139 五批目标复核与插单分离

按第 68 节原有边界核对。五批均有实现，日用目标未全部完成。章节号、通过的测试数和耗时均不作为完成率。沿用 Win10 常用操作和 Luma 交互原则，不增加跨启动撤销历史。

| 批次 | 当前可以确认的范围 | 仍须解决或证明的部分 |
| --- | --- | --- |
| 一 | 标签交接、整组撤销与重做、预览播放退出 | 中断时的交接、合并与覆盖恢复、混合 DPI 下的现场保留 |
| 二 | 桌面翻页、反向转场、控制中心状态恢复 | 真实触控板滚动、无线设备切换、跨屏中断反向的连续性 |
| 三 | 正文增量维护、索引管理、图库分页和目录失效刷新 | 长时增量与空间占用、真实高分辨率大图库负载、扫描型 PDF 正文边界 |
| 四 | ZIP 成员写回、基础播放、静态文档与图片预览 | 复杂 Office 版式、媒体编解码和格式专属属性覆盖 |
| 五 | 兼容宿主、应用激活、云文件、设备传输和共享管理 | 完全接管冷启动和已挂起窗口恢复，真实云账户、手机断连及跨机共享权限 |

第五批优先。vm-out/rejoin134/report.log 显示原进程未恢复，内容变化样本为零。vm-out/intent138/settings.err 的成功属于 Explorer 在场对照。不能据此关闭独立桌面问题。后续按实际窗口、可输入、可操作、关闭重开验证设置、计算器、商店，避免仅重复无变化的调用试验。

插单待办，先登记，不改第五批优先级。

- 任务管理器设置页视觉与交互。已有未提交工作，包括公共设置行、滚动和偏好保存。主机隔离配置下离屏渲染与偏好读写格式测试通过，真实窗口、托盘恢复和重启后使用待核实。未换版。
- 文件管理器与右键菜单动画在约 60%–80% 位置停顿再跳至终点。需对齐该进程的帧间隔、输入到绘制及最后一帧提交时间。尚无匹配的归因证据，不把桌面壳的调度日志当成文件管理器的原因。

## 140 日用修复与桌面启动（2026-12-29）

- 文件管理器浮层在同一次菜单内复用 DC、位图和 D2D 目标，尺寸或 DPI 改变、绘制失败及关闭时释放。只有浮层变化时跳过底层文件窗口刷新，其他变化合并到 WM_PAINT。重入时保留计时器，视觉步长上限 25 ms，惯性滚动沿用原步长。可通过 luma_files::menu 的 debug late_frame 和 trace surface_create 区分迟帧与资源重建，间隔记录上限 64 ms。
- 任务管理器复用 crates/luma-ui/src/taskmgr_widgets.rs 的 LumaSettingList，apps/luma-taskmgr/src/view.rs 的 build_setting_list 和 draw_settings_page 绑定分组与自适应布局。window.rs 负责偏好保存、主题跟随、键盘与滚动、最小化到托盘及动画收尾。
- 主机隔离 APPDATA、LOCALAPPDATA 后运行 cargo test --offline --locked -p luma-taskmgr -p luma-files -j 3 -- menu_frame_ settings_responsive_controls preferences_round_trip --test-threads=1，4 项通过。包括三个画布规格各 30 帧、模拟 180 ms 停顿和中途反向、设置页离屏渲染及偏好解析。没有采集用户桌面。实际重负载下帧间隔、托盘恢复仍待验证。
- 当前会话保留已有 Explorer，启动新版 shell-host --desktop-session。只确认两块桌面、两条状态栏、三个 Dock 窗口和桥接进程存活。保留现有应用及登录策略，第五批完全接管仍未关闭。


## 141 双 Dock 连续让位（2026-12-29）

- crates/luma-ui/src/edge_shelf.rs 的 dwell_rise 使用连续衰减曲线。DwellRow::frame 在上冲接近顶点时开始横向推移，窄屏预让位与主推力重叠。仅在两个最小宽度无法并排时仍采用先退后入。
- apps/shell-host/src/main.rs 的 step_animations 限制跨屏 Dock 每帧最多推进 25 ms。原有 LUMA_DEBUG 动画慢帧日志保留。
- cargo test --locked --offline -p luma-ui -p shell-host -- dwell --test-threads=1 通过 20 项。含 60/120/144 Hz 时间采样验证交接期间的横向位移、边界、反向和缩放。release 编译通过。时间采样不代表真实双屏帧率。


## 142 副屏底边按相邻屏位置唤出 Dock（2026-12-29）

- shell-host 的 dock_dwell::Dwell::sample 按实际屏幕边界和垂直接边长度选邻屏。左右半区跨界重新计时，孤立边、角点和下方可穿越边缘不触发。同侧多屏先取共享边较长者，相同时优先靠下者。
- shell-host 的 open_dwell_dock 与 render_all_docks 使用邻屏的窗口和排序，luma-ui 的 edge_shelf::DwellRow::from_side 按可见宽度镜像布局。luma-settings 的 panels.rs 更新入口说明。
- cargo test --locked --offline -j 3 -p luma-ui -p shell-host -p luma-settings -- dwell secondary_dock_delay --test-threads=1 通过 24 项。包含主机屏幕坐标模拟、三屏、奇数宽度、过冲与边界。主机完全接管后确认模式 3、桌面兼容进程心跳递增、托盘归属及守护稳定，未操作用户指针，真实左右停留手感和 UWP 应用打开待验。


## 143 日用收尾与缺陷复核（2026-12-29）

按第 68、139 节和后续修复核对。不要求普通撤销跨启动持久化。以下检查针对未覆盖场景，不重跑已验证的基础功能。

| 批次 | 目前边界 | 实际操作与正确结果 |
|---|---|---|
| 一 | 标签交接异常、合并及替换的恢复边界，跨缩放显示器需现场确认 | 双栏中多选并滚动，跨屏拖标签。成功后前进后退、两栏选中和滚动位置不变，接收端中断时源标签仍在。合并目录或覆盖后撤销不能删目标原文件或后续修改，不能安全撤销时明确保留备份。播放中换标签、关闭窗格，旧媒体不再出声、文件可改名。 |
| 二 | 真实触控板、设备切换和跨屏反向 | 一次滚动手势不连翻多页，方向反转从当前位置接续。控制中心切换输出、返回再进，正确恢复设备及状态。副屏左右半区按邻屏触发，鼠标离开再折返不跳位。 |
| 三 | 卷离线后的日志残留、长时增量、大图库、扫描件无文字层 | 删除、改名、修改正文后仅出现最新结果。索引写入结束日志应回落，离线不删库。大图库跨页增删图片不重不漏，缩略图不串。没有文字层的 PDF 不保证正文可搜。 |
| 四 | ZIP 多份并行修改、Office 原版式、媒体解码与专属属性 | 外部修改并保存 ZIP 内文件后确认写回，重开内容相同。原包同时被修改则阻止覆盖、保留副本。检查复杂表格、分页、特殊媒体拖动播放及元数据重开结果。静态预览不等同 Office 原版式。 |
| 五 | 有挂起恢复失败样本。真实设备与提供程序未覆盖 | 冷启设置、商店、计算器，切页输入、最小化放置再打开，须能实际操作、无空壳或残留弹窗。商店滚轮流畅度单列。云端保留与释放后核对实际离线可读性。手机复制中拔线只重试失败项。异机只读账户可读不可写，断网应可退回。 |

旧账单列。普通和 Shift 右键真实打包扩展、多选去重、文件夹模板作用范围、驱动专用设置、特殊应用图标及托盘回调、Win+A 注册冲突、逐行 UIA 与真实触摸仍需逐项确认。任务管理器设置、文件菜单动画、桌面分组与跨屏 Dock 改动见 137、140–142。早期 DEFERRED_BACKLOG 的历史状态不作为当前缺陷计数。

- 输入。回退点 rollback/input143。删除 shell-host UI 线程额外的鼠标钩子。平台既有 luma-input-hooks 线程调用 shell_pointer_filter，使用 PostMessageW 投递外部按下。桌面第二击通过非阻塞交接，配对后的抬起归输入线程管理。沿用可开关输入日志的 host 分类。cargo test --offline --locked -p shell-host -p platform-win32 -- folder_click input_hooks outside_click dwell --test-threads=1 共 15 项通过。阻塞样本是锁竞争模拟，未证明商店滚动帧率。
- 索引。Engine::checkpoint_idle 仅归并现有应用库已提交 WAL，写锁、数据库标识与版本、卷身份及游标复核，忙则延后。索引协调线程清退连续两轮离线的卷，间隔至少五分钟检查非活跃库，冷建时推迟。手动入口 luma-files.exe cli checkpoint-idle J，仅接受单个盘符。日志 luma_files::index。隔离 LUMA_WAL_LAB 下 cargo test -p key-shell-file-engine --lib -- wal_ --ignored --test-threads=1 验证写锁、活跃读快照、游标及文件内容。
- 主机用本轮 release 文件管理器的 checkpoint-idle 分别处理 H、J。日志原为 94,290,352 和 964,162,432 字节，处理后均为零。目录总量从 9,002,376,968 降到 7,941,990,872 字节。两库大小不变，只读 quick_check 均为 ok 且各有一条有效卷检查点。未删除原卷库。文件管理器 CLI 输入限制和统计测试另有 2 项通过。


## 144 日用修复与 Dock 快扫（2026-12-29）

- 对齐 Win10 的高频操作，保留 Luma 的直达菜单。版本记录与设备验证分开。设置滚轮已获用户确认改善，UWP 恢复和商店改为日用观察。桌面二期、文件管理器深水区延后。
- Dock 图标使用 luma-ui/dock_hover 的连续趋近和有界扫过波形。shell-host 按真实槽位补点，列表变化时按身份保留进度。整栏让位、进退仍有弹性。24 槽长距离反向测试要求每项峰值大于 0.70 且不大于 1。需体验不同刷新率和分组变化。
- 索引服务用独立管道接入，空闲时一次 Shutdown 即可退出。file-engine/index_budget 对所有卷文件名主库设 8 GiB 增长预算，计入已提交页，临时文件、物理 WAL、正文索引和回收站另计。已有超额不强删，增长事务回滚并等待重试。离线缓存按最后修改时间 30 天，主库使用率达到 95% 时 7 天，检查卷标识、写锁、旁文件和独占读后送回收站。回收站仍占用磁盘。测试仅用私有管道、隔离内存库和逻辑条件，未清理主机。
- 仅完全接管下 Win+A 注册返回 1409 时启用输入线程兜底。托盘保留标准回调顺序，补 GUID 注册后省略 GUID 的唯一匹配更新、版本和删除。已就绪的持久壳异常退出，守护进程复核恢复请求与接管状态后限重试一次，失败走原恢复路径。未实际中断日用进程。
- 文件菜单按冻结目标预置同目录 1–64 张图片的打印命令，执行复用隔离向导，异步回包去重。luma-ui/file_grid 与 luma-files/renderer 共用图标槽和名字热区，选中项保留整行右键。异步补项只刷新浮层，同帧列表动画不重复提交菜单。实际高负载下的帧间隔和打印向导留待体验。
- 开始菜单由 luma-ui/start_frame 提供应用列表中心缩放、字母格相位和命中，gpu-raw 绑定绘制。luma-ui/start_tiles 按强调色调整白字对比度，shell-host 绑定控制中心、Windows 设置及 Luma 设置。右键切换 1×1 和 2×1、取消固定，空白菜单恢复常用入口。尚无 Win10 的 2×2 大磁贴、实时内容和完整分组编辑。luma-settings 的开始菜单位置可选自动、Dock 上方、开始按钮旁。luma-ui/terminal_emblem 和 title_bar 共用无黑色描边的透明图标。
- 定向检查在仓库根运行 `cargo test --locked --offline -j 2 -p key-shell-file-engine -p luma-ui -p platform-win32 -p shell-host -p luma-files -p gpu-raw -p shell-protocol -p luma-settings -p shell-watchdog -p tray-bridge -- dock_ edge_shelf:: async_menu menu_frame hover_debounce file_grid index_storage photo_ menu_model row_name context_target tray_ start_ letter_ tiles jump_grid session_ index_budget idle_shutdown dock_hover sweep_across control_fallback pure_commands terminal_emblem index_daemon --test-threads=1`。本轮通过 188 项，2 项依赖客机图标样本的用例跳过，非全部工作区测试。未实测第三方托盘闪烁、物理热键和崩溃恢复。回退点 rollback/daily144，未更改登录策略。
