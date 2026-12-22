# 天启 AI 网关与 AI 资产平台总体设计

> 产品名称：天启 AI 网关
> 英文技术名：Tianqi AI Gateway
> 建议仓库名：`tianqi-ai-gateway`
> 文档状态：设计草案，作为技术验证与详细设计基线  
> 文档版本：v0.1  
> 编制日期：2026-12-10  
> 适用对象：架构、后端、安全、测试、运维及平台运营人员  
> 资料基线：文中框架能力与协议状态按 2026-12-10 可查官方资料整理；实施时必须锁定依赖版本并重新验证兼容性。  
> 决策说明：本文件整合本轮讨论形成的建议方案，经确认作为设计基线，但不代表技术验证、性能验收或生产上线已经通过。

## 1. 背景

“天启”取开启智慧、启发创新之意，对应统一模型与企业能力接入、路由及受控调用。

天启 AI 网关（Tianqi AI Gateway）定位为一套统一的 AI 网关与 AI 资产平台，在统一身份、资产、权限、审计和可观测体系下提供两类核心访问能力：

1. **大模型网关**：统一接入不同模型 Provider，提供模型路由、协议适配、流式转发、配额限流和调用审计。
2. **REST API 转 MCP**：将经过审核的企业 REST API 注册为 MCP 工具，按用户、分组、租户、Agent、工具和参数实施细粒度授权，并受控调用下游企业系统。

平台同时需要管理模型、Provider、REST API、MCP 工具、用户分组、授权策略和调用流水，因此它不仅是一个反向代理，也包含 AI 资产控制面。

本项目采用开源方式建设，定位为既有企业能力网关的开源替代版。后续内部企业能力网关将基于本开源版本实现，复用同一核心架构与代码基线，通过配置、部署和必要扩展适配企业环境，不再另建相互独立的核心实现。

## 2. 设计目标与边界

### 2.1 设计目标

- 统一模型和企业能力的访问入口。
- 统一模型、REST API、MCP 工具的资产注册、版本和审核。
- 支持用户、分组、租户和 Agent 的工具级、操作级及必要的参数级授权。
- 将身份验证、授权、凭证、执行和审计放在模型之外，避免仅依赖提示词约束。
- 支持高并发 HTTP、SSE 流式调用和 MCP Streamable HTTP。
- 数据面与控制面解耦，避免控制面或存储的短时故障无限放大。
- 建立覆盖 Metrics、Traces、Logs 的 OpenTelemetry 可观测体系。
- 对企业写操作提供默认拒绝、幂等、审批、审计和超时对账能力。
- 保持开源代码与文档脱敏，不写入内部品牌、真实组织信息、凭证、地址或业务数据。

### 2.2 非目标

一期不建议同时承担以下职责：

- Agent 推理、任务规划、提示词编排或工作流引擎。
- 企业知识库、向量检索或通用 RAG 平台。
- 通用低代码集成平台或任意 URL 转发代理。
- 替代企业 IdP、KMS/Vault、SIEM、计费系统或下游业务系统权限。
- 一开始建设庞大的全功能 MCP 市场和复杂分析平台。

## 3. 总体设计结论

1. **有条件采用 Rust**：主要用于高并发、长连接、协议适配较多的数据面；是否全面采用由原型和对照压测决定。
2. **统一控制面，数据面可独立部署**：模型代理与 MCP 执行共享资产和授权模型，但允许独立扩缩容、发布和故障隔离。
3. **Casbin 只负责授权**：认证由 OIDC/OAuth/JWT 等机制完成；Casbin 不负责 HTTP、MCP、凭证、审批或业务执行。
4. **PostgreSQL 是权威业务数据源**：保存资产、策略、版本、审批、执行和用量流水。
5. **请求热路径优先使用进程内只读快照**：模型路由、工具映射、Schema 和 Casbin 策略不应逐次查询数据库或 Redis。
6. **Redis 只承担可重建或短时数据**：用于缓存、分布式限流、短时协调和变更通知，不作为业务账本或唯一权限副本。
7. **REST 转 MCP 采用资产注册模式**：不提供任意 `url + method + body` 的通用转发工具。
8. **OpenTelemetry 全链路接入**：通用 HTTP 遥测复用框架，LLM、MCP、Casbin 等领域指标由业务模块统一埋点。
9. **先只读、后有限写、再平台化**：先验证身份、授权、路由、转换和审计闭环，再逐步扩大写操作范围。
10. **开源核心与内部实施保持同源**：通用能力进入开源主线，内部环境差异通过配置、部署和受控扩展解决，避免形成两套长期分叉的核心代码。

## 4. 总体架构

