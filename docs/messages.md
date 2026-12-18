# Anthropic Messages 数据面与额度契约

> 文档状态：当前实现说明
> 日期：2026-12-18

本文描述 `GET /v1/models`、`POST /v1/messages`、Anthropic 兼容上游转发、数据面双认证、用户组模型授权、累计 Token 余额和用量流水。这里的“真实转发”指真实执行 Anthropic Messages 协议的 HTTP 请求与响应处理，**不是硬编码连接 Anthropic 官方服务**。上游地址、协议、渠道凭证和实际上游模型名只来自当前路由选中的已启用资产。

## 1. 公开数据面协议

### 1.1 模型目录

```http
GET /v1/models?limit=1000
anthropic-version: 2023-06-01
x-api-key: <gateway-api-key>
```

模型目录与 Messages 使用相同的双认证规则，也可用 `Authorization: Bearer <oidc-access-token>` 替代 `x-api-key`。`anthropic-version` 必须精确为 `2023-06-01`；不需要 `Content-Type`。

- `limit` 缺省为 20，范围为 1–1000；`before_id` 与 `after_id` 互斥，游标是网关中 `data[].id` 返回的逻辑模型名，不是内部 UUID 或上游模型名。
- 结果按逻辑模型名排序，只包含当前身份已获用户组授权且启用的逻辑模型；未授权或未知游标统一按无效分页请求处理。
- 响应采用 Anthropic Models List 的 `data`、`has_more`、`first_id`、`last_id` 信封。模型项包含 `type=model`、逻辑模型 `id`、`display_name`（模型名称，未配置时回退为逻辑模型 `id`）、资产 `created_at` 和逻辑模型 `context_window`。
- 当前不返回 `max_tokens`：有效输出上限取决于实际选中的 ProviderModel，Messages 调用仍按该上限校验，不能用逻辑模型上下文大小冒充输出上限。
- 目录查询不调用上游、不检查余额或路由连通性，也不授予调用权限；Messages 每次调用仍执行完整认证、逐模型授权、配额和路由检查。响应不暴露内部资产 UUID、Provider、Channel、上游模型、Base URL、请求字节限制或凭证，并使用 `Cache-Control: no-store`。

匿名或无效凭证返回 401，错误版本与非法分页返回 400，存储不可用返回 503；错误格式与 Messages 一致。

### 1.2 Messages

```http
POST /v1/messages
Content-Type: application/json
anthropic-version: 2023-06-01
x-api-key: <gateway-api-key>
```

也可用 `Authorization: Bearer <oidc-access-token>` 替代 `x-api-key`，但两种凭证不能同时提供。`anthropic-version` 必须精确为 `2023-06-01`。

当前只接受以下请求字段，未知字段明确拒绝：

| 字段 | 约束 |
|---|---|
| `model` | 网关逻辑模型名；不能指定上游模型名 |
| `messages` | 1–100 条 `user` / `assistant` 消息；文本字符串或非空内容块数组；支持 text、assistant 的 tool_use 和 user 的 tool_result（内容为字符串或 text block 数组） |
| `system` | 可选文本字符串或非空 text block 数组 |
| `max_tokens` | 正整数，不能超过逻辑模型上下文及选中 ProviderModel 的有效输出上限 |
| `stream` | 可选，默认 `false`；`true` 时返回 SSE |
| `tools` | 可选，最多 128 个自定义工具定义；包含 `name`、可选 `description` 和必须为 JSON object 的 `input_schema`；工具名不能重复 |

DSH 等 Anthropic SDK 调用方的 API 根地址应填写网关根地址（例如 `http://127.0.0.1:5173`），由 SDK 自行追加 `/v1/messages`；把 `/v1` 写进 baseURL 会请求不存在的 `/v1/v1/messages`。网关的 Provider `base_url` 是上游地址，规则相反：可以带 `/v1`。

为兼容 DSH 等客户端，请求中的 `cache_control`、工具定义的 `eager_input_streaming` 和 `strict` 字段会被接受但不转发；网关当前不启用 Prompt 缓存或细粒度工具输入流。图片、Extended Thinking、Batch、Files、温度、`tool_choice`、`metadata` 及其他 Anthropic 字段尚未纳入白名单，不会静默丢弃。上游请求固定显式携带 `thinking: {"type":"disabled"}`，避免默认开启思考的 Anthropic 兼容 Provider 返回网关尚不支持的 thinking 内容块；这不表示调用方可以启用 Extended Thinking。`/v1/chat/completions` 仍未注册。

