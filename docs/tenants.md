# 租户管理与隔离契约

> 文档状态：平台托管型多租户实施契约
> 日期：2026-12-23

## 1. 范围与边界

租户是用户、用户组、模型/Provider/Channel/Route、MCP 资产、策略、调用、账本与审计的隔离边界。本期采用共享 PostgreSQL 表与 `tenant_id` 隔离，不引入分库分表、跨租户共享资产、自定义角色或租户资金池。

现有 `platform_admin` / `auditor` / `viewer` 仍是平台级固定角色。租户管理写操作和身份预绑定仅允许 `platform_admin`；本期不新增 `tenant_admin`。普通用户只访问本人所属租户的授权模型、API Key、余额和用量。

存量用户、资产、策略、Key、余额与历史记录继续属于 `default`。租户 UUID 与 `slug` 稳定，`slug` 创建后不可修改；不提供租户硬删除。

## 2. 租户生命周期

租户保存名称、不可变 slug、可选描述、`active/disabled` 状态、API Key 原始开关和时间戳。创建后 API Key 策略默认关闭，MCP 策略为空并保持默认拒绝，不复制其他租户资产或授权。

禁用租户在同一 PostgreSQL 事务中：

1. 锁定并复核租户与平台管理员 invariant；
2. 将租户标记为禁用；
3. 撤销该租户全部未撤销会话；
4. 写入 `tenant.disable` 审计。

禁用状态覆盖用户状态及租户/用户 API Key 的 OR 策略：该租户的新登录、已有会话、OIDC Access Token 和 API Key 数据面请求均失败。已有 Key、资产、授权、余额和历史流水不删除。禁用不承诺强制中断已经开始的上游调用或 SSE；在途调用继续按现有取消、结束和对账规则处理。

若禁用会使平台失去最后一个活跃 `platform_admin`，返回 `409 last_platform_admin`。没有活跃平台管理员的新租户仍可禁用。启用不恢复旧会话；用户需重新登录，Key 是否可用仍取决于用户状态和既有策略。

## 3. OIDC 身份预绑定与入租

一个 `(issuer, subject)` 只属于一个租户。平台管理员可在目标租户预绑定尚未登录的 OIDC 身份：

- 首次 Web 登录时，绑定记录决定新用户的 `tenant_id`。
- 未绑定的新身份继续进入 `default`，保持存量 JIT 兼容。
- 已存在用户永远保持原租户，后续新增或删除绑定都不会迁移用户。
- 不允许通过绑定把既有身份分配到另一个租户。
- 登录同步只重建该用户所属租户内的 IdP 组关系，保留本地组关系。
- 不使用邮箱域名、请求 Header 或前端选择结果作为可信租户身份。

删除绑定不影响已经创建的用户。禁用租户不接受新的身份绑定。

## 4. 数据面解析

公开数据面 URL 不变：

- `GET /v1/models`
- `POST /v1/messages`
- `POST /mcp/{service}`

租户来自已认证用户或 API Key 对应的本地用户记录。快照按租户 slug 分区，每个分区独立保存逻辑模型、路由、MCP 服务和当前策略；不同租户可以使用相同模型名和 MCP 服务名。

快照加载同时登记所有租户 slug，因此没有资产的空租户有合法空分区：模型不存在返回既有 NotFound 语义，MCP 服务不存在或未完成授权不会被放行。完全未知的分区、快照不可用或陈旧仍失败关闭，不回退 `default`。

创建租户在事务提交后发送现有本地资产变更通知，加速新空分区的快照刷新；通知失败不撤销已提交创建，跨实例仍依赖周期全量校准。租户启停不改变快照分区集合，访问收口由认证和调用事务中的状态复核完成。

每次 Messages 调用仍在 PostgreSQL 中复核用户、组和模型的同租户关系、租户状态、模型授权及余额；快照可见性不能替代数据库授权。每次 MCP 调用使用本租户当前策略重新授权，不继承或回退其他租户策略。

## 5. 管理 API

所有租户生命周期与身份绑定接口仅允许 `platform_admin`。