```mermaid
flowchart TB
    Client[应用 / Agent / MCP Client]
    IdP[企业 IdP / OIDC / OAuth]

    subgraph Control[AI 资产控制面]
        Registry[模型 / Provider / REST / MCP 资产注册]
        Review[版本审核与发布]
        PolicyAdmin[用户分组与策略管理]
        AuditAdmin[审计与运营查询]
    end

    PG[(PostgreSQL<br/>权威业务数据)]
    KMS[KMS / Vault<br/>凭证与密钥]

    subgraph Data[Rust 数据面]
        Ingress[Axum / Tower 接入层]
        AuthN[身份验证与上下文构建]
        AuthZ[Casbin-RS 授权执行点]
        Snapshot[本地资产 / 路由 / 策略快照]
        LLM[模型路由与流式转发]
        MCP[REST 转 MCP 执行]
        Limit[限流 / 配额 / 熔断]
        Telemetry[OTel 埋点与审计事件]
    end

    Redis[(Redis<br/>缓存 / 限流 / 短时协调)]
    Providers[模型 Providers]
    APIs[企业 REST APIs]
    Collector[OpenTelemetry Collector]
    Backends[Prometheus / Tempo / Loki 等]

    Client --> Ingress
    Ingress --> AuthN
    IdP --> AuthN
    AuthN --> AuthZ
    Snapshot --> AuthZ
    AuthZ --> Limit
    Limit --> LLM
    Limit --> MCP
    Snapshot --> LLM
    Snapshot --> MCP
    Redis --> Limit
    LLM --> Providers
    MCP --> APIs
    KMS --> MCP
    KMS --> LLM

    Control --> PG
    PG --> Snapshot
    Control --> Snapshot
    Control --> Redis
    Data --> Telemetry
    Telemetry --> Collector
    Collector --> Backends
```

### 4.1 控制面职责

- 模型、Provider、REST API、MCP 工具的注册和版本管理。
- OpenAPI 导入、转换预览、人工审核和发布。
- 用户、分组、租户、Agent 与角色关系管理或同步。
- Casbin 模型、策略、版本和发布审核。
- 资产下架、工具禁用、紧急撤权。
- 执行流水、审计、配额和运营查询。

控制面不进入每个 SSE 数据块或每次工具调用的不必要热路径。高风险写操作如需复核实时审批和授权版本，应按安全策略显式调用控制面或读取一致版本。

### 4.2 数据面职责

- 验证 Token，构建用户、Agent、租户和会话上下文。
- 从本地快照解析模型路由、工具定义和资产当前定义。
- 执行 Casbin 授权、参数校验、配额和限流。
- 转发模型请求，处理 SSE、取消、超时和上游错误。
- 将 MCP 工具调用映射为固定 REST 请求，注入受控凭证。
- 生成执行流水、审计事件及 OpenTelemetry 数据。

### 4.3 部署建议

- 控制面独立部署，不与数据面共享不必要的网络身份和数据库角色。
- 模型代理与 MCP 执行可先共用 Rust 工程，按需要拆成两个部署单元。
- 只有 MCP 执行数据面及必要的模型 Provider 适配组件能够读取相应下游凭证。
- 数据面无状态优先；必须保存的会话、事件和流水采用明确的共享存储或路由策略。

## 5. 技术选型

| 层次 | 建议组件 | 选择理由 | 主要边界 |
|---|---|---|---|
| 语言 | Rust | 类型安全、内存安全、适合长连接和协议适配 | 不自动解决越权、SSRF、凭证和业务逻辑安全 |
| 异步运行时 | Tokio | 统一数据库、Redis、HTTP、MCP 异步 I/O | CPU 密集和阻塞任务不能直接阻塞执行器 |
| HTTP 服务 | Axum + Tower | 路由、中间件和异步服务生态适配 | 仍需自行实现 AI/MCP 领域逻辑 |
| MCP | 官方 Rust SDK `rmcp` | 官方维护，支持 Tokio/Tower 生态 | 当前为 Tier 2，需验证目标协议特性与版本兼容性 |
| 授权 | Casbin-RS | 支持 RBAC、ABAC、Domain、条件策略 | 不是认证系统；多实例同步由应用负责 |
| HTTP 客户端 | reqwest | Tokio 异步、连接池、流式 Body | 必须配置超时、连接和重定向等安全策略 |
| 数据库访问 | SQLx | 支持 Tokio、PostgreSQL、事务、迁移和编译期查询检查 | 不是完整 ORM；SQL、索引和事务仍需设计 |
| 权威存储 | PostgreSQL 18 | 事务、一致性、关联查询、版本管理；内置 `uuidv7()` 提供时间有序主键 | 连接数、审计增长和索引需要治理；主键 ID 由 DB 侧 `DEFAULT uuidv7()` 生成 |
| 缓存与协调 | Redis + redis-rs | 异步访问、分布式计数、短时缓存和通知 | 不作为唯一权威数据或通用关系查询数据库 |
| 可观测 | tracing + OpenTelemetry + Collector | 统一 Metrics、Traces、Logs 和上下文 | 领域指标仍需自行埋点，OTel 不替代业务流水 |
| 凭证 | 企业 KMS/Vault | 限制明文凭证暴露面 | 需要设计引用、轮换和最小权限 |

### 5.1 版本管理原则