非流式响应和 SSE `message_start.message.model` 均恢复为请求的逻辑模型名，不暴露实际上游模型名。响应内容块支持 `text` 与 `tool_use`；`stop_reason` 可为 `tool_use`。错误使用 Anthropic 风格 `{"type":"error","error":{"type":"...","message":"..."}}`，不复用管理 API 错误信封，也不透传上游错误正文。

## 2. 数据面认证

### 2.1 OIDC Access Token

- 每次调用向启动时 Dex Discovery 确认的固定 UserInfo endpoint 发起带 Bearer Token 的 GET；禁重定向，连接超时 3 秒、请求超时 10 秒、响应上限 2 MiB。
- UserInfo 必须返回合法 `sub`；若返回 `iss`，必须与配置的 issuer 精确一致。issuer 缺失时使用启动配置中的已审核 issuer。
- 网关用 `(issuer, sub)` 查找现有本地 `active` 用户；数据面不即时创建用户。用户需先通过现有登录链完成本地身份同步。
- 不使用 Token 或请求 Header 中自报的用户、组或租户。组成员关系以 PostgreSQL 中已同步关系为准。
- 当前每次数据面请求都访问 UserInfo，没有 OIDC 验证缓存；Dex/UserInfo 不可用时请求失败关闭。

### 2.2 自助网关 API Key

- 默认禁止创建。`tenants.api_keys_enabled` 或 `users.api_keys_enabled` 任一为 `true` 时，已登录 active 用户才能创建自己的 Key；关闭两侧策略后，已有 Key 也会在每次认证及调用预留复核时失败。
- Key 形如 `tq_sk_<43 个 URL-safe 字符>`，由 32 字节安全随机数生成。数据库只保存 SHA-256 哈希和不完整 prefix，列表不回显秘密；完整 Key 仅在创建响应的 `secret` 字段出现一次。
- 支持自定义 label、可选 RFC3339 `expires_at`、列表和撤销。每个用户最多 10 条未撤销 Key，撤销操作幂等。API Key 仅绑定当前本地用户，不接受客户端指定目标用户。
- `/api/me/v1/**` 使用现有 OIDC 服务端会话，不要求管理角色；Cookie 写操作继续要求精确同源 Origin。

自助接口：

| 路径 | 用途 |
|---|---|
| `GET /api/me/v1/models` | 当前用户已获组授权且启用的逻辑模型（含可选 `display_name`）；不包含上游连接或凭证信息 |
| `GET /api/me/v1/api-key-policy` | 当前用户是否可自助创建 Key，按租户与用户开关的 OR 结果返回 |
| `GET /api/me/v1/api-keys` | 当前用户 Key 元数据列表 |
| `POST /api/me/v1/api-keys` | 创建当前用户 Key，秘密仅返回一次 |
| `POST /api/me/v1/api-keys/{id}/revoke` | 撤销当前用户自己的 Key，成功 204 |
| `GET /api/me/v1/quota` | 当前用户余额、预留和可用 Token |
| `GET /api/me/v1/usage?page=1&page_size=20` | 当前用户调用/用量分页，单页最大 100 |

Web 用户控制台以 `/console/models` 为默认入口，提供已授权模型、访问密钥和额度/用量页面。模型列表表示“当前身份已获授权”，不代表上游连通性已经验证；复制调用示例后，实际请求仍执行本文完整认证、授权、路由和配额检查。创建秘密只保存在当前页面的临时状态中，不写入浏览器持久化存储。

## 3. 用户组模型授权

每次调用在预留额度前验证当前用户任一 PostgreSQL 组是否具有目标 ModelAsset 授权。无授权默认拒绝，模型列表或资产可见性不能代替调用授权。禁用的 Model/Route/Channel/Provider/ChannelModel 不会形成可执行路由。

管理接口：

| 路径 | 用途与权限 |
|---|---|
| `GET/PUT /api/admin/v1/tenant/api-key-policy` | default 租户 API Key 策略；读取允许管理角色，修改仅 `platform_admin` |
| `GET/PUT /api/admin/v1/users/{id}/api-key-policy` | 用户级 API Key 允许开关的读取与修改；仅 `platform_admin` |
| `GET /api/admin/v1/groups` | 组及模型授权列表；仅 `platform_admin` |
| `PUT /api/admin/v1/groups/{id}/model-grants` | 全量替换组授权 `model_ids`；仅 `platform_admin` |
| `GET /api/admin/v1/users/{id}/quota` | 用户额度；`platform_admin` 或 `auditor` |
| `POST /api/admin/v1/users/{id}/quota-adjustments` | 以 `operation_id + delta_tokens` 幂等调整余额；仅 `platform_admin` |
| `GET /api/admin/v1/users/{id}/usage` | 用户调用流水；`platform_admin` 或 `auditor` |

