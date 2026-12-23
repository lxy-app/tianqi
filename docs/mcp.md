# MCP 只读 MVP 契约

> 文档状态：当前实现契约  
> 更新日期：2026-12-20
> 目标设计：[MCP 网关概念模型与目标设计](mcp-gateway-design.md)  
> 协议依赖：`rmcp = 3.16.0`（Streamable HTTP server）

本文描述当前已经实现并受测试保护的 MCP 只读能力，不把目标设计中的写操作、审批、凭证注入或平台化能力写进现状。

## 1. 当前范围

已实现：

- REST API 资产、固定 GET Operation、MCP 工具、工具不可变版本、MCP 服务、服务不可变 Release。
- 完整策略 Release 的发布与原子切换；规则绑定用户组、服务、动作和确切的工具版本。
- 默认拒绝的服务使用授权、工具发现授权和工具调用授权；显式拒绝优先。
- `POST /mcp/{service_name}` 的 MCP Streamable HTTP：`initialize`、`tools/list`、`tools/call` 最小闭环。
- 每次 HTTP 请求重新验证数据面凭证和服务使用权限，每次 `tools/call` 重新检查工具版本级调用权限。
- 固定只读 REST 映射、JSON Schema 子集校验、SSRF 目标校验、禁用重定向和代理、连接超时、有界响应。
- 执行记录（不含工具原始参数）、控制面审计、运行时快照中的 MCP 资产与策略。
- REST API、工具、服务和完整策略按租户隔离；不同租户可使用相同服务名，数据面按已认证用户的租户解析，不回退其他租户策略。管理列表、创建和策略读取/发布支持 `tenant_id`，省略时保持 `default` 兼容。
- 管理 API 与 OpenAPI 契约。
- 管理后台 `/admin/mcp` 的 REST API、工具、服务、授权策略页签：创建 REST API/Operation、创建/发布工具版本、创建/发布或回滚服务 Release、查看并发布完整策略 Release；管理角色可只读访问，写操作仅 `platform_admin`，用户组列表仅 `platform_admin` 可读取。

明确未实现：

- 上游 REST 凭证引用、API Key/Header 注入或 KMS/Vault 凭证管理。当前只能登记不需要凭证的上游 GET Operation。
- OpenAPI 文档导入和自动生成工具草稿；REST Operation 由管理 API 显式登记。
- MCP 写工具、审批、幂等键、超时 `unknown` 与对账、人工处置。
- ABAC 参数条件、数据范围注入、响应字段过滤。
- MCP 配额、限流、并发隔离和超时/取消指标。
- 用户 `human/digital` 类型管理、数字员工委托、`AgentRef` 来源记录、API Key scope 交集。
- 资源/提示词对象、远程 MCP Server 聚合、跨节点会话恢复、断点续传和长时间任务。
- 执行记录查询 API/页面、Casbin、Redis 和 OpenTelemetry 导出。

### 1.1 管理后台

`/admin/mcp` 提供四个页签：

- REST API：登记固定 Base URL 与 GET Operation，查看参数并启禁用 REST API。
- 工具：创建工具、创建并发布不可变版本；版本表单从所选 Operation 的路径参数和允许的 Query 参数生成 Schema 模板，可继续编辑 JSON；一期固定 `effect=read`。工具可独立启用或禁用。
- 服务：创建服务，从已发布且工具未禁用的版本中选择暴露工具并填写公开工具名；同一工具身份在一个服务版本中只能出现一次。发布服务版本即切换当前 Release，可选择历史上已发布的版本重新设为当前发布。
- 授权策略：查看当前 Release 的全部规则；`platform_admin` 可新增、修改、移除规则并全量发布新 Release。`service.use` 不携带工具版本，`tool.discover` 与 `tool.invoke` 必须绑定确切工具版本；无当前策略或没有匹配允许规则时默认拒绝。

管理角色可只读访问页面；创建、发布、回滚、禁用和策略发布仅 `platform_admin` 可用。用户组列表接口仅 `platform_admin` 可读取，其他角色在策略页只看到用户组 ID。发布、回滚和启禁用有影响确认；后端失败时保留表单或策略草稿并展示错误。页面不提供执行记录查询，也不提供尚未实现的写工具、上游凭证、审批、对账等能力。

## 2. 数据面入口

```text
POST /mcp/{service_name}
Authorization: Bearer <OIDC Access Token>
# 或
x-api-key: tq_sk_...

Accept: application/json, text/event-stream
Content-Type: application/json
```

