# 天启 MCP 网关概念模型与目标设计

> 文档状态：目标设计草案（当前已落地只读 MVP 子集）  
> 文档版本：v0.1  
> 编制日期：2026-12-18  
> 架构基线：[总体设计](../rust-ai-gateway-design.md)、[架构与 AI 编码规范](architecture.md)  
> 适用范围：REST API 注册为 MCP 工具、MCP 服务组合与发布、工具权限控制和受控执行  
> 实现说明：本文描述目标能力，不代表全部已经实现。当前已实现 REST Operation/工具版本/服务 Release/策略 Release 控制面与 `/admin/mcp` 管理后台、Streamable HTTP 的 `initialize`/`tools/list`/`tools/call`、默认拒绝的组级服务与工具版本授权、固定只读 GET REST 映射、运行时快照和执行记录；当前契约见 [MCP 只读 MVP 契约](mcp.md)。上游凭证注入、写工具与审批/幂等/对账、OpenAPI 自动导入、用户类型/AgentRef、ABAC、Casbin、Redis、KMS/Vault 和 OpenTelemetry 导出仍未实现。

## 1. 背景与目标

天启 MCP 网关定位为 **MCP 资产控制面与默认拒绝的 MCP 执行数据面**，而不是任意 URL 转发代理。

平台需要解决三个核心问题：

1. **在线配置 MCP 工具**：将经过筛选的企业 REST Operation 注册为工具，配置输入输出 Schema、固定映射、风险等级和凭证引用。
2. **发布 MCP 服务**：将一组确定版本的工具组合为逻辑 MCP 服务，通过不可变 Release 和运行时快照对外提供。
3. **控制 MCP 工具权限**：按已登记 User、用户组、租户、服务、工具版本和规范化参数实施默认拒绝的细粒度授权；User 通过属性区别人类员工和数字员工，Agent 作为调用来源，不要求登记，也不作为独立授权主体。

### 1.1 设计目标

- 工具定义、执行绑定和对外服务分离，支持复用与独立演进。
- 已发布的工具、服务和策略不可原地修改，变更可审计、可回滚。
- 新工具、新服务和新版本默认无调用权限。
- `tools/list` 只控制可见性，每次 `tools/call` 都必须重新授权。
- 数据面通过完整本地快照执行，避免每次调用查询全部资产和策略。
- 凭证、目标地址、HTTP Method 和 Header 白名单由受控资产决定，调用方不可覆盖。
- 企业写操作具备审批、幂等、执行流水、超时未知和对账能力。

### 1.2 一期边界

一期建议支持：

- REST API 到 MCP Tool 的注册式转换。
- MCP Streamable HTTP。
- `initialize`、`tools/list`、`tools/call` 的最小协议闭环。
- User 的统一登记、主体认证授权及用户组授权，通过属性区别人类员工和数字员工；Agent 仅作为调用来源记录。
- 只读工具优先，随后开放明确白名单的有限写工具。
- 数据面无状态优先部署。
- 近期不建设跨节点 MCP 会话恢复、SSE 断点续传或长任务恢复；连接中断后重新建立会话，写操作仍保留执行记录、幂等和 `unknown` 对账。

一期不包含：

- 任意 `url + method + headers + body` 的通用调用工具。
- 默认将整份 OpenAPI 的全部 Operation 自动发布。
- Agent 推理、任务规划、提示词编排或工作流引擎。
- 替代企业 IdP、KMS/Vault、SIEM 或下游业务系统的数据权限。
- 未经验证的跨节点 MCP 会话恢复、断点续传和长时间任务承诺。

后续接入已有 MCP Server 时，可增加 `RemoteMcpBinding`，复用本文的服务、策略和执行模型。

## 2. 总体架构