- 实施时统一锁定 Rust、Axum、rmcp、Casbin-RS、SQLx、Redis、reqwest 和 OpenTelemetry 依赖版本。
- `opentelemetry`、`opentelemetry_sdk`、`opentelemetry-otlp`、`tracing-opentelemetry` 和 Axum 中间件必须选择相互兼容的一组版本。
- SQLx、Redis 和 reqwest 的 Tokio、TLS feature 按最终版本统一配置，避免混用多个运行时或 TLS 后端。
- 对 MCP、OpenTelemetry GenAI 语义约定等仍在演进的能力建立兼容性测试，不假设不同版本行为完全一致。

## 6. AI 资产模型与控制流程

### 6.1 核心资产

| 资产 | 关键内容 |
|---|---|
| ModelAsset | 逻辑模型、能力、模态、上下文限制、启用状态 |
| ProviderAsset | Provider 类型、唯一协议、固定端点和供应商模型目录 |
| ChannelAsset | Provider 引用、账号/套餐标签、渠道模型映射、加密存储的渠道凭证或引用 |
| RoutePolicy | 模型到 Channel/ChannelModel 的默认或用户组路由、组优先级、权重、降级和启用状态 |
| RestApiAsset | 上游系统、OpenAPI 版本、固定 Base URL、凭证引用 |
| McpToolAsset | 稳定工具 ID、名称、描述、输入输出 Schema、风险等级 |
| ToolBinding | 工具版本到固定 REST operation 的参数和响应映射 |
| Principal | 用户、分组、Agent、服务账号、租户关系 |
| PolicyRelease | Casbin 模型、策略、版本、审核和生效状态 |
| ExecutionRecord | 调用主体、资产定义或修订号、决策、执行状态、耗时和对账信息 |

### 6.2 资产变更流程（目标流程）

```text
导入或登记资产
→ Schema 与安全校验
→ 生成预览和差异
→ platform_admin 明确确认发布
→ PostgreSQL 单事务提交新版本、release 和审计
→ 发布变更事件
→ 数据面加载完整版本
→ 原子替换本地快照
→ 生效并记录版本
```

当前已实施的 ModelAsset、ProviderAsset、ChannelAsset、RoutePolicy 只有一份当前定义，创建/编辑直接保存生效，禁用是生命周期操作；不存在资产版本、差异、发布和 release。上述“预览差异、发布新版本、release”流程只面向后续仍需重新确认授权的资产（如工具绑定和策略发布），不适用于当前模型、Provider、Channel 和路由资产。

工具的 Schema、目标接口、凭证、风险等级或副作用发生变化时，不得只修改名称后继续沿用旧授权，应生成新版本并由管理员重新确认发布。当前前期流程不设置独立人工审核状态。

## 7. 大模型网关设计

### 7.1 请求链

```text
身份验证
→ 模型与操作授权
→ 配额和限流
→ 请求参数规范化
→ 路由选择
→ Provider 协议适配
→ 上游调用
→ 流式转发
→ Token 用量归集
→ 审计与遥测
```

### 7.2 流式转发要求

- 不为普通流式响应缓存完整上游 Body 后再返回。
- 复用 `reqwest::Client` 和连接池，区分连接、首字节、空闲和总时限。
- 支持客户端断连、上游取消、背压、空闲超时和有序结束。
- 记录首 Token 时间（TTFT）、完整流耗时、取消和异常中断。
- 已开始向下游输出内容后，不默认切换到另一 Provider 拼接结果。
- 对尚未产生副作用或尚未开始输出的请求，重试和降级也必须有明确边界。

### 7.3 Token 与费用

- 优先使用 Provider 返回的可信用量；本地估算值必须标记来源。
- 流式中断时保存已确认用量和估算口径，不能把缺失值当作零。
- OTel Token 指标用于趋势监控；计费、配额结算和审计以持久化调用流水为准。
- 采样、遥测导出失败或网关重启不得成为账目的唯一丢失点。

## 8. REST API 转 MCP 设计

### 8.1 禁止通用任意转发工具

不开放如下形式：

```text
rest.invoke(url, method, headers, body)
```

该模式会使授权退化为一个宽泛入口，并放大 SSRF、内网探测、凭证滥用和权限绕过风险。

### 8.2 注册式工具映射

示例仅表示资产关系，不是具体实现配置：

```yaml
tool_id: invoice.query
version: 1
upstream_asset: erp
method: GET
path: /invoices
credential_ref: erp-readonly
input_schema_version: invoice-query-v1
effect: read
```

运行时由网关注册表决定目标 URL、HTTP 方法、上游凭证和允许的 Header。调用方不得覆盖这些安全属性。

### 8.3 转换范围

- 从 OpenAPI 选择明确允许发布的 operation，而不是默认全量开放。
- 明确 Path、Query、Header、Body 参数映射和必填项。
- 校验输入输出 JSON Schema，处理分页、错误和响应字段过滤。
- 文件上传、复杂 multipart、非 JSON 协议和回调作为专项适配，不纳入普通自动转换承诺。
- 新工具默认拒绝，直到被明确授权。