- 路径中的 `{service_name}` 是已登记且已发布当前 Release 的 MCP 服务名。
- 服务名只在当前认证用户的租户内解析；禁用租户、未知租户快照或本租户无当前策略均失败关闭。
- 只接受上述两种凭证之一，不能同时提供或重复提供；凭证由现有数据面认证器验证并解析为已登记、启用中的 User。
- `initialize` 和所有后续请求都会重新认证；会话中不保存可信身份。
- `Mcp-Session-Id` 由进程内 `rmcp` 会话管理器签发，仅用于当前进程内的协议会话，不做跨节点恢复。服务端在 HTTP 层通过请求中的 `Host` 与 `Origin` 做回环/DNS 重绑定防护，允许的 Host/Origin 由 `auth.public_origin` 派生。
- 请求体上限为 1 MiB；超出由 MCP 传输返回 413。
- 未认证返回 401（附带 `WWW-Authenticate: Bearer`）；服务不存在或不可用返回 404；服务使用未授权返回 403；快照陈旧或存储不可用返回 503。

## 3. 授权

策略由完整、不可变的 Release 发布。每个规则包含：

```text
group_id + service_id + action + optional tool_version_id + effect(allow|deny)
```

动作：

| 动作 | 对象 | tool_version_id |
|---|---|---|
| `service.use` | 初始化、发现和调用前检查服务 | 必须为空 |
| `tool.discover` | `tools/list` 可见性 | 必填，绑定确切工具版本 |
| `tool.invoke` | `tools/call` 每次调用 | 必填，绑定确切工具版本 |

有效规则：

1. 没有当前策略、没有匹配允许规则、或任一匹配规则为拒绝时，拒绝。
2. 用户组成员来自本次请求认证时读取的用户记录；组成员变化不需要等待策略快照刷新。
3. 授权对象始终是用户的 `group_id` 和当前 Release 中的确切工具版本；工具升级不会继承旧版本的授权。
4. `service.use` 必须单独允许；`invoke` 不会隐式授予 `discover`。
5. `tools/list` 的过滤不是安全边界：手工构造 `tools/call` 时仍按当前快照重新检查服务、Release、工具版本和策略。
6. 工具、REST API、Operation 或服务被禁用时，相关条目在发现中隐藏，调用返回不可用。工具禁用是独立 kill switch。

策略发布 API 以完整规则列表创建新 Release 并原子切换；不会原地修改历史 Release。策略规则可以引用尚未发布的服务或工具版本，但在服务发布前不会形成可用入口。

## 4. 工具版本与固定 REST 绑定

工具版本包含：

- 描述、输入 Schema、风险等级、副作用（当前只允许 `read`）和固定 REST Operation。
- 请求超时（1–120 秒）与目标 Operation。

当前只允许 `GET` Operation。管理面发布工具版本时校验 Schema 与绑定一致，服务发布时再次校验工具版本已发布、工具/REST API/Operation 未禁用且绑定有效。已发布工具版本的 Schema、目标、风险或超时不可修改；变更必须创建新版本。

固定映射规则：

- Operation 的路径模板以完整路径段描述：字面量或 `{parameter}`，参数名受限且不能重复。
- Query 参数必须是显式允许列表，并与路径参数互斥。
- 工具的输入 Schema 属性集合必须恰好等于路径参数与允许的 Query 参数集合；路径参数必须为必填。
- 调用方不能覆盖 Base URL、Method、Path、Header、Body 或上游凭证。
- 路径参数中的空值、`.` 和 `..` 被拒绝；其他值经 URL 库按路径段编码，`/` 也会编码为 `%2F`。
- 规范化后的完整请求 URL 上限为 16 KiB，单参数值上限为 4 KiB。

输入 Schema 当前支持 JSON Schema 的安全子集：

- 根节点必须是 `type: "object"`，且必须显式声明 `additionalProperties: false`。
- 属性只能是 `string`、`integer`、`number` 或 `boolean` 标量。
- 支持 `required`、`enum`、`minLength`、`maxLength`、`minimum`、`maximum` 以及 `description`/`title`。
- 不接受嵌套对象/数组、`$ref`、`anyOf`/`oneOf`/`allOf`、外部检索或未列出的关键字。
- 参数先通过 Schema 校验并归一化为字符串，再构造固定 URL；未知参数、缺少必填参数和类型/枚举错误在开始执行记录和调用上游前拒绝。

## 5. 上游调用安全与结果

- 登记时校验 Base URL（HTTP/HTTPS 规则、禁止用户信息、查询串和片段）；每次完整快照校准再次校验目标。
- 每次连接使用受控 DNS 解析器，拒绝解析到回环（除 `localhost`）、链路本地、元数据、未指定、组播等受限地址的域名。
- 复用共享 HTTP Client，关闭代理和重定向；连接超时 3 秒，请求总超时来自工具版本。
- 响应状态必须为 2xx；非 2xx 不读取错误体，只返回通用工具错误。
- 响应体按块读取并限制为 1 MiB；JSON 结果同时提供 MCP `structuredContent`，UTF-8 文本作为文本结果，非 UTF-8 或过大响应返回通用工具错误。
- 不记录 URL Query、工具原始参数、工具输出、Prompt、Authorization 或凭证。
- 当前只执行只读 GET；上游失败记录为 `failed`，不使用写操作 `unknown` 语义。

