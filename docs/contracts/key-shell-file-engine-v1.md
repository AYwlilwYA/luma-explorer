# key-shell 文件管理底座接口契约 v1.0.0

关键词 · Explorer 替代、文件管理、无界面接口、Windows Shell、NTFS MFT、USN Journal、索引写线程、异步事件

## 1. 目标与交付边界

key-shell 已完成任务栏与桌面替代。本契约定义现代文件管理器的 Windows 底座。网页端负责主 UI、交互与动效，底座提供异步查询、操作、状态和事件。现有任务栏、桌面与未来文件管理 UI 可以共用同一套接口。底座允许通过单独的用户态进程部署，调用方式由集成层决定。

搜索固定采用 **NTFS MFT 基线 + USN 增量 + 自有索引库**。一个专用线程独占索引写入，查询在独立执行队列读取已提交快照。**禁止使用 Windows Search，包括作为降级路径。** 默认索引范围是获准访问的本机 NTFS 卷，其他对象仍可浏览，搜索能力由对象或位置明确报告。

目标能力覆盖 Explorer 的文件管理场景。后端按位置、对象、系统组件和当前权限报告能力，UI 可以接入完整模型，并据此决定控件状态。本文定义接口行为，具体 Windows 功能须通过验收矩阵确认。

## 2. 对象、版本与能力

| 类型 | 契约 |
|---|---|
| `LocationRef` | 不透明位置引用。可通过绝对本地或 UNC 路径、已知文件夹标识、上次会话的定位信息或现有对象引用解析。覆盖本地卷、共享、虚拟目录、库、回收站、设备与归档。 |
| `ItemRef` | 不透明对象及目录项引用，供选中、操作、属性查询。快照内稳定，跨快照优先保留后端能证明的身份连续性，可通过变更事件提供重映射。过期对象返回 `StaleReference`。 |
| `Entry` | 至少包含 `item`、`displayName`、`kind`、`capabilities`。`fileSystemPath`、大小、时间、云状态与图标令牌可空。磁盘名称与展示名称分别保存。 |
| `Capabilities` | 逐项报告 `supported`、`unsupported`、`interactionRequired` 或 `unknown`。查询能力适用于位置，写入与命令能力适用于对象或选集。实际执行时重新检查权限和对象身份。 |
| `SnapshotId`、`Cursor` | 不透明标识。游标绑定调用会话、查询参数和快照。使用约定排序及稳定的末级排序键，翻页无重项、漏项。过期返回 `SnapshotExpired`。 |
| `RequestId`、`OperationId` | 分别标识一次查询和一项写操作。可用于关联回包、进度和错误。多个窗格、标签页与并发请求各自拥有独立订阅。 |