```text
管理后台
   │
   ▼
MCP 控制面
├─ REST 资产与凭证引用管理
├─ 工具配置、Schema 校验、工具版本发布
├─ MCP 服务编排、差异预览、服务发布
├─ User 登记维护
├─ 主体/分组授权与策略发布
└─ 审计、执行记录、禁用与紧急撤权
   │ PostgreSQL 事务 + 变更通知
   ▼
完整运行时快照 ◀──周期全量校准── PostgreSQL
   │ 原子替换
   ▼
MCP 数据面
├─ 主体认证与 InvocationContext 构建
├─ Agent 调用来源记录
├─ initialize / tools/list / tools/call
├─ User 主体授权
├─ 参数规范化、ABAC、限流与风险控制
├─ 固定 REST 映射、受控凭证注入
└─ 执行流水、审计与遥测
   │
   ▼
企业 REST API
```

### 2.1 控制面职责

- 统一登记维护 User，通过 `type` 区别人类员工和数字员工，管理其状态、访问凭证所属关系和授权关系。
- 管理 REST 资产、OpenAPI 来源、Operation 和凭证引用。
- 创建和编辑工具草稿，执行 Schema 编译、引用校验和转换预览。
- 发布不可变工具版本。
- 组合工具版本，发布 MCP 服务 Release。
- 发布完整策略版本，管理工具禁用、服务禁用和紧急撤权。
- 查询配置审计、调用执行记录和写操作对账状态。

### 2.2 数据面职责

- 验证 OIDC 用户身份或 API Key，构建可信的 User 主体、Agent 来源、租户和任务上下文。
- 从本地快照解析当前服务 Release、工具版本、固定绑定和策略版本。
- 执行工具发现过滤、逐次调用授权、参数校验、配额和限流。
- 根据固定绑定调用企业 REST API，并注入受控凭证。
- 处理超时、取消、背压、响应过滤、执行流水和审计。

### 2.3 存储边界

- PostgreSQL 是资产、版本、策略、审批、执行和审计的权威存储。
- 本地快照是可重建的运行时只读视图，不是第二份权威配置。
- Redis 如后续引入，只用于可重建缓存、限流、短时协调和变更通知。
- 凭证由受控凭证解析器或 KMS/Vault 提供，不进入本地资产与策略快照。

## 3. 核心概念模型

```mermaid
erDiagram
    TENANT ||--o{ USER : contains
    TENANT ||--o{ USER_GROUP : contains
    USER }o--o{ USER_GROUP : joins
    USER ||--o{ ACCESS_CREDENTIAL : owns

    REST_API ||--o{ REST_OPERATION : declares
    REST_API ||--o{ CREDENTIAL_REF : owns

    MCP_TOOL ||--o{ MCP_TOOL_VERSION : versions
    MCP_TOOL_VERSION ||--|| TOOL_BINDING : binds
    REST_OPERATION ||--o{ TOOL_BINDING : targeted_by
    CREDENTIAL_REF |o--o{ TOOL_BINDING : selected_by

    MCP_SERVICE ||--o{ MCP_SERVICE_VERSION : versions
    MCP_SERVICE ||--o| MCP_SERVICE_VERSION : current_release
    MCP_SERVICE_VERSION ||--o{ SERVICE_TOOL_EXPOSURE : contains
    MCP_TOOL_VERSION ||--o{ SERVICE_TOOL_EXPOSURE : selected_by

    POLICY_RELEASE ||--o{ POLICY_RULE : contains
    USER ||--o{ POLICY_RULE : receives
    USER_GROUP ||--o{ POLICY_RULE : receives
    MCP_SERVICE ||--o{ POLICY_RULE : scopes
    MCP_TOOL_VERSION ||--o{ POLICY_RULE : authorizes

    USER ||--o{ EXECUTION_RECORD : authenticated_as
    MCP_SERVICE_VERSION ||--o{ EXECUTION_RECORD : executes
    MCP_TOOL_VERSION ||--o{ EXECUTION_RECORD : invoked_as
    POLICY_RELEASE ||--o{ EXECUTION_RECORD : decides_with
```