## 6. 快照与执行记录

运行时快照与模型资产快照共用同一次完整加载、校验和原子替换过程，包含：

- 当前服务 Release、服务启禁用状态、工具版本和固定绑定。
- REST API、Operation、工具和工具的发布状态。
- 当前策略 Release 与全部规则。

快照只由 PostgreSQL 权威数据重建；发布、禁用、策略切换与审计在 PostgreSQL 事务中提交并递增修订号。数据库通知只加速刷新，周期校准负责恢复丢失的通知；快照超过陈旧阈值时 MCP 服务使用和调用失败关闭。

`mcp_execution_records` 记录认证 User、认证方式（以及 API Key ID）、服务/Release、工具/版本、策略 Release、工具公开名、快照修订号、状态、错误码和耗时；不保存工具参数或响应。当前仅记录已完成授权且参数校验通过的调用；拒绝和参数错误在进入执行记录前返回。

## 7. 管理 API

管理 API 位于 `/api/admin/v1/mcp`，继续要求管理会话：

- 读操作允许任一管理角色；写操作要求 `platform_admin`。
- 写操作要求同源 `Origin`，并与审计事件同事务提交。

```text
GET  /api/admin/v1/mcp/rest-apis
POST /api/admin/v1/mcp/rest-apis
POST /api/admin/v1/mcp/rest-apis/{id}/operations
POST /api/admin/v1/mcp/rest-apis/{id}/disable
POST /api/admin/v1/mcp/rest-apis/{id}/enable

GET  /api/admin/v1/mcp/tools
POST /api/admin/v1/mcp/tools
POST /api/admin/v1/mcp/tools/{id}/versions
POST /api/admin/v1/mcp/tools/{id}/versions/{version}/publish
POST /api/admin/v1/mcp/tools/{id}/disable
POST /api/admin/v1/mcp/tools/{id}/enable

GET  /api/admin/v1/mcp/services
POST /api/admin/v1/mcp/services
POST /api/admin/v1/mcp/services/{id}/versions
POST /api/admin/v1/mcp/services/{id}/versions/{version}/publish
POST /api/admin/v1/mcp/services/{id}/disable
POST /api/admin/v1/mcp/services/{id}/enable

GET  /api/admin/v1/mcp/policies/current
PUT  /api/admin/v1/mcp/policies/current
```

服务发布成功后会成为 `current_release`；重新发布历史上已发布的版本是一次新的、经审计的 Release 切换，不修改版本内容。服务禁用优先于版本和策略。禁用是立即生效的 kill switch，重新启用需要显式管理操作并记录审计；重新启用服务不会自动恢复被禁用的工具或 REST API。

## 8. 错误与协议边界

- 传输层认证/授权失败使用 HTTP 401/403/404/503；MCP 业务请求在其后进入 `initialize`、`tools/list` 或 `tools/call`。
- 未知工具、未授权工具或不可用工具返回不泄露差异的 JSON-RPC 工具错误；参数错误返回 `-32602`。
- 上游非 2xx、超时、不可用、非法响应或超限响应作为 MCP 工具调用结果的 `isError: true` 返回，不作为 JSON-RPC 协议错误，避免客户端丢失可读说明。
- `tools/list` 当前返回当前 Release 的有界工具集合，不发送下一页游标。

## 9. 验证

主要测试：

- `domain::mcp`：Schema 子集、固定映射、URL 构造、危险参数和 Base URL 校验。
- `domain::policy`：默认拒绝、显式拒绝优先、工具版本绑定和重复规则。
- `application::mcp::data_plane`：服务/发现/调用授权、参数校验、执行记录失败关闭、上游失败和工具禁用。
- `tests/mcp_api.rs`：真实 Streamable HTTP 协议的最小闭环、401/403/404、Host/Origin 防护、未知工具与参数错误。
- `tests/mcp_admin_api.rs`：管理角色边界、Operation 校验、写工具拒绝和策略发布校验。
- `adapter::outbound::postgres::mcp`：真实 PostgreSQL 事务、不可变性触发器、审计、执行记录和完整快照（需显式设置测试数据库）。

运行：

```bash
make verify
make verify-all
TIANQI_TEST_DATABASE_URL=postgres://<user>:<password>@127.0.0.1:55432/<test-db> make test-postgres
```

未运行真实 MCP Client SDK 一致性测试和多节点会话/撤权收敛测试；这些需要在接入真实客户端后补充。