### 8.4 数据权限边界

工具级授权只回答“能否调用该工具”。若同一工具可查询不同部门、记录或字段，还必须通过以下一种或多种方式实施数据范围控制：

- 对规范化参数执行 ABAC 条件；
- 服务端自动追加不可由模型篡改的数据范围过滤；
- 下游 API 或数据库再次执行用户级权限校验。

不能把工具隐藏或工具白名单等同于数据行、字段级安全。

## 9. 身份与细粒度授权设计

### 9.1 认证与授权分工

- 企业 IdP/OIDC/OAuth 负责身份认证和 Token 签发。
- 网关作为受保护资源，验证签名、签发方、受众、有效期和必要 scope。
- MCP over HTTP 按协议要求处理授权发现和受保护资源元数据。
- 不接受从客户端任意传入的 `x-user`、分组或租户作为可信身份。
- 不把面向其他服务签发的 Token 原样透传给上游企业 API。
- Casbin 只根据已验证身份和上下文做授权判定。

### 9.2 授权模型

逻辑判定输入可抽象为：

```text
(subject, tenant, object, action, arguments, context)
```

推荐维度：

| 维度 | 示例 |
|---|---|
| subject | `user:alice`、`group:finance`、`agent:contract-review` |
| tenant | 企业、组织或项目域 |
| object | `model:model-a`、`mcp:erp/tool:invoice.query@1` |
| action | `chat`、`discover`、`invoke`、`publish`、`manage` |
| arguments | 金额、部门、域名、资源范围等规范化参数 |
| context | Agent、任务、风险、资产修订号、策略版本等 |

建议采用 RBAC 为主、ABAC 为补充、Domain 隔离租户：

- 分组授权为主，个人授权只用于少量例外。
- 默认无匹配策略即拒绝。
- 明确拒绝优先于允许。
- 参数先经过 Schema 校验和规范化，再参与 ABAC 判断。
- 策略表达式只能由受控管理面发布，不能由调用方或模型提交执行。

策略语义示例：

| 主体 | 域 | 对象 | 动作 | 条件 | 效果 |
|---|---|---|---|---|---|
| `group:finance` | `tenant-demo` | `invoice.query@1` | `invoke` | 无 | 允许 |
| `group:finance` | `tenant-demo` | `invoice.approve@1` | `invoke` | 金额不超过授权阈值 | 允许 |
| `user:bob` | `tenant-demo` | `invoice.approve@1` | `invoke` | 无 | 明确拒绝 |

### 9.3 Agent 代表用户调用

最终有效权限必须取各环节交集：

```text
允许执行 =
    Agent / 客户端有权限
    ∧ 用户或其分组有权限
    ∧ 当前任务范围允许
    ∧ 下游业务系统允许
```

代理链路中的权限只能收窄，不能因为网关使用高权限服务账号而放大用户或 Agent 的权限。

### 9.4 MCP 发现与调用

```mermaid
sequenceDiagram
    participant C as MCP Client / Agent
    participant G as Rust Gateway
    participant A as Casbin-RS
    participant R as REST Adapter
    participant U as Upstream API

    C->>G: tools/list（携带访问 Token）
    G->>G: 验证身份并构建用户/Agent上下文
    G->>A: 计算可发现工具集合
    A-->>G: 过滤后的授权结果
    G-->>C: 仅返回有权限的工具

    C->>G: tools/call（工具名与参数）
    G->>G: 解析、Schema校验、参数规范化
    G->>A: 检查Agent权限
    G->>A: 检查用户/分组权限
    A-->>G: 允许或拒绝
    G->>R: 按已审核版本解析固定REST映射
    R->>U: 注入受控凭证并执行
    U-->>R: 响应或业务状态
    R-->>G: 规范化结果
    G-->>C: MCP结果
```

`tools/list` 过滤只改善可见性，真正安全边界位于 `tools/call` 执行前。调用方手工构造请求时仍必须重新授权。若支持 `resources/read`、`prompts/get`，需建立各自的对象和动作权限。

### 9.5 Casbin 多实例与策略生命周期

- Enforcer 在进程启动时创建并共享，不得每次请求重新加载全部策略。
- 策略加载或判定异常均失败关闭。
- 策略按完整版本加载并原子替换，避免半新半旧。
- 实例间变更通知只负责加速收敛，仍需周期性全量校准。
- 授权缓存必须考虑角色变化和撤权失效，不能只按请求 Key 长期缓存。
- 记录策略版本、决策和必要的命中解释，支持事后重放。
- 对高风险写操作定义允许使用的最大策略陈旧时间，超过后拒绝执行。

## 10. 数据存储与缓存设计

### 10.1 数据分层