### 3.1 身份与隔离

| 概念 | 职责与关键属性 |
|---|---|
| `Tenant` | 资产、主体、策略和执行记录的隔离边界。当前工程仍按单租户运行，本文仅预留目标模型 |
| `User` | 统一登记、认证和授权的组织员工主体；关键属性包括 `user_id`、`type = human \| digital`、所属组织、状态和凭证关系；不接受客户端自报身份作为可信主体 |
| `UserType` | User 的分类属性：`human` 表示人类员工，`digital` 表示数字员工；数字员工同时是一类特殊 Agent，但不另建授权主体 |
| `UserGroup` | 主体授权的主要载体，可按组织规则包含不同类型的 User，直接授权仅用于少量例外 |
| `AgentRef` | MCP 调用来源值对象，可由调用方提供，无需登记，不作为独立授权主体；普通 Agent 的来源标识属于声明信息 |
| `AccessCredential` | 绑定 User 的访问凭证，一期为 OIDC 身份或 API Key；API Key 权限不得超过所属主体权限 |
| `InvocationContext` | 本次调用的认证 User、AgentRef、认证方式、凭证、租户、任务范围、风险、资产版本和策略版本 |

`User` 回答“谁获得授权”，`AgentRef` 回答“调用方声明通过哪个 Agent 发起”。人类员工和数字员工共用 User 模型，`type` 只负责分类，不天然带来权限差异。普通 Agent 不需要登记，其来源标识不能作为安全身份；数字员工通过已登记的 User 和绑定凭证获得可信身份，其 User ID 可同时作为自主调用时的 Agent 标识。

### 3.2 REST 与工具资产

| 概念 | 职责与关键属性 |
|---|---|
| `RestApiAsset` | 企业上游系统；固定 Base URL、所属租户、启禁用状态、OpenAPI 来源和目标安全策略 |
| `RestOperation` | 明确允许使用的 Operation；固定 Method、Path 及来源文档修订号 |
| `CredentialRef` | 上游凭证引用，不向前端返回明文；按只读、写入等最小权限拆分 |
| `McpToolAsset` | 工具稳定身份，例如 `invoice.query`；保存负责人和启禁用状态 |
| `McpToolVersion` | 不可变工具定义；版本、描述、输入输出 Schema、风险等级和 `read/write` 副作用 |
| `ToolBinding` | 工具版本到 REST Operation 的固定映射；参数映射、响应过滤、凭证引用和超时策略 |

工具版本与绑定的关系在一期是一对一，但概念上保持分离：工具定义描述“对模型暴露什么”，绑定描述“如何受控执行”。

### 3.3 MCP 服务与发布

| 概念 | 职责与关键属性 |
|---|---|
| `McpService` | 对外稳定的逻辑服务身份；名称、租户、负责人、启禁用状态和当前 Release |
| `McpServiceVersion` | 服务配置版本；状态为 `draft → published → retired`，已发布版本即 Release |
| `ServiceToolExposure` | 服务版本中选择的确切工具版本，以及向 MCP Client 暴露的公开工具名 |
| `RuntimeSnapshot` | 当前服务 Release、工具版本、固定绑定、启禁用状态和策略 Release 的完整只读视图 |

`ServiceToolExposure` 回答的是：哪个服务版本，以什么公开名称，暴露哪个工具的哪个版本。它不是对工具定义的复制。

### 3.4 授权、执行与审计

| 概念 | 职责与关键属性 |
|---|---|
| `PolicyRule` | `user + tenant + object + action + condition + effect` |
| `PolicyRelease` | 一组完整、不可变、可原子切换的策略 |
| `ExecutionRecord` | 认证主体、AgentRef、认证方式、服务/工具/策略版本、授权结果、执行状态、耗时、幂等和对账信息 |
| `AuditEvent` | 配置、发布、授权和禁用等管理操作审计，不与普通调用流水混用 |
| `Approval` | 高风险调用审批，绑定规范化后的具体操作和参数 |
| `Reconciliation` | 上游写调用结果未知时的查询、对账和人工处置记录 |