NTFS 后端以卷身份与完整文件引用号识别文件对象，以父目录及名称区分该对象的不同硬链接入口。每个入口可以独立出现、选中、重命名或移除。路径、列表行号、盘符和数据库行号均不得单独充当对象身份。写操作校验用户选中的入口与当前对象，发现路径被替换、卷已换挂或入口已消失时返回 `StaleReference`，交由调用方刷新。Shell 虚拟对象允许缺少文件系统路径。 [Shell 命名空间](https://learn.microsoft.com/windows/win32/shell/namespace-intro) · [NTFS USN 记录](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-usn_record_v2) · [硬链接枚举](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-findfirstfilenamew)

`getContractInfo()` 返回版本、可用能力和分页限制。1.x 的兼容变更可以追加可选字段和能力，既有字段和状态语义保持稳定。调用方对未知能力或事件保留通用处理路径。传输层可使用本地 Rust 类型或 IPC，双方应以本契约的字段和语义为准。线程绑定对象、原始 PIDL 和裸句柄留在各自的宿主进程内。

## 3. 供 UI 调用的接口

所有可能等待 OS、设备、磁盘或网络的调用均异步，事件可按批次交付。下表的名称是跨团队逻辑接口。

| 接口 | 返回及行为 |
|---|---|
| `getContractInfo()` | `ContractInfo`，包含契约版本、能力发现和支持的参数。 |
| `getPlaces()` / `resolveLocation(locator)` | 根位置、父级/导航链、可重新解析的定位信息和能力。已知位置以系统标识解析，离线位置可返回明确状态。 |
| `listEntries({requestId, location, view, cursor?, limit})` | `Page<Entry>`，按请求的筛选、排序和字段投影读取目录。每次重新打开或刷新建立新快照。 |
| `watchLocation({location, sinceSnapshot?})` | 目录事件流，携带序号。事件类型有 `Upserted`、`Removed`、`Renamed`、`ResetRequired`。支持从给定快照衔接，无法衔接时发 `ResetRequired`，调用方重新枚举。 |
| `getProperties({items, keys})` | 批量按键取属性，逐项返回可用值、暂不可用或错误。支持详情、列选择、卷容量和权限等能力。 |
| `getVisuals({items, kind, size, policy})` | 异步图标、缩略图或预览资源引用。`cacheOnly` 适合滚动，`allowWork` 可提取新资源，云文件内容下载需显式请求。原生交互型预览通过宿主能力协商。 |
| `searchEntries({requestId, scope, query, sort, cursor?, limit})` | `SearchPage`，返回 `Page<Entry>`、逐位置覆盖状态及可用索引版本。输入变化时可立刻启动新查询。 |
| `getIndexStatus(scope)` / `watchIndex(scope)` | 查询或订阅卷级状态、已提交版本与更新时间。可用时报告进度，将初建和追赶区分开。 |
| `cancelRequest(requestId)` | 幂等、协作式取消读请求。调用方按 `requestId` 忽略已经在途的旧结果。 |
| `startOperation(request)` | 受理后返回 `OperationId`。同一调用会话重试同一幂等键与同一请求时返回既有操作。键相同而参数不同返回 `Conflict`。 |
| `watchOperation(id, afterSequence?)` / `getOperation(id)` | 流式返回进度和终态，也可通过 `getOperation` 恢复当前状态。事件超过保留范围时返回最新快照和 `ResetRequired`。 |
| `answerInteraction(id, challengeId, decision)` | 提交该冲突或授权请求的决定。使用一次性挑战，应用前复核对象、目标和权限。 |
| `cancelOperation(id)` | 幂等地请求取消。取消提交后仍报告已经发生的改动和未执行的项。 |
| `listCommands(selection)` / `invokeCommand(request)` | 查询可用的系统及应用命令，并请求打开、打开方式、属性或扩展命令。临时命令令牌绑定选集和会话。 |
| `createTransfer(selection, intent)` / `receiveTransfer(transfer, target, intent)` | 交换剪贴板及拖放的数据引用和允许的动作。调用层通过 OLE 与 Explorer 等其他进程互操作，并反馈最终采用的复制、移动或链接动作。 |

`Page<T>` 包含 `requestId`、`snapshotId`、`items`、可空 `nextCursor`。没有后续页时 `nextCursor` 为空。每个成功页面内部顺序固定。在目录高频变化或当前搜索权限变化时，可使游标过期，避免把新旧快照拼起来。快照具有有界生存期，UI 根据 `SnapshotExpired` 重新请求并用可比对的对象引用恢复选择与滚动锚点。

`watchLocation` 和 `watchIndex` 先给起始状态，再发单订阅有序事件。`Renamed` 可携带旧引用、新引用与父位置供 UI 对齐动效。发生事件丢失、缓冲区溢出或数据源重连时，通知 `ResetRequired` 或卷状态变化。目录当前视图和索引搜索的更新分别跟踪。 [目录变更缓冲区行为](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-readdirectorychangesw)

## 4. MFT 搜索和独立索引写线程

### 4.1 查询语义

- `scope` 支持所有已启用 NTFS 卷、指定卷集合、指定目录子树。多路径虚拟位置只有能解析出明确的 NTFS 范围时才参与，结果报告实际覆盖范围。
- `query` 支持 `name` 或 `path` 字段，匹配方式 `exact`、`prefix`、`contains`。支持扩展名、对象类型和隐藏项策略筛选。默认名称 `contains`，默认忽略大小写，按 Windows 规则实现。保留原始名称，两个仅大小写不同的有效入口均可返回。长路径和中文单字、双字属于正常用例。
- 大小、修改时间等字段需要额外属性数据，用能力明确标识对应筛选和排序是否可用。支持某项筛选时，必须在生成结果页之前处理它。文件正文搜索单独报告能力，MFT 查询只提供名称、路径与已经确认的元数据。
- `sort` 至少支持确定性的名称排序。查询范围和查询参数固定时，同一快照的结果顺序稳定。`SearchPage` 只包含当前用户有权发现的目录项，覆盖状态、计数及排序也遵循同一可见性规则。
- 每个 `SearchPage` 都返回与快照绑定的 `coverage`。状态包含 `building`、`catchingUp`、`ready`、`rebuilding`、`unsupported`、`accessDenied`、`offline`、`error`。按实际卷或无法映射的请求范围标明 `searched`、`asOf`（已读快照的发布时间）、`indexVersion`（如有）。全部范围均以 `ready` 版本参加查询时标记 `complete=true`。索引无命中和范围不可搜索能明确区分。
- UNC、FAT/exFAT、MTP 等非 MFT 范围照常浏览，默认在索引搜索中显示 `unsupported`。卷断开或权限关闭时返回相应状态。MFT 搜索请求没有隐式递归扫描。

### 4.2 初建、增量与故障恢复

1. **初建。** 按卷读取 `UsnJournalID` 和 `NextUsn` 作为扫描起点，通过 `FSCTL_ENUM_USN_DATA` 取得 NTFS MFT 基线。写入未发布的索引代。随后从记录的起点回放 USN 变化并消解与扫描过程中发生的重叠，追到本轮水位后原子发布。扫描或追赶阶段遇到断档时丢弃该未发布代并安排重建。 [MFT 枚举](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_enum_usn_data) · [USN 日志标识](https://learn.microsoft.com/en-us/windows/win32/fileio/using-the-change-journal-identifier)
2. **增量。** 专用线程独占索引写入。每批目录项变化、索引版本及 `(卷身份, UsnJournalID, nextUnreadUsn)` 在同一事务提交。提交后再发版本事件。读取器只读已提交快照，每个查询可取消。单卷断开或重建应隔离在该卷，继续服务其他卷和浏览请求。 [读取 USN 记录](https://learn.microsoft.com/en-us/windows/win32/fileio/walking-a-buffer-of-change-journal-records)
3. **名称和层级。** 保留父子关系和独立硬链接入口。目录改名或移动靠层级关系驱动子孙的路径和路径匹配更新。USN 的旧名/新名可能跨读批，处理后再发布可见状态。遇到硬链接变化或记录信息不足，重新读取相关名称和父级来校正。连接点、符号链接及云占位文件保留各自语义，索引遍历有环路边界。 [USN 旧名、新名与硬链接记录](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-fscc/d2a2b53e-bf78-4ef3-90c7-21b918fab304)
4. **恢复。** 重启从已提交的 `nextUnreadUsn` 继续。日志换代、检查点已卷走、卷身份改变或库损坏时重建该卷。重建时允许查询仍然挂载且授权有效的上一代，并标记 `rebuilding` 和 `complete=false`。冷启动且没有可用代时返回覆盖状态。库和搜索内核的选择以基准结果为准。
5. **权限。** 直接读取卷的权限边界单独处理。key-shell 和普通文件操作以当前用户身份运行。索引能力缺权限则报告 `accessDenied`。以后如提供权限代理，它仅能对获准的卷读取索引数据，原始卷索引与暴露给调用方的结果隔离。路径、名称、命中数量和事件均执行调用者可见性检查。权限判断失败或缓存失效时关闭对应可见范围。启动、浏览和搜索请求不得隐式创建 USN 日志或请求提权。 [卷句柄权限](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew) · [文件访问权限](https://learn.microsoft.com/en-us/windows/win32/fileio/file-security-and-access-rights)

## 5. 文件操作与系统交互

| 能力组 | 接口行为 |
|---|---|
| 新建、批量更名、复制、移动 | 校验所选目录项，操作目标必须明确。处理同名时使用请求指定的 `ask`、`skip`、`keepBoth` 或 `replace`。省略策略等价于 `ask`。跨卷移动按可能部分完成处理，反馈源和目标的实际状态。 |
| 回收、还原、永久删除、清空回收站 | 使用不同操作类型。回收不可用返回 `RecycleUnavailable`，源保留。永久删除和清空操作需要明确指定。批量还原遵循目标冲突策略。 |
| 撤销和重做 | 仅针对有可靠逆操作的已完成项，返回可撤销范围。重放前校验对象、目标位置与冲突。覆盖造成的不可逆状态以能力和结果暴露。 |
| 文件属性与系统集成 | 通过能力开放文件关联、快捷方式、属性、权限、共享、驱动器操作、归档与解包。云占位与设备传输按对应提供方能力报告。原生系统交互必须由调用方显式允许并提供所需的宿主上下文。 |

`OperationRequest` 至少包含 `idempotencyKey`、`kind`、`items`，按操作带 `destination`、`name`、`conflictPolicy` 或其他显式参数。默认只返回结构化 `NeedsInteraction`，包含 `challengeId`、所涉条目和允许决定。底座在需要原生 UI 而调用方未授权时返回 `interactionRequired`。确认超时或目标已变化时，返回 `InteractionExpired` 或 `StaleReference`。

状态由 `Queued`、`Running`、`NeedsInteraction` 转入 `Succeeded`、`Partial`、`Failed`、`Cancelled` 或 `OutcomeUnknown`。终态包含逐项结果（完成、跳过、失败、取消或未执行）、相关源与目标引用、错误分类及可用的重试线索。进度使用已处理项数和可确定的字节数，未知总量留空。批量状态为 `Partial` 时仍需报告已完成的项。进程崩溃、连接断开或外部提供方响应丢失后，如尚未核实磁盘或设备最终状态，返回 `OutcomeUnknown`，禁止自动重放尚未对账的写操作。幂等键的进程重启前后语义必须由执行端记录或明确返回该状态。 [IFileOperation 的中止判定](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperation-getanyoperationsaborted)

错误最少包含 `code`、`retryable`、`requestId` 或 `operationId`，可附 `item`、原生错误码。常见代码包括 `Unsupported`、`AccessDenied`、`NotFound`、`StaleReference`、`SnapshotExpired`、`Offline`、`Busy`、`Timeout`、`Cancelled`、`Conflict`、`InteractionExpired`、`RecycleUnavailable` 和 `OutcomeUnknown`。错误本地化由 UI 负责。

## 6. UI 性能与联调验收

- **即时响应。** 浏览、搜索、逐行属性、图像、COM 扩展和网络调用均在 UI 线程以外运行。按需加载图标、属性和预览，目录首屏只依赖快速字段。对查询和进度施加有界队列及背压，给首屏读取与新查询优先级，进度可以合并，关键状态和终态需要可回读。
- **列表与动效。** UI 按 `ItemRef` 保存选择，按 `Entry` 投影与 `Renamed` 做差量。快速切目录或连续输入时，按 `requestId` 只应用最新一代请求的结果。引擎以真实结果、状态和事件驱动动效，启动新搜索或重新分页不必等待正在运行的旧请求。
- **可测量。** 分别记录目录首批、热索引搜索首批及 P50/P95/P99、事件新鲜度、取消确认、CPU、内存、磁盘写入和队列长度。候选目标为本机 NVMe、100 万可见目录项、热索引返回前 100 条 P95 ≤ 100 ms，持续写入时也需单独报数。该目标待基准校准。验收需注明硬件、数据分布、冷暖缓存和更新负载，包含中文短词、宽范围命中和连续改键。
- **故障注入。** 覆盖索引初建期间并发移动、目录改名后的子孙路径搜索、多硬链接、只改大小写、同路径异对象、USN 卷走、断电重启前后检查点、卷拔插、非 NTFS、UNC 卡顿、监听溢出、权限撤回、重复请求、取消/部分成功、回收失败和冲突重试。检验后台负载下浏览和已有卷查询仍可用。
- **诊断。** 沿用 key-shell 现有日志设施，事件携带请求号、卷状态、索引版本、耗时及原生错误码，可按模块调级。默认省略完整路径、搜索词与权限代理的原始数据。

## 7. 版本交接与附带打包

- 网页端以 `v1.0.0` 开发主 UI。可以先用模拟数据联调目录页、竞态取消、覆盖状态、冲突选择及文件操作终态。真实实现适配到同样的接口和错误状态。
- 后续网页端 ZIP 交付应逐字节带上本契约，包内固定路径 `docs/contracts/key-shell-file-engine-v1.md`（相对于交付包的产品根，例如 `my-shell/`）。在交付说明列出契约版本、包内路径、SHA-256、已联通能力及模拟或待验收能力。对外语义有变更时与双方同步契约版本。
- 联调框架、存储格式、线程调度实现和 IPC 传输由实现方根据契约及基准选择。用户已确定的 MFT 搜索、独立索引写线程、网页端 UI 职责和随包交付规则按本版执行。