| 数据类别 | 权威位置 | 请求热路径使用方式 |
|---|---|---|
| 用户、分组、租户映射 | PostgreSQL 或企业 IdP | 受控同步副本、本地上下文或短缓存 |
| 模型、路由、REST、工具资产 | PostgreSQL | 本地不可变快照 |
| Casbin 策略与版本 | PostgreSQL | 进程内 Enforcer |
| 凭证 | KMS/Vault | 按资产引用短时获取或使用受控客户端 |
| 审批、执行、幂等、对账 | PostgreSQL | 按风险等级同步写入或可靠事件处理 |
| Token 用量和结算依据 | PostgreSQL 或专用账务存储 | 持久化流水，OTel 只做监控副本 |
| 精确 Key 缓存、限流计数 | Redis | 按需访问，可重建或有明确降级 |
| Metrics、Traces、Logs | 可观测后端 | OTLP 异步导出 |

### 10.2 PostgreSQL 设计原则

- 每个进程共享一个 `PgPool`，不按请求创建连接池。
- 最低要求 PostgreSQL 18，主键 ID 统一使用数据库侧 `DEFAULT uuidv7()` 生成；应用侧 INSERT 省略 `id` 列（复合主键除外）。
- 工具 ID、租户、版本、状态、执行时间等常用过滤字段独立成列并建立索引。
- OpenAPI 原文、工具 Schema 可保存 JSONB，但不用 JSONB 替代所有关系字段。
- 资产定义变更、策略版本和变更事件尽量在同一事务提交。
- 控制 `单实例池上限 × 节点数`，必要时再引入 PgBouncer。
- 审计和调用流水提前设计分区、归档和保留策略。
- SQLx 编译期查询检查不能替代运行时事务、索引和权限验证。

### 10.3 Redis 使用边界

适合：

- 可重建的精确 Key 缓存。
- 多实例共享的限流窗口和配额计数。
- 用户分组等信息的短 TTL 缓存。
- 短期会话路由信息。
- 策略、资产和缓存失效通知。
- 写操作的短期幂等快速拦截，但 PostgreSQL 仍保留权威记录。

不适合：

- 权威资产、策略、审批或审计的唯一副本。
- Token 计费账本。
- 企业写操作的唯一幂等保障。
- 复杂关联、分页和聚合查询。
- 以分布式锁宣称实现业务“exactly once”。

### 10.4 一致性流程

```text
PostgreSQL 事务提交成功
→ 发布变更通知
→ 节点加载完整版本
→ 原子替换本地快照
→ 失效旧缓存
→ 记录节点生效版本
```

不得先更新 Redis 再提交 PostgreSQL。通知丢失时依靠版本检查和周期全量校准恢复。

### 10.5 故障策略

| 故障 | 建议行为 |
|---|---|
| PostgreSQL 不可用 | 控制面写入、发布、审批和高风险写操作失败关闭 |
| Redis 缓存不可用 | 管理查询可回源 PostgreSQL；数据面优先使用本地快照 |
| Redis 限流不可用 | 只读调用可按策略降级到本地限流；高风险写操作失败关闭 |
| Casbin 策略未加载成功 | 服务不就绪，相关请求拒绝 |
| 本地快照超过最大陈旧期限 | 按资产风险只读降级或失败关闭 |
| 上游写调用超时 | 记录 `unknown`，先查询对账，不直接盲目重试 |
| 变更通知丢失 | 周期性全量校准，并监测版本差和撤权延迟 |

任何存储故障都不得导致绕过认证、Casbin 或数据范围校验。

## 11. Tokio 异步与转发工程设计

### 11.1 异步化范围

以下能力统一使用 Tokio 异步 I/O：

- Axum 请求处理。
- SQLx 数据库访问。
- Redis 访问。
- reqwest 模型和 REST 转发。
- MCP Streamable HTTP 与 SSE。
- 后台策略刷新、审计导出和 OTel 上报。

### 11.2 阻塞与 CPU 密集任务

大型 OpenAPI 解析、JSON Schema 编译、Tokenizer、复杂压缩和大报文转换优先在导入、发布或初始化阶段完成。请求期无法避免的重计算使用有并发上限的 `spawn_blocking` 或专用工作线程，不直接阻塞 Tokio 工作线程。

`spawn_blocking` 只用于有界、最终会结束的阻塞任务；长期工作使用专用线程，CPU 密集任务还需独立并发上限。

### 11.3 并发与资源管理

- 复用 `PgPool`、Redis 异步连接/连接管理器和 `reqwest::Client`。
- 不持锁跨数据库、Redis 或上游 HTTP 的 `.await`。
- 本地快照采用不可变结构和原子替换，减少全局读写锁竞争。
- 使用有界 Channel、Semaphore、连接上限、队列上限和背压。
- 不按 SSE 事件无限制创建 Tokio 任务。
- 为上游请求、数据库、Redis 和遥测导出分别设置合理超时。
- 客户端断连时及时取消不再需要的上游流和后台任务。
- 优雅停机时停止接收新请求、处理在途请求并按可靠性要求冲刷审计和遥测缓冲。

## 12. OpenTelemetry 可观测设计

### 12.1 组件组合