默认不记录工具原始参数、工具输出、Prompt、Authorization、API Key、Cookie 或凭证。确需内容采集时，必须另行设计开关、脱敏、加密、访问审计和保留策略。

## 4. 领域不变量

### 4.1 工具与绑定

1. `ToolBinding` 的目标只能来自已登记且启用的 `RestOperation`。
2. 调用方不能覆盖 Base URL、Method、Path 模板、凭证和允许的 Header。
3. Schema、目标 Operation、凭证、风险等级或副作用变化，必须创建新工具版本。
4. 已发布工具版本不可原地修改。
5. 凭证引用必须与目标 REST 资产属于同一租户，并满足资产归属关系。
6. 新工具和新版本默认没有任何数据面调用权限。
7. 工具禁用是独立的全局 kill switch，即使历史服务仍引用它，也必须拒绝调用。

### 4.2 服务与 Release

1. 同一服务版本内公开工具名唯一。
2. 同一服务版本内同一个工具身份只暴露一次；需要不同数据范围时优先拆成不同服务。
3. 服务发布前，被引用工具版本必须已发布，相关工具、REST 资产和凭证引用必须有效。
4. 服务发布不自动继承或生成工具权限。
5. `current_release` 只能指向同服务、完整校验通过的已发布版本。
6. 服务禁用优先于所有版本和权限配置。
7. 回滚是一次新的、经过审计的 Release 切换，不修改历史版本。
8. 若旧 Release 引用的工具已经禁用，不得直接回滚到该 Release。

### 4.3 策略与执行

1. 默认无匹配策略即拒绝，明确拒绝优先于允许。
2. 参数先通过 JSON Schema 校验并规范化，再参与 ABAC 判断。
3. 策略只能由受控管理面发布，调用方和模型不能提交可执行策略表达式。
4. 工具授权不能替代数据行、字段或下游业务权限。
5. 数据面必须记录实际使用的服务 Release、工具版本和策略 Release。
6. 非幂等写调用超时后记录 `unknown`，先对账，不盲目重试。
7. 每次数据面调用必须且只能解析出一个已登记且启用的 User，`type` 必须为 `human` 或 `digital`。
8. User 由已验证的 OIDC 身份或 API Key 所属关系决定，不能由 `agent_id` 或其他调用参数切换。
9. 普通 Agent 无需登记，其标识只作为声明的调用来源，不参与授权，也不能作为可信程序身份。
10. 数字员工以自身身份自主调用时，使用其 User 绑定的凭证，User ID 可同时作为其 Agent 标识。
11. 数字员工代表人或其他数字员工调用属于委托授权，不因 Agent 标识而隐式成立；一期默认不支持，后续需单独设计。

## 5. 在线配置与发布流程

### 5.1 工具配置与发布

```text
登记 REST 资产和凭证引用
→ 导入指定 OpenAPI 修订
→ 选择允许开放的 Operation
→ 创建工具草稿版本
→ 配置输入输出 Schema、参数映射、响应过滤和风险等级
→ Schema 编译、安全校验与转换预览
→ platform_admin 明确发布工具版本
→ 生成不可变版本和审计事件
```

OpenAPI 导入只用于生成草稿，不等于审核或发布。文件上传、复杂 multipart、非 JSON 协议和回调应作为专项适配，不纳入普通自动转换承诺。

### 5.2 MCP 服务组合与发布

```text
创建 MCP 服务草稿版本
→ 选择确切的 ToolVersion
→ 配置公开工具名、传输和认证要求
→ 校验引用、重名、租户和启禁用状态
→ 预览与上一 Release 的差异
→ platform_admin 明确发布
→ PostgreSQL 单事务保存 Release、current_release 和审计
→ 发出变更通知
→ 各节点加载完整快照并原子切换
```