| 方法与路径 | 用途 |
| --- | --- |
| `GET /api/admin/v1/tenants` | 分页、按名称/slug 搜索、状态筛选 |
| `POST /api/admin/v1/tenants` | 创建租户，API Key 默认关闭 |
| `GET /api/admin/v1/tenants/{id}` | 详情及用户/资产统计 |
| `PUT /api/admin/v1/tenants/{id}` | 修改名称与描述，不能修改 slug |
| `POST /api/admin/v1/tenants/{id}/disable` | 禁用并撤销会话 |
| `POST /api/admin/v1/tenants/{id}/enable` | 启用，不恢复旧会话 |
| `GET/PUT /api/admin/v1/tenants/{id}/api-key-policy` | 指定租户原始 API Key 开关 |
| `GET/POST /api/admin/v1/tenants/{id}/identity-bindings` | 查询或创建身份预绑定 |
| `DELETE /api/admin/v1/tenants/{id}/identity-bindings/{binding_id}` | 删除预绑定，不影响既有用户 |
| `GET /api/admin/v1/users/{id}/tenant-api-key-policy` | 查询目标用户实际所属租户的原始开关 |

原 `GET/PUT /api/admin/v1/tenant/api-key-policy` 保留为 `default` 租户兼容入口。用户级和租户级原始开关继续按 OR 计算有效 API Key 策略；租户禁用是独立且更高的阻断条件。

主要错误码：

| 错误码 | HTTP | 含义 |
| --- | --- | --- |
| `invalid_tenant` | 400 | 名称、slug 或描述非法 |
| `invalid_identity_binding` | 400 | issuer 或 subject 非法 |
| `tenant_not_found` | 404 | 租户或绑定不存在 |
| `tenant_slug_conflict` | 409 | slug 已存在 |
| `identity_binding_conflict` | 409 | 身份已有冲突绑定或既有用户属于其他租户 |
| `last_platform_admin` | 409 | 禁用会破坏最后平台管理员保护 |
| `tenant_unavailable` | 503 | 租户存储不可用 |

写请求继续使用现有服务端会话、精确同源 Origin 与 `Sec-Fetch-Site` 校验。前端不自动重放创建、启停或绑定写操作；网络失败或 503 后先刷新详情或查询审计核对实际结果。

## 6. 现有管理资源的租户上下文

资产与用户组列表/创建、MCP 列表/创建/策略发布以及管理端用量汇总/榜单支持显式 `tenant_id`。资产、用户组和 MCP 省略时保持 `default` 兼容语义；管理端用量省略时保持既有全平台汇总语义，页面在租户目录就绪后显式提交当前租户 ID。按 UUID 获取的详情和更新仍由平台级角色授权；所有引用必须在事务内复核同租户和启用状态。

管理页面把当前租户 ID 放在 URL 查询参数中。列表查询缓存键包含完整租户上下文；切换租户不会复用其他租户的列表内容。创建资产或策略时必须选定具体租户，编辑不改变资产归属。

## 7. 历史归属、审计与日志

`message_calls`、`money_ledger`、`balance_adjustments` 和 `mcp_execution_records` 在写入时保存不可变 `tenant_id`，存量按用户归属回填。历史报表不能仅通过当前用户租户反推历史归属。

`audit_events` 增加可空 `tenant_id`；存量事件归入 `default`。租户、资产、MCP、用户组、策略、额度和模型发现写操作按目标资源所属租户记录，而不是一律采用操作者所属租户。

审计详情不包含 API Key、上游凭证、Authorization、Prompt 或请求/响应正文。`tenant_id` 不作为进程 Metrics 的高基数身份标签。

## 8. 明确不在本期

- 租户硬删除与跨租户资产共享
- 同一 OIDC 身份同时加入多个租户
- `tenant_admin`、自定义角色、Casbin 或 ABAC
- 租户共享钱包、合同价、折扣、开票和自动对账
- SCIM、每租户独立 IdP、批量撤权
- 每租户独立 KMS/Vault、分库分片、Redis 或集中式快照注册中心
- 禁用租户时强制终止已经开始的流式调用