| 层 | 组件 |
|---|---|
| Rust 结构化日志与 Span | `tracing`、`tracing-subscriber` |
| OTel API/SDK | `opentelemetry`、`opentelemetry_sdk` |
| Tracing 桥接 | `tracing-opentelemetry` |
| Axum HTTP Trace | `axum-tracing-opentelemetry` |
| 通用请求日志 | `tower-http::trace::TraceLayer` |
| OTLP 导出 | `opentelemetry-otlp` |
| 接收、处理与分发 | OpenTelemetry Collector |
| 后端示例 | Prometheus/Mimir、Tempo/Jaeger、Loki/Elasticsearch、Grafana |

数据链路：

```text
Rust Gateway
  → OTLP/gRPC 或 OTLP/HTTP
  → OpenTelemetry Collector
      ├─ Metrics → Prometheus / Mimir
      ├─ Traces  → Tempo / Jaeger
      └─ Logs    → Loki / Elasticsearch
                         → Grafana
```

Collector 不是存储系统。通用 HTTP 埋点可以复用框架，LLM、MCP、Casbin 等领域指标由统一 `telemetry` 模块实现。

### 12.2 指标体系

通用 HTTP 指标优先遵循 OTel 语义约定，例如服务请求耗时和上游客户端耗时。

| 领域 | 重点指标 |
|---|---|
| 模型网关 | 请求数、错误数、总耗时、TTFT、流持续时间、输入/输出 Token、活动流、取消、超时、重试、熔断、降级 |
| MCP | 调用数、调用耗时、活动会话、方法、协议版本、工具风险类型、执行结果 |
| REST 适配 | 上游耗时、状态、错误类型、资产和 operation |
| Casbin | 允许/拒绝/异常数、判定时长、策略加载失败、版本差、同步和撤权延迟 |
| 存储 | SQLx/Redis 调用耗时、错误、连接和池饱和、缓存命中、快照陈旧时间 |
| Tokio/进程 | 活跃任务、队列、背压、CPU、内存、连接数、进程重启 |

指标名称和标签在详细设计阶段形成受控清单。可使用 `ai_gateway.*` 作为自定义领域指标命名空间；已有稳定 OTel 语义约定时优先复用。

### 12.3 Trace 结构

MCP 调用：

```text
HTTP POST /mcp
└── mcp tools/call
    ├── schema.validate
    ├── authz.agent
    ├── authz.user
    ├── asset.resolve
    └── http.client → 企业 REST API
```

模型调用：

```text
HTTP POST /v1/chat/completions
└── llm.chat
    ├── authz.check
    ├── quota.check
    ├── route.select
    └── llm.provider.request
        ├── first_token
        └── stream_complete
```

### 12.4 遥测安全与成本

- 不把用户 ID、Agent 实例 ID、会话 ID、请求 ID、完整 URL 参数作为 Metrics 标签。
- 高基数排查信息放入受采样、脱敏和访问控制的 Trace 或审计日志。
- Prompt、模型回复、工具参数输出、Authorization、API Key 和凭证不得由通用中间件默认记录。
- 如业务确需内容采集，应单独设计开关、脱敏、加密、权限、访问审计和保留策略。
- Collector 配置内存限制、批处理、必要的属性删除/过滤和采样。
- 遥测故障不能阻塞或改变企业写操作的授权结果。

## 13. 安全设计

### 13.1 核心原则

- 假设模型可能被提示词注入，所有执行控制位于模型之外。
- 默认拒绝，新资产和新工具不因出现而自动获得权限。
- 每次工具调用均授权，不以一次登录或工具隐藏替代逐次判定。
- Agent、用户和任务权限只能逐层收窄。
- 策略和资产变更需要版本、管理员明确发布、测试和审计；当前不设置独立人工审核状态。
- 下游 API 是数据权限的最后防线，不能用网关白名单替代所有下游校验。

### 13.2 网络与凭证

- 上游 Base URL 来自已审核资产，调用方不能指定任意目标。
- 配置 DNS/IP、重定向、端口和出站访问控制，防止 SSRF 绕过。
- 对外部重定向默认拒绝或重新进行目标安全校验。
- 凭证按资产和最小权限拆分，支持轮换和紧急吊销。
- 数据面只获取自身必需的凭证，控制面和 Agent 不读取企业长期明文密钥。
- 不向不可信上游透传客户端 Token、内部 Header 或敏感 Trace 属性。

### 13.3 写操作最小闭环

高风险企业写操作至少具备：

1. 明确的工具和操作白名单。
2. 用户、Agent、租户、参数和数据范围授权。
3. 独立凭证与最小下游权限。
4. 必要的人工审批，审批绑定规范化后的具体操作和参数。
5. 业务幂等键和执行记录。
6. 执行前状态、执行结果和审计记录。
7. 超时后的 `unknown` 状态、查询对账和人工处置。
8. 工具快速禁用与紧急撤权。

Redis 锁、Casbin 允许或 MCP 成功返回都不能单独证明业务写操作已经且只执行一次。

## 14. 可靠性与高可用