每个节点只有在完整快照加载并校验成功后，才原子切换到新 Release。通知丢失时依靠版本检查和周期全量校准恢复。

### 5.3 策略发布

策略可以与服务 Release 分开发布，但必须遵守以下安全顺序：

- 服务先发布、策略后发布时，新工具因默认无权限而不可调用。
- 策略先发布、服务后发布时，由于服务或工具版本尚不可执行，也不会形成可用入口。
- 工具升级后不自动继承旧版本授权，管理员必须明确确认新版本的授权。
- 紧急禁用和撤权不等待下一次常规服务发布。

## 6. 权限模型

### 6.1 User、访问凭证与 AgentRef

一期以统一登记的 User 作为认证授权主体，通过 `type` 区别人类员工和数字员工。User 必须先登记并保持启用，访问凭证决定本次调用的 User：

| 调用模式 | 访问凭证所属 User | 授权主体 | AgentRef 语义 |
|---|---|---|---|
| 人类员工通过普通 Agent 调用 | `type = human` | 该人类员工 User | 调用方声明的来源，不要求登记 |
| 数字员工自主调用 | `type = digital` | 该数字员工 User | 可使用数字员工的 User ID |
| 数字员工代表人调用 | 需要另行定义委托凭证和规则 | 不能仅凭 AgentRef 判断 | 一期默认不支持 |

OIDC 和 API Key 是两种认证方式，不改变授权主体模型：

- OIDC 用户身份映射到已登记 User。
- API Key 必须绑定一个已登记 User，其有效权限是所属 User 当前权限与 API Key 自身 scope 的交集。
- `agent_id` 不决定授权主体，不扩大或缩小 User 权限。
- 普通 Agent 不要求登记，因此普通 AgentRef 只能用于来源记录和低信任诊断，不能作为不可抵赖的审计身份。

### 6.2 授权元组与对象

建议授权输入为：

```text
(user, tenant, object, action, normalized_arguments, context)
```

工具对象使用稳定逻辑标识：

```text
mcp:{service_id}/tool:{tool_id}@v{version}
```

权限绑定服务中的确切工具版本，而不是可能变化的数据库行 ID 或展示名称。

### 6.3 动作划分

| 对象 | 动作 | 用途 |
|---|---|---|
| MCP Service | `use` | 允许初始化并访问该服务 |
| MCP Tool | `discover` | 允许在 `tools/list` 中看见工具 |
| MCP Tool | `invoke` | 允许执行 `tools/call` |
| 工具、服务、策略 | `manage` | 创建和编辑草稿 |
| 工具、服务、策略 | `publish` | 发布不可变版本 |
| 工具、服务 | `disable` | 紧急禁用 |

可规定 `invoke ⇒ discover`，避免“可以调用但无法发现”的无效授权；明确拒绝仍然优先。

一期管理面可复用固定角色：`platform_admin` 负责配置、发布、授权和禁用，`auditor` 负责审计查询，`viewer` 按现有管理面约定只读。服务端授权是最终边界，前端按钮隐藏不是权限控制。

### 6.4 有效权限

```text
允许调用 =
    已登记且启用的认证 User 或其用户组允许
    ∧ 访问凭证自身 scope 允许
    ∧ 租户一致
    ∧ 当前任务范围允许
    ∧ 服务已发布且启用
    ∧ 工具版本属于当前服务 Release 且工具启用
    ∧ 规范化参数满足 ABAC 条件
    ∧ 风险、审批、配额和限流检查通过
    ∧ 下游业务系统允许
```

普通 Agent 不参与独立授权。人类员工和数字员工都按认证得到的 User 及其用户组权限执行，`type` 可作为必要的 ABAC 输入，但不自动产生允许或拒绝。访问凭证可以进一步收窄权限，但不能放大所属 User 权限。