策略、组授权和人工额度调整与审计事件在同一事务提交。相同用户和 `operation_id` 的相同 delta 重放不重复调整；不同 delta 返回冲突。`delta_tokens=0` 无效，不涉及金额或费用。

管理页面对网络失败或 503 的未知调额保留原 Token 数和 `operation_id`，关闭再打开弹窗也不会自动变成新操作；只有完成对账并由管理员明确确认“发起新调额”后才生成新的 ID。组授权中的目录外历史模型 ID 会明确展示，服务端仍默认拒绝包含未知 ID 的全量保存，管理员需核对后显式移除再提交。

## 4. 配额、结算与调用流水

用户初始累计 Token 余额为 0。一次调用的顺序为：

```text
双认证 → 快照查找逻辑模型 → 用户组授权 + 原子预留 max_tokens
→ 参数和有效上限复核 → 权重选择 ChannelModel → 解密所选 ChannelCredential
→ 固定 Anthropic Messages operation → 非流式/SSE → 同事务结束流水与结算
```

- `token_accounts.balance_tokens - reserved_tokens` 必须足以覆盖 `max_tokens` 才可预留；账户行锁保证多实例并发预留不会超额预留。
- 成功后按上游确认的 `input_tokens + output_tokens + cache_creation_input_tokens + cache_read_input_tokens` 结算并释放预留。缺少的 usage 字段保持 `NULL`，不按零补写。
- 采用已确认的**末次透支**口径：实际总量可超过预留及剩余余额，余额可因此变负并阻断后续调用；不会为保持非负而少记真实用量。
- `failed` 表示未发送或收到明确拒绝；请求发出后的超时/网络或协议不确定结果记录 `unknown`，不自动重放。`unknown` 持有预留且允许幂等重写诊断，只有后续明确对账为终态才一次性结算/释放；当前没有自动对账任务。已产生部分流后异常或客户端断连记录 `incomplete`，保存已确认 usage。
- `message_calls` 保存主体、认证方式、逻辑模型、路由/快照/Channel/ChannelModel/Credential ID、状态、错误分类、预留、usage、首字节、TTFT 和耗时，不保存 Prompt、响应正文、Authorization 或 Key。
- `token_ledger` 保存每次预留、释放、结算和人工调整的 balance/reserved delta 及事后值。结束操作按调用 ID 幂等，避免重复结算。崩溃时尚未结束的记录保持 `unknown`，需后续对账；当前没有自动对账任务。

## 5. 上游与 SSE 工程边界

- 仅所属 Provider 为 `anthropic_messages` 的渠道可参与本接口；`openai_compatible` Provider 下的渠道保留模型发现，但尚未实现 Messages 转换。
- Base URL 以 `/v1` 结尾时固定追加 `/messages`，否则追加 `/v1/messages`。不执行调用方提供的 URL、方法、路径或 Header。
- 上游请求强制写入 ChannelModel 的 `upstream_model`，并只注入所选凭证的 `x-api-key` 与固定 `anthropic-version`。下游凭证绝不透传。
- 复用组合根 Client，禁代理、禁未审核重定向，并在连接时复用 DNS/IP 校验。连接超时 3 秒、响应头超时 30 秒、chunk 空闲超时 60 秒；Application 另有 60 秒流空闲与 15 分钟全流上限。
- 上游请求转发 `tools`、text、tool_use 和 tool_result 内容块；不转发调用方提供的 `cache_control`、`eager_input_streaming` 或 `strict`。
- 非流式响应上限 2 MiB；SSE 单行 64 KiB、单事件 1 MiB，逐 chunk 解析 CRLF/LF、多行 data、注释和 ping，支持的事件为 `message_start`、text 与 tool_use 内容块的 start/delta/stop（含 `input_json_delta`）、`message_delta`、`message_stop` 和 `ping`。tool_use 块 start 的初始 `input` 必须为空对象或缺省；文本块只接受 `text_delta`，tool_use 块只接受 `input_json_delta`。
- 下游队列上限 16 个事件；每实例最多 64 个并发 Messages 调用。客户端断连会取消读取上游；开始输出后不切渠道、不换 Key、不拼接降级。
- 当前只选择渠道内首个启用凭证，尚无多 Key 轮询、凭证冷却、认证失败隔离或自动跨渠道降级。

## 6. 验证边界

纯单元、Application fake port、本地 Axum mock 和公开路由测试可以验证协议与故障语义，但不等于已经连接任何真实公网 Provider。真实 PostgreSQL 迁移、并发预留、结算幂等测试必须使用独立 PostgreSQL 18 `TIANQU_TEST_DATABASE_URL` 显式运行； ignored 不能计作通过。