- 控制面故障不应立即使已有只读数据面配置失效，但发布、审批和高风险写操作按策略失败关闭。
- 数据面通过完整版本快照运行，并持续上报版本和陈旧时间。
- 多实例部署需验证策略撤权收敛、缓存失效和路由一致性。
- MCP 会话优先无状态或采用明确路由；需要跨节点恢复时，单独设计持久会话和可恢复事件存储，不以普通 Redis Pub/Sub 代替。
- 数据库、Redis、Provider 和企业 API 分别设置超时、连接上限和故障策略。
- 重试只用于明确可重试的操作；非幂等写操作不能仅因超时自动重放。
- 审计和用量根据可靠性等级采用数据库事务、Outbox 或可靠消息机制，明确缓冲丢失风险。

## 15. 性能验证方案

不预先承诺 Rust 相比 Go 的固定提升比例，也不直接引用其他项目的性能数字作为本系统指标。采用相同功能、相同上游和相同部署条件进行对照。

### 15.1 必测场景

- 普通模型请求与长 SSE 流。
- 大量并发空闲和活跃连接。
- MCP `tools/list` 与 `tools/call`。
- 用户/分组/租户/参数条件的 Casbin 判定。
- 本地快照与 Redis 查询路径对照。
- 大 OpenAPI 导入和 Schema 编译。
- PostgreSQL、Redis、Provider 慢调用和故障。
- 多实例策略发布与紧急撤权。

### 15.2 采集指标

- 网关自身附加延迟，而非只测模型端到端耗时。
- P50/P95/P99、TTFT、吞吐和错误率。
- CPU、内存、连接、任务、队列和背压。
- 单连接和整体内存成本。
- Casbin 判定时长及快照切换影响。
- PostgreSQL/Redis 命中、延迟和池饱和。
- 撤权从发布到所有节点生效的时间分布。
- 构建时间、问题定位效率和团队交付成本。

性能目标值应在业务流量、报文大小、流时长、节点规格和可用性要求明确后确定。

## 16. 分阶段实施路线

### 阶段 0：技术尖峰与路线决策

交付最小原型：

- 两种模型 Provider 的普通和流式调用。
- 一个只读 REST 工具和一个受控写工具。
- 两个分组、一个用户例外、跨租户拒绝。
- Agent 与用户双重授权。
- `tools/list` 过滤和手工 `tools/call` 拒绝。
- 参数条件、错误 Token、未知工具和策略异常拒绝。
- PostgreSQL 权威存储、本地快照、Redis 限流或缓存验证。
- OTLP 到 Collector 的 Metrics、Traces、Logs 验证。
- 多实例撤权、SSE 取消、上游超时和存储故障测试。
- Rust 与现有 Go 方案的同条件对照结果。

通过条件：关键安全用例全部满足，依赖兼容性无阻断问题，团队能够完成构建、测试、部署和故障定位。

### 阶段 1：只读 MVP

- 模型统一代理和基础路由。
- 只读 REST 转 MCP。
- 用户、分组、租户和工具级授权。
- PostgreSQL 资产与策略管理。
- 本地快照、凭证隔离和基础 Redis 能力。
- 审计、限流和 OpenTelemetry。
- 资产注册、版本和审核。

### 阶段 2：有限写操作

- 明确白名单写工具。
- 参数与数据范围授权。
- 审批、幂等、执行流水和 `unknown` 对账。
- 紧急撤权和工具禁用。
- 更严格的策略版本和实时性复核。

### 阶段 3：平台化运营

- 完整资产目录和运营后台。
- 策略回归测试、权限审查和差异分析。
- 用量、配额、成本和容量运营。
- 多实例高可用、审计归档和必要的专用分析存储。

## 17. 测试与验收要求

| 类别 | 必测内容 |
|---|---|
| 身份 | 错误签名、签发方、受众、过期 Token、伪造用户和租户 |
| RBAC/ABAC | 直接用户、间接分组、用户拒绝、跨租户、金额/部门/域名条件 |
| Agent | Agent 越权、用户越权、任务越权和代理链权限放大 |
| MCP | 工具发现过滤、手工调用未知工具、Schema 绕过、资源和提示词权限 |
| REST 转换 | 参数映射、响应过滤、重定向、SSRF、文件和复杂协议边界 |
| 写操作 | 重复请求、审批参数变化、超时未知、对账和禁止盲目重试 |
| 策略发布 | 半版本、通知丢失、缓存未失效、紧急撤权和全量校准 |
| 存储故障 | PostgreSQL/Redis 不可用、连接耗尽、快照过期和恢复 |
| 流式转发 | 背压、断连、取消、空闲超时、上游中断和重复降级 |
| 遥测 | Trace 串联、低基数标签、敏感字段不入遥测、导出故障 |
| 性能 | 吞吐、附加延迟、长连接、内存、策略判定和撤权时间 |

所有安全事故和近失事件应转化为新的策略与网关回归测试。

## 18. 主要风险与应对