### 6.5 工具发现

```text
验证 OIDC 身份或 API Key 并解析已登记 User
→ 记录 AgentRef，但不将其作为授权主体
→ 校验 User 的 service.use
→ 计算 User 的 discover 权限
→ 只返回当前 Release 中可发现且启用的工具
```

### 6.6 工具调用

```text
认证并构建以 User 为主体的 InvocationContext
→ 记录 AgentRef 和认证方式
→ 从快照解析 current_release 和工具版本
→ Schema 校验、参数规范化
→ 检查 User 的 service.use、tool.invoke 及访问凭证 scope
→ 执行参数条件和数据范围校验
→ 风险、审批、幂等和限流
→ 按固定 ToolBinding 构造 REST 请求
→ 解析受控凭证并调用上游
→ 响应过滤与 MCP 结果映射
→ 保存执行记录和必要审计
```

`tools/list` 过滤只改善可见性，真正的安全边界是每次 `tools/call` 前的重新授权。调用方手工构造未知工具、旧版本工具或无权限工具的请求，都必须拒绝。

### 6.7 数据权限

工具级权限只回答“能否调用该工具”。数据范围还需要至少一种机制：

- 对规范化参数执行 ABAC 条件。
- 服务端自动追加不可由模型篡改的数据范围过滤。
- 下游 API 或数据库再次执行用户级权限校验。

响应字段过滤有助于减少暴露，但不能单独证明数据行或字段权限完整。

## 7. 一致性与运行时快照

运行时快照至少包含：

- 服务当前 Release 和启禁用状态。
- Release 中的工具暴露关系及确切工具版本。
- 工具 Schema、风险等级、副作用和固定 REST 绑定。
- 当前完整策略 Release。
- 资产与策略的源修订号、快照构建时间和校验信息。

快照不包含上游明文凭证。

```text
PostgreSQL 事务提交成功
→ 发布变更通知
→ 节点加载完整版本
→ Domain 与安全引用完整校验
→ 原子替换上一良好快照
→ 失效旧授权缓存
→ 记录节点生效版本
```

不得先更新 Redis 再提交 PostgreSQL。授权缓存必须随 User、用户组、工具、服务或策略变化失效，不能长期按请求 Key 缓存允许结果。

## 8. 异常与故障策略

| 场景 | 建议行为 |
|---|---|
| 策略或快照未完整加载 | 服务不就绪，相关请求失败关闭 |
| 发布过程中校验失败 | 整笔事务回滚，继续运行上一良好 Release |
| 变更通知丢失 | 周期全量校准恢复，监控版本差和撤权延迟 |
| 快照超过陈旧阈值 | 高风险写操作拒绝；只读操作按明确策略限制或拒绝 |
| PostgreSQL 不可用 | 配置、发布、授权变更和高风险写操作失败关闭 |
| Redis 不可用 | 不作为绕过授权的理由；按既有设计使用本地快照或明确的限流降级 |
| 非幂等写调用超时 | 记录 `unknown`，先对账，禁止盲目重试 |
| 工具或权限被紧急禁用 | 新请求按新快照拒绝，不自动回退到旧工具版本 |
| 上游重定向 | 默认拒绝，或重新执行完整目标安全校验 |
| 客户端断连或流空闲 | 取消不再需要的上游调用，使用有界缓冲和明确超时 |

任何存储、缓存或遥测故障都不能导致绕过认证、授权或数据范围校验。

## 9. 工程模块落位

新增完整 MCP 能力时，使用现有轻量 COLA 边界：

```text
adapter::inbound::http::mcp
    → application::mcp::{ListTools, InvokeTool}
    → domain::{asset, policy, execution}
    → Application Port
    → adapter::outbound::{postgres, rest, kms}
```

建议应用用例：