| 风险 | 影响 | 应对 |
|---|---|---|
| Rust 团队经验不足 | 交付和维护成本上升 | 先做尖峰，保留 Go 对照，限制一期范围 |
| rmcp 版本演进 | 协议兼容和升级成本 | 锁定版本，建立真实客户端兼容测试 |
| Casbin 多实例策略不一致 | 撤权后仍可调用 | 完整版本、原子替换、通知加全量校准、撤权测试 |
| Redis 被当作权威数据库 | 数据丢失和权限/账目错误 | 权威数据落 PostgreSQL，Redis 只放可重建或短时数据 |
| 每请求查询存储 | 延迟和故障面扩大 | 本地快照和进程内授权 |
| OpenAPI 自动转换过宽 | 暴露非预期接口和参数 | 选择性发布、人工审核、固定映射、默认拒绝 |
| 工具授权替代数据权限 | 跨部门或跨记录访问 | 参数约束、服务端过滤和下游再次授权 |
| 通用 URL 转发 | SSRF 与凭证滥用 | 禁止任意目标，固定资产、出站控制和重定向校验 |
| OTel 高基数或敏感内容 | 成本膨胀与信息泄露 | 标签白名单、脱敏、内容采集独立治理 |
| 异步任务无界增长 | 内存和连接耗尽 | 有界队列、Semaphore、背压、取消和超时 |
| 写调用超时重试 | 重复业务写入 | 幂等、`unknown`、先对账后处置 |

## 19. 待确认决策

以下事项不影响本草案作为技术验证基线，但在详细设计前必须明确：

1. 一期模型 Provider、协议及是否要求 OpenAI 兼容的具体范围。
2. 企业 IdP、Token 格式、租户模型和 Agent 身份来源。
3. 一期只读工具清单及首批写操作的业务风险等级。
4. 参数级、数据行级和字段级权限分别由网关还是下游系统承担。
5. MCP 是否需要跨节点会话恢复、断点续传和长时间任务支持。
6. 业务流量、报文大小、流时长、可用性和性能 SLO。
7. Token 用量、配额、审计和内容的保留周期及账务口径。
8. OpenTelemetry 后端选型及部署、容量和采样策略。
9. PostgreSQL/Redis 高可用形态、故障降级和灾难恢复目标。

## 20. 官方资料与参考

以下链接用于确认框架能力和协议要求；架构取舍和阶段建议属于本设计内容，不是这些资料的原文结论。

1. [Apache Casbin：Overview 与各语言能力对照](https://casbin.apache.org/docs/overview/)
2. [Apache Casbin：Rust + Axum RBAC 教程](https://casbin.apache.org/docs/rust-rbac-tutorial/)
3. [Apache Casbin：AI Agent 与 MCP 工具授权](https://casbin.apache.org/docs/ai-agent-authorization/)
4. [Apache Casbin：生产部署、同步、缓存与失败关闭](https://casbin.apache.org/docs/production-deployment/)
5. [MCP：官方 Rust SDK](https://github.com/modelcontextprotocol/rust-sdk)
6. [MCP：SDK Tier 说明](https://modelcontextprotocol.io/community/sdk-tiers)
7. [MCP：Authorization](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization)
8. [MCP：Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
9. [SQLx：Tokio、PostgreSQL、Pool 与查询能力](https://docs.rs/sqlx/latest/sqlx/)
10. [redis-rs：Tokio 异步、连接复用与 ConnectionManager](https://docs.rs/redis/latest/redis/)
11. [reqwest：Tokio 异步 Client 与连接池](https://docs.rs/reqwest/latest/reqwest/)
12. [Tokio：spawn_blocking 使用边界](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html)
13. [OpenTelemetry：Rust](https://opentelemetry.io/docs/languages/rust/)
14. [OpenTelemetry：Rust OTLP Exporter](https://docs.rs/opentelemetry-otlp/latest/opentelemetry_otlp/)
15. [OpenTelemetry：Axum Tracing 中间件](https://docs.rs/axum-tracing-opentelemetry/latest/axum_tracing_opentelemetry/)
16. [OpenTelemetry：Collector Architecture](https://opentelemetry.io/docs/collector/architecture/)
17. [OpenTelemetry：HTTP Metrics 语义约定](https://opentelemetry.io/docs/specs/semconv/http/http-metrics/)

## 21. 总结

本方案的核心不是单纯以 Rust 重写一个代理，而是建立以下分工明确的系统：

```text
统一 AI 资产控制面
  负责注册、版本、审核、策略、发布和运营

Rust 数据面
  负责认证后的授权执行、模型流式转发和受控 MCP 工具执行

Casbin-RS + 本地快照
  负责低延迟、默认拒绝的细粒度授权

PostgreSQL + SQLx
  负责权威业务数据、事务、版本、审批和流水

Redis
  负责可重建缓存、分布式限流、短时协调和通知

OpenTelemetry
  负责可观测，不替代业务审计和账务流水
```

建议按“技术尖峰 → 只读 MVP → 有限写操作 → 平台化运营”推进。只有完成真实协议、权限、故障、性能和团队交付验证后，才将本草案转为生产实施版本。