- `ConfigureToolDraft / PublishToolVersion`
- `ComposeServiceDraft / PublishServiceVersion`
- `PublishPolicyRelease`
- `DisableTool / DisableService`
- `ListTools / InvokeTool`
- `ApproveExecution / ReconcileExecution`

职责约束：

- Inbound Adapter 负责 MCP 协议、DTO、错误映射和流式传输。
- Application 编排认证后的授权、参数处理、风险控制、事务和执行顺序。
- Domain 保存版本可发布性、引用一致性、默认拒绝和状态转换规则。
- Outbound Adapter 负责 PostgreSQL、固定 REST 调用、凭证解析和通知。
- Port 定义在消费它的 Application 或 Domain 模块。
- 具体资源只在 `main.rs` / `app.rs` 组装。
- 一期继续保持模块优先，不为这些概念提前创建空目录或无收益 crate。

## 10. 测试与验收重点

| 类别 | 必测内容 |
|---|---|
| 工具发布 | 未发布版本不可执行、已发布版本不可变、危险变更必须生成新版本 |
| 服务发布 | 引用无效、跨租户、重名、半份快照、回滚和禁用优先 |
| 身份 | 错误签名、签发方、受众、过期 Token、未登记或禁用 User、伪造用户和租户 |
| RBAC/ABAC | 默认拒绝、明确拒绝、用户组继承、数字员工越权、伪造 AgentRef 不改变主体、参数条件 |
| MCP 发现与调用 | 发现过滤、手工调用未知工具、旧版本工具、Schema 绕过和逐次授权 |
| REST 转换 | 固定映射、响应过滤、目标覆盖、重定向、SSRF 和 Header 白名单 |
| 写操作 | 重复请求、审批参数变化、超时未知、对账和禁止盲目重试 |
| 快照与撤权 | 通知丢失、缓存失效、原子切换、快照陈旧和全量校准 |
| 流式与资源 | 背压、断连、取消、空闲超时、有界任务和有界缓冲 |
| 遥测与审计 | 版本可追溯、敏感字段不输出、低基数 Metrics 标签 |

## 11. 分阶段实施建议

### 阶段 0：技术尖峰

- 验证锁定的 `rmcp` 版本和真实 MCP Client 兼容性。
- 实现一个只读 REST 工具的最小闭环。
- 验证服务发布、`tools/list` 过滤和手工 `tools/call` 拒绝。
- 验证 User 主体授权、AgentRef 来源记录、快照原子替换和撤权收敛。

### 阶段 1：只读 MVP

- 在线工具配置、版本发布和服务组合。
- User 统一登记与分类、用户组、服务与工具级授权。
- PostgreSQL 权威存储、本地快照、固定 REST 映射和凭证隔离。
- 配置审计、执行流水、基础限流和紧急禁用。

### 阶段 2：有限写操作

- 明确白名单写工具。
- 参数与数据范围授权。
- 审批、幂等、执行流水、`unknown` 对账和人工处置。
- 更严格的策略实时性和快照陈旧约束。

### 阶段 3：平台化扩展

- 远程 MCP Server 聚合。
- Resources、Prompts 等对象与动作的独立授权。
- 策略回归、权限审查、版本差异和运营分析。
- 经专项设计后的跨节点会话恢复与长时间任务。

## 12. 待确认决策

详细设计前需要明确：

1. 首批只读工具、写工具及其业务风险等级。
2. 数字员工的凭证签发方式，以及是否需要支持数字员工代表人等委托调用场景。
3. 参数级、数据行级和字段级权限分别由网关还是下游系统承担。
4. 工具版本升级后是否始终坚持重新授权，还是仅为明确兼容的修订引入受控继承。
5. 服务与工具发布的撤权 SLO、快照最大陈旧时间和只读降级策略。
6. 业务流量、报文大小、连接时长、可用性和性能 SLO。
7. 审计、执行记录和审批数据的保留周期及归档要求。
