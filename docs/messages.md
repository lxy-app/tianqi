# Anthropic Messages 数据面与额度契约

> 文档状态：当前实现说明
> 日期：2026-12-22

本文描述 `GET /v1/models`、`POST /v1/messages`、Anthropic Messages 与 OpenAI Compatible 上游转发、数据面双认证、用户组模型授权、按模型定价币种（CNY/USD）扣减的货币余额和用量流水。这里的“真实转发”指真实执行上游 HTTP 请求与响应/SSE 处理（Anthropic Messages 原生转发，或 OpenAI Chat Completions 双向协议转换），**不是硬编码连接 Anthropic 或 DeepSeek 官方服务**。上游地址、协议、渠道凭证和实际上游模型名只来自当前路由选中的已启用资产。

## 1. 公开数据面协议

### 1.1 模型目录

```http
GET /v1/models?limit=1000
anthropic-version: 2023-06-01
x-api-key: <gateway-api-key>
```

模型目录与 Messages 使用相同的双认证规则，也可用 `Authorization: Bearer <oidc-access-token>` 替代 `x-api-key`。`anthropic-version` 必须精确为 `2023-06-01`；不需要 `Content-Type`。

- `limit` 缺省为 20，范围为 1–1000；`before_id` 与 `after_id` 互斥，游标是网关中 `data[].id` 返回的逻辑模型名，不是内部 UUID 或上游模型名。
- 结果按逻辑模型名排序，只包含当前身份已获用户组授权且启用的逻辑模型；绑定路由组的 API Key 只包含该组授权的模型，不展示用户其他组模型。未授权或未知游标统一按无效分页请求处理。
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
| `messages` | 1–100 条 `user` / `assistant` 消息；文本字符串或非空内容块数组；支持 text、user 的 base64 image、assistant 的 tool_use/thinking/redacted_thinking 和 user 的 tool_result（内容为字符串或 text block 数组） |
| `system` | 可选文本字符串或非空 text block 数组 |
| `max_tokens` | 正整数，不能超过逻辑模型上下文及选中 ProviderModel 的有效输出上限 |
| `stream` | 可选，默认 `false`；`true` 时返回 SSE |
| `tools` | 可选，最多 128 个自定义工具定义；包含 `name`、可选 `description` 和必须为 JSON object 的 `input_schema`；工具名不能重复 |
| `thinking` | 可选；`{"type":"disabled"}` 或 `{"type":"enabled","budget_tokens":N,"display":"summarized"|"omitted"}`；`N >= 1024` 且小于 `max_tokens`，`display` 缺省为 `summarized`；enabled 仅支持 `anthropic_messages` 路由 |
| `betas` | 可选；为兼容 DSH Extended Thinking，仅允许 `interleaved-thinking-2025-05-14`，接受后不向上游转发；其他 beta 明确拒绝 |

DSH 等 Anthropic SDK 调用方的 API 根地址应填写网关根地址（例如 `http://127.0.0.1:5173`），由 SDK 自行追加 `/v1/messages`；把 `/v1` 写进 baseURL 会请求不存在的 `/v1/v1/messages`。网关的 Provider `base_url` 是上游地址，规则相反：可以带 `/v1`。

图片块只接受 user 消息顶层的 `{"type":"image","source":{"type":"base64","media_type":"...","data":"..."}}`。`media_type` 仅允许 `image/jpeg`、`image/png`、`image/gif`、`image/webp`，`data` 必须是非空标准 base64；URL 图片、assistant 图片和 tool_result 内图片仍明确拒绝。

base64 图片、工具定义、工具结果及其余完整 JSON 请求体都计入逻辑模型 `max_request_bytes` 和全局入口上限。超过所选逻辑模型上限时返回 413 `invalid_request_error`，不会创建调用流水或调用上游。该传输层字段不属于模型能力，管理前端的模型创建、编辑、详情和用户控制台均不展示它；前端保存模型时统一提交 4194304（4 MiB），包括将既有模型遗留的更低值规范化。直接调用管理 API 的高级客户端仍可设置更低的模型级限制。

路由按请求实际需要的输入模态过滤候选：文本、系统提示和工具要求 `text`，图片要求 `image`，图文混合请求要求同一 ChannelModel 对应的 ProviderModel 同时声明两者。过滤后在剩余候选内按权重选择；没有支持所需模态组合的路由时返回 400 `invalid_request_error`，不调用上游。请在 Provider 的供应商模型目录中准确配置 `input_modalities`，只修改逻辑模型名称或 ChannelModel 映射不会授予图片能力。所属 Provider 协议为 `anthropic_messages` 或 `openai_compatible` 的启用渠道均可参与本接口（见第 5 节）。

为兼容 DSH 等客户端，请求中的 `cache_control`、工具定义的 `eager_input_streaming` 和 `strict` 字段会被接受但不转发；网关当前不启用 Prompt 缓存或细粒度工具输入流。URL 图片、Batch、Files、温度、`tool_choice`、`metadata`、adaptive thinking、`output_config` 及其他 Anthropic 字段尚未纳入白名单，不会静默丢弃。`betas` 只接受上表列出的 DSH thinking beta，不表示网关已开放其他 Anthropic beta 能力。未提供 `thinking` 时，`anthropic_messages` 上游请求省略该字段并使用模型默认值；显式 disabled 时发送 `{"type":"disabled"}`；enabled 时原样保留 `budget_tokens` 与 `display`。`openai_compatible` 不猜测厂商推理参数：enabled 或历史消息携带 thinking/redacted_thinking 时返回 400 `unsupported_thinking`，且不调用上游。混合协议候选不会自动降级，thinking 请求应使用只含 Anthropic Messages 渠道的路由。`/v1/chat/completions` 仍未注册。

非流式响应和 SSE `message_start.message.model` 均恢复为请求的逻辑模型名，不暴露实际上游模型名。Anthropic 上游响应内容块支持 `text`、`tool_use`、`thinking` 与 `redacted_thinking`；thinking 的 `signature` 和 redacted_thinking 的 `data` 会原样交给客户端，后续 assistant 历史也必须按原顺序原样回放。`stop_reason` 可为 `end_turn`、`max_tokens` 或 `tool_use`（Anthropic 上游也可能返回 `stop_sequence` 及透传的合法 `stop_sequence` 文本）。错误使用 Anthropic 风格 `{"type":"error","error":{"type":"...","message":"..."}}`，不复用管理 API 错误信封，也不透传上游错误正文。主要错误映射：

| 场景 | HTTP 状态与 `error.type` | 说明 |
|---|---|---|
| 请求体/版本/模态不匹配或输出上限非法 | `400 invalid_request_error` | 不调用上游；已产生预留时按失败释放 |
| OpenAI Compatible 路由收到 enabled thinking 或 thinking 历史块（`unsupported_thinking`） | `400 invalid_request_error` | 不调用上游；已产生预留时按失败释放，不猜测厂商私有推理字段 |
| 请求字节数超过逻辑模型 `max_request_bytes`（`request_body_too_large`） | `413 invalid_request_error` | 预留前拒绝，不调用上游 |
| 未认证 / 无组模型授权 / 逻辑模型不存在 | `401 authentication_error` / `403 permission_error` / `404 not_found_error` | 按数据面认证与授权边界返回 |
| 余额不足或实例并发超限（含上游 429） | `429 rate_limit_error` | 上游 429 记录 `upstream_rate_limited` 并释放预留 |
| 快照不可用或陈旧、路由无可用候选 | `503 overloaded_error`（`The model route is temporarily unavailable.`） | 仅真正的快照/路由不可用使用 `overloaded_error` |
| 渠道凭证不可用（`credential_unavailable`） | `503 api_error`（`The selected channel credential is unavailable.`） | 不再伪装成模型路由过载 |
| 网关存储不可用（`store_unavailable`） | `503 api_error`（`The model gateway storage is temporarily unavailable.`） | 不再伪装成模型路由过载 |
| 上游请求超时 | `504 api_error` | 已发出请求的 `unknown` 结果保留预留、不自动重放 |
| 上游凭证拒绝、上游明确拒绝、上游不可用或响应协议非法 | `502 api_error` | `error.message` 固定为 `The upstream model request did not complete successfully.`，具体分类写入 `message_calls.error_code` |

历史 `message_calls` 中已存在的 `error_code = 'unsupported_channel_protocol'` 记录仅表示旧版本在开放 OpenAI 上游前拒绝过该请求；`error_code` 是无 CHECK 约束的 `text` 列，新版本不再产生该错误分类。

## 2. 数据面认证

### 2.1 OIDC Access Token

- 每次调用向启动时 Dex Discovery 确认的固定 UserInfo endpoint 发起带 Bearer Token 的 GET；禁重定向，连接超时 3 秒、请求超时 10 秒、响应上限 2 MiB。
- UserInfo 必须返回合法 `sub`；若返回 `iss`，必须与配置的 issuer 精确一致。issuer 缺失时使用启动配置中的已审核 issuer。
- 网关用 `(issuer, sub)` 查找现有本地 `active` 用户；数据面不即时创建用户。用户需先通过现有登录链完成本地身份同步。
- 不使用 Token 或请求 Header 中自报的用户、组或租户。组成员关系以 PostgreSQL 中已同步关系为准。
- 数据面租户由本地用户归属决定。新 OIDC 身份可由 `platform_admin` 通过 `(issuer, subject)` 预绑定到指定租户；未绑定身份继续进入 `default` 以兼容存量，既有用户不因绑定变化而迁移。登录同步只重建该用户实际租户内的 IdP 组，保留本地组。
- 会话认证、OIDC UserInfo 映射、API Key 认证和 Messages 预留均要求用户所属租户为 `active`。禁用租户优先于用户状态及租户/用户 API Key 的 OR 策略；已开始调用的流式中断与对账不在禁用事务内承诺。
- 当前每次数据面请求都访问 UserInfo，没有 OIDC 验证缓存；Dex/UserInfo 不可用时请求失败关闭。

### 2.2 自助网关 API Key

- 默认禁止创建。`tenants.api_keys_enabled` 或 `users.api_keys_enabled` 任一为 `true` 时，已登录 active 用户才能创建自己的 Key；关闭两侧策略后，已有 Key 也会在每次认证及调用预留复核时失败。
- Key 形如 `tq_sk_<43 个 URL-safe 字符>`，由 32 字节安全随机数生成。数据库只保存 SHA-256 哈希和不完整 prefix，列表不回显秘密；完整 Key 仅在创建响应的 `secret` 字段出现一次。
- 支持自定义 label、可选 RFC3339 `expires_at`、列表和撤销。每个用户最多 10 条未撤销 Key，撤销操作幂等。API Key 仅绑定当前本地用户，不接受客户端指定目标用户。
- 创建 Key 时可选绑定本人当前所属的一个 `route_group_id`，创建后不可修改。未绑定时按用户当前组与路由优先级选路；绑定后候选组被限定为该组，不再比较其他组优先级。绑定不产生额外权限：每次调用仍在 PostgreSQL 事务中复核当前成员关系和目标模型组授权，关系失效或绑定组无授权返回 403，不自动解绑或退回其他组。绑定组没有专属 Route 时可以使用共享默认 Route，但不能使用其他组 Route。
- `/api/me/v1/**` 使用现有 OIDC 服务端会话，不要求管理角色；Cookie 写操作继续要求精确同源 Origin。

自助接口：

| 路径 | 用途 |
|---|---|
| `GET /api/me/v1/models` | 当前用户已获组授权且启用的逻辑模型（含可选 `display_name`）；不包含上游连接或凭证信息 |
| `GET /api/me/v1/api-key-policy` | 当前用户是否可自助创建 Key，按租户与用户开关的 OR 结果返回 |
| `GET /api/me/v1/api-keys` | 当前用户 Key 元数据列表 |
| `POST /api/me/v1/api-keys` | 创建当前用户 Key，秘密仅返回一次 |
| `GET /api/me/v1/api-key-route-groups` | 当前用户可选择的本人路由组目录，不包含其他组或成员信息 |
| `POST /api/me/v1/api-keys/{id}/revoke` | 撤销当前用户自己的 Key，成功 204 |
| `GET /api/me/v1/quota` | 当前用户 CNY/USD 两个账户的余额、预留和可用金额（micro 整数，10⁻⁶ 主单位）；调用按模型计价币种扣减对应账户 |
| `GET /api/me/v1/usage?page=1&page_size=20` | 当前用户调用/用量分页，单页最大 100 |

Web 用户控制台以 `/console/models` 为默认入口，提供已授权模型、访问密钥和余额/用量页面。模型列表表示“当前身份已获授权”，不代表上游连通性已经验证；复制调用示例后，实际请求仍执行本文完整认证、授权、路由和配额检查。创建秘密只保存在当前页面的临时状态中，不写入浏览器持久化存储。

## 3. 用户组模型授权

每次调用在预留额度前验证当前用户任一 PostgreSQL 组是否具有目标 ModelAsset 授权；绑定路由组的 API Key 只检查该组。无授权默认拒绝，模型列表或资产可见性不能代替调用授权。禁用的 Model/Route/Channel/Provider/ChannelModel 不会形成可执行路由。授权事务同时返回本次可用于选路的组集合，避免认证后的撤组与选路使用不同身份视图。

同一逻辑模型可以有一条默认 Route 和多条用户组 Route。未绑定 Key 时在授权组命中的 Route 中选择 `priority` 最小者；绑定 Key 时只考虑绑定组 Route；没有组 Route 时才使用默认 Route。选中 Route 后按输入模态过滤并权重选择 ChannelModel，候选为空、模态不匹配、输出上限不符、凭证不可用或上游失败均不跨组或回退默认 Route。禁用整条组 Route 会使它退出后续匹配。Route 创建、更新、优先级和组引用规则见[资产与快照契约](assets.md)。

管理接口：

| 路径 | 用途与权限 |
|---|---|
| `GET/PUT /api/admin/v1/tenant/api-key-policy` | default 租户 API Key 兼容入口；读取允许管理角色，修改仅 `platform_admin` |
| `GET/PUT /api/admin/v1/tenants/{id}/api-key-policy` | 指定租户 API Key 原始策略；仅 `platform_admin` |
| `GET /api/admin/v1/users/{id}/tenant-api-key-policy` | 目标用户实际所属租户的原始策略；仅 `platform_admin` |
| `GET/PUT /api/admin/v1/users/{id}/api-key-policy` | 用户级 API Key 允许开关的读取与修改；仅 `platform_admin` |
| `GET /api/admin/v1/groups` | 组及模型授权列表；仅 `platform_admin` |
| `PUT /api/admin/v1/groups/{id}/model-grants` | 全量替换组授权 `model_ids`；仅 `platform_admin` |
| `GET /api/admin/v1/users/{id}/quota` | 用户 CNY/USD 余额；`platform_admin` 或 `auditor` |
| `POST /api/admin/v1/users/{id}/quota-adjustments` | 以 `operation_id + currency + delta_micros` 幂等调整指定币种余额；仅 `platform_admin` |
| `GET /api/admin/v1/users/{id}/usage` | 用户调用流水；`platform_admin` 或 `auditor` |

策略、组授权和人工余额调整与审计事件在同一事务提交（审计事件 `balance.adjust`）。相同用户和 `operation_id` 的相同币种与金额重放不重复调整；币种或金额不同返回冲突。`delta_micros=0` 无效；金额是 micro（10⁻⁶ 主单位）整数。模型定价币种决定调用扣减哪个账户，不换汇、不跨币种兜底。

模型资产的创建与编辑必须提供 `pricing`（币种与四档 micro / 每百万 Token 单价，输出单价必须大于 0）；改价写入 `asset.update` 审计的 `pricing` 与 `previous_pricing`，并只影响后续调用。

管理页面对网络失败或 503 的未知调额保留原币种、原金额和 `operation_id`，关闭再打开弹窗也不会自动变成新操作；只有完成对账并由管理员明确确认“发起新调额”后才生成新的 ID。组授权中的目录外历史模型 ID 会明确展示，服务端仍默认拒绝包含未知 ID 的全量保存，管理员需核对后显式移除再提交。

## 4. 余额、计费与调用流水

每个用户有 CNY 和 USD 两个货币账户，初始余额均为 0；模型资产的必填定价决定调用使用哪一个币种。金额与单价都是 micro（10⁻⁶）整数，单价单位为"micro / 每百万 Token"。一次调用的顺序为：

```text
双认证 → 快照查找逻辑模型（含定价） → 用户组授权并返回授权组集合 + 按定价币种原子预留
→ 按授权组/API Key 绑组选择默认或组 Route → 参数和有效上限复核 → 按所需输入模态过滤并权重选择 ChannelModel → 解密所选 ChannelCredential
→ 按协议分发固定 Anthropic Messages 或 OpenAI Chat Completions operation（OpenAI 经协议转换）→ 非流式/SSE → 同事务结束流水与结算
```

- 预留金额 `reserve = ceil((max_tokens × output + input_bound × input_price) / 1_000_000)`，其中 `input_bound = min(request_bytes, model.max_context_tokens − max_tokens)`，`input_price = max(input, cache_creation_input, cache_read_input)`。`money_accounts.balance_micros - reserved_micros` 必须足以覆盖预留；`(user_id, currency)` 账户行锁保证多实例并发预留不会超额预留。
- 成功后按已确认 usage 结算：`charge = ceil(Σ 已确认类别 tokens × 对应单价 / 1_000_000)`，并释放预留。缺少的 usage 字段保持 `NULL`，不按零补写、不计费。
- 采用已确认的**末次透支**口径：实际金额可超过预留及剩余余额，余额可因此变负并阻断后续调用；不会为保持非负而少记真实扣费。
- 四档 usage 全部缺失时：`succeeded` 以及已交付过输出（首字节非空）的 `incomplete` 按预留金额扣费并记录 `charge_basis=reservation`；未交付输出的 `incomplete` 与 `failed` 释放预留、不扣费（`charge_basis=none`）。
- `failed` 表示未发送或收到明确拒绝；请求发出后的超时/网络或协议不确定结果记录 `unknown`，不自动重放。`unknown` 持有预留且允许幂等重写诊断，只有后续明确对账为终态才一次性结算/释放；当前没有自动对账任务。已产生部分流后异常或客户端断连记录 `incomplete`，保存已确认 usage。
- `message_calls` 记录调用开始时的币种与四档冻结单价（`currency`、`price_*_micros`）、请求输出上限 `max_tokens`、预留金额 `reserved_micros`、结算金额 `charged_micros` 与依据 `charge_basis`（`usage` / `reservation` / `none`，未结算为 `NULL`）；模型改价只影响后续调用。行内还保存主体、认证方式、API Key ID、逻辑模型、路由/快照/Channel/ChannelModel/Credential ID、命中组、`route_selection`（`api_key_group` / `group_priority` / `default`）、组路由优先级、状态、错误分类、usage、首字节、TTFT 和耗时，不保存 Prompt、响应正文、Authorization 或 Key。历史行的组路由归因字段为 NULL；管理端用量查询返回这些非秘密归因字段。
- `money_ledger` 保存每次预留、释放、结算和人工调整的 `currency`、balance/reserved delta 及事后值。结束操作按调用 ID 幂等，避免重复结算。崩溃时尚未结束的记录保持 `unknown`，需后续对账；当前没有自动对账任务。
- 迁移 `20261219000011_currency_billing.sql` 用货币账户、余额调整和货币账本替换旧 Token 表；该功能未上线，不保留或折算存量 Token 余额。

### 4.1 用量统计与查询

- `GET /api/me/v1/usage/summary` 返回当前用户的请求计数、已确认 Token、按币种扣费、成功率、缓存命中率、成功调用的 TTFT/耗时百分位，以及按 UTC+8 对齐的时间桶和按模型分布。`from`/`to` 为 RFC3339，范围左闭右开；按天最多 90 个自然日，按小时最多 7 天，边界必须对齐 UTC+8 的日/小时。
- `GET /api/admin/v1/usage/summary` 提供相同汇总，可用 `user_id`、`logical_model_id` 缩小范围；`GET /api/admin/v1/usage/breakdown?dimension=user|model` 提供分页榜单，支持 `tokens_total`、`calls`、`charged` 排序，按扣费排序必须提供 `currency`。两者要求 `platform_admin` 或 `auditor`。
- `GET /api/me/v1/usage` 与 `GET /api/admin/v1/users/{id}/usage` 支持 `from`、`to`、`logical_model`、`status`、`charge_basis` 筛选，原分页和响应字段保持兼容。查询只返回调用元数据，不返回 Prompt、响应正文或凭证。
- 统计口径：缺失的 Token 字段不按零补写，缺失用量只计入 `missing_usage`；`pending`/`unknown` 不进入成功率分母，预留金额单独计入 `reserved_outstanding_micros`；CNY/USD 不合并；`charge_basis=reservation` 的金额单独计入 `charged_by_reservation_micros`，不能与按实际用量扣费混作实际成本。模型榜单按 `logical_model_id` 聚合，保留调用时的逻辑模型 ID 和当前显示名。
- 迁移 `20261222000014_usage_analytics.sql` 增加全局时间、模型时间和未结算调用的索引。汇总和榜单使用实时 PostgreSQL 聚合，没有预聚合表或定时任务；应用层统计请求有 5 秒超时，超时返回存储不可用而不是空成功。

## 5. 上游与 SSE 工程边界

### 5.1 共同边界

- 所属 Provider 协议为 `anthropic_messages` 或 `openai_compatible` 的启用渠道均可参与本接口，由 Application 使用的出站端口按快照选中目标的协议分发到对应 Outbound Adapter（`adapter::outbound/provider/dispatch.rs`）。Application 不感知 OpenAI JSON 或 SSE 细节；Handler 只做 Anthropic DTO/SSE 编码，绝不把上游原始 OpenAI SSE 直接透传给调用方。
- 不执行调用方提供的 URL、方法、路径或 Header；两种上游都强制写入路由目标的 `upstream_model`（对调用方隐藏并恢复为逻辑模型名）。下游凭证（`x-api-key`、下游 `Authorization`）绝不透传。
- 组合根创建一个共享的 `reqwest::Client` 供两种上游适配器复用：禁代理、禁重定向，连接时执行 DNS/IP 校验，连接超时 3 秒、响应头超时 30 秒、chunk 空闲超时 60 秒；Application 另有 60 秒流空闲与 15 分钟全流上限。
- 非流式响应体上限 2 MiB；SSE 单行 64 KiB、单事件 1 MiB，逐字节增量处理 CRLF/LF、多行 `data` 和注释行，跨 chunk 截断的多字节 UTF-8 字符不会被拆坏。
- 非 2xx 上游响应不读取、不记录也不透传响应体，统一按状态码映射：401/403 → 上游凭证拒绝（`UpstreamUnauthorized` → 502 `api_error`，流水记 `failed`）；429 → 上游限流（`UpstreamRateLimited` → 429 `rate_limit_error`，记 `failed`）；其余 4xx → 上游拒绝（`UpstreamRejected` → 502 `api_error`，记 `failed`）；5xx → 上游不可用（`UpstreamUnavailable` → 502 `api_error`，请求已发出故记 `unknown` 并保留预留，不自动重放）。
- 上游请求不转发调用方提供的 `cache_control`、`eager_input_streaming` 或 `strict`。Anthropic 上游响应支持 `text`、`tool_use`、`thinking` 与 `redacted_thinking`；图片或其他未知内容块判为非法响应。OpenAI 上游仅转换 `content`/`tool_calls`，普通请求中的 `reasoning_content` 等推理增量字段不会写入下游内容块。
- 下游队列上限 16 个事件；每实例最多 64 个并发 Messages 调用。客户端断连会取消读取上游；开始输出后不切渠道、不换 Key、不拼接降级。当前只选择渠道内首个启用凭证，尚无多 Key 轮询、凭证冷却、认证失败隔离或自动跨渠道/跨用户组降级。

### 5.2 `anthropic_messages` 上游（原生转发）

- URL：Base URL 以 `/v1` 结尾时固定追加 `messages`，否则追加 `/v1/messages`。例如 `https://api.deepseek.com/anthropic` 会请求 `https://api.deepseek.com/anthropic/v1/messages`。
- 凭证与 Header：只注入所选渠道凭证的 `x-api-key` 和固定 `anthropic-version: 2023-06-01`，以及 `Content-Type: application/json`。
- 请求：发送 `model`、`messages`（`text`、`image` base64 source、`tool_use`、`tool_result`、`thinking`、`redacted_thinking`）、可选 `system`、`max_tokens`、`stream` 和 `tools`（`input_schema`）。thinking 缺省时省略该字段，显式 disabled 时发送 `{"type":"disabled"}`；enabled 时发送原请求的 `budget_tokens` 与 `display`。
- 非流式响应与 SSE：校验 `type=message`、`role=assistant`、非空 `id`/`model`、usage 必填字段；SSE 支持 `message_start`、text、thinking、redacted_thinking 与 tool_use 块的 start/delta/stop（`text_delta`、`thinking_delta`、`signature_delta` 与 `input_json_delta`）、`message_delta`、`message_stop` 和 `ping`。thinking start 的初始内容和签名会保留，redacted_thinking 的 `data` 必须非空；tool_use 块 start 的初始 `input` 必须为空对象或缺省。EOF 前未收到 `message_stop` 判为不完整流并失败处理，不伪造成功。

### 5.3 `openai_compatible` 上游（Chat Completions 转换）

`HttpOpenAiMessagesProvider` 把内部 Messages Command/Result/Event 与 OpenAI Chat Completions 协议双向转换。

#### 请求映射（Anthropic → OpenAI）

- **URL**：固定取 `<Provider base_url>/chat/completions`（保留 Base URL 已有路径前缀并去掉末尾空段后追加 `chat/completions`，与模型发现追加 `models` 的规则一致；例如 `https://api.deepseek.com/v1` → `https://api.deepseek.com/v1/chat/completions`）。`ProviderBaseUrl` 已拒绝 query、fragment 和 userinfo。
- **Header**：固定 `Content-Type: application/json` 与 `Authorization: Bearer <渠道上游 Key>`；不发送 `anthropic-version` 或 `x-api-key`。
- **顶层字段**：`model = upstream_model`、`max_tokens`、`stream`；`stream=true` 时附带 `stream_options: {"include_usage": true}` 以获取尾包 usage。`tools` 非空时发送，空数组时不发送 `tools` 字段。不发送 `thinking`、推理强度参数或 `tool_choice`；enabled thinking 或任意 thinking/redacted_thinking 历史块在发出 HTTP 前明确拒绝。

| Anthropic 输入 | OpenAI Chat Completions 表示 |
|---|---|
| `system` | 消息列表首条 `{"role":"system","content":"..."}` |
| user 仅一个 text 块 | `{"role":"user","content":"..."}`（字符串 content） |
| user 多个 text 块或含 base64 image | `{"role":"user","content":[{"type":"text","text":"..."},{"type":"image_url","image_url":{"url":"data:<media_type>;base64,<data>"}}]}`，保持 text/image 相对顺序 |
| user 的 `tool_result` 块 | 每个块生成独立 `{"role":"tool","tool_call_id":<tool_use_id>,"content":<字符串>}`；在该 user 消息的所有 text/image 块之前发送。`is_error` 无 OpenAI 标准字段，不伪造字段，`content` 原样转发 |
| assistant 的 `text` 块 | 多个文本直接拼接为字符串 `content`；无文本但有工具调用时发送 `"content": null` |
| assistant 的 `tool_use` 块 | `tool_calls: [{"id":...,"type":"function","function":{"name":...,"arguments":"<JSON 字符串>"}}]` |
| thinking / redacted_thinking 块 | 不支持，明确返回 400，不转成 text 或静默丢弃 |
| `tools` | `tools: [{"type":"function","function":{"name":...,"description":...(可选省略),"parameters":input_schema}}]` |

#### 非流式响应转换（OpenAI → Anthropic）

- 校验 `object == "chat.completion"`、`id` 与上游 `model` 非空、`choices` 恰好 1 项且 `index == 0`、`message.role == "assistant"`。`id` 作为下游消息 `id`，`model` 替换为请求的逻辑模型名。
- `content`（非空字符串时）先转为 `text` 块，随后按顺序把 `tool_calls` 转为 `tool_use` 块。
- `tool_calls` 防腐：`type` 缺省或为 `"function"`，`id`/`name` 非空、无控制字符且长度不超过 256 字节；`function.arguments` 字符串解析后必须为 JSON object。空串或纯空白 `arguments` 归一化为 `{}`；非法 JSON、数组、字符串、数字等非 object 一律判 `InvalidResponse`（502 `api_error`，请求已发出记 `unknown`、保留预留、不重放）。
- `stop_reason` 映射：`stop` 与 `content_filter` → `end_turn`；`length` → `max_tokens`；`tool_calls` 与 `function_call` → `tool_use`；`stop_sequence` 恒为 `null`。非流式响应的 `finish_reason` 若为 `null`、缺失或未知字符串，判为 `InvalidResponse`——上游未明确结束的响应绝不记为 `succeeded`。

#### 流式 SSE 转换（OpenAI → Anthropic）

- 只接受 `Content-Type: text/event-stream`（可带 charset 参数）与 `object == "chat.completion.chunk"`、非空且全流一致的 `id`、`choices` 长度 ≤1 且 `index == 0`、`delta.role` 若存在须为 `"assistant"`。SSE 注释行与名为 `ping` 的事件被忽略；名为 `error` 的事件或携带非法 JSON 的 `data` 判为流错误。
- 事件序列：收到首个合法 chunk 立即发出 `message_start`（`id` 取上游流 `id`，Application 内部 usage 保持全 `None`），随后发出内容块事件，最后发出 `message_delta` 与 `message_stop`。block `index` 从 0 连续分配，所有打开的 block 在收到 `finish_reason` 时按 index 升序发出 `content_block_stop`。`delta.reasoning_content` 等非文本/工具字段不产生下游事件。
- 工具调用流：
  - 同一 OpenAI `tool_calls[].index` 的片段独立累积 `id`、分片 `name` 与 `arguments`（兼容 `name` 在 `id` 之前分片到达或重复全名）；冲突的重复 `id` 或 `type != "function"` 判为流错误。
  - 只有在累计到非空 `id` 与非空 `name` 后才发出 `content_block_start`（`tool_use`），已缓冲的 `arguments` 片段立即作为 `input_json_delta` 补发，后续片段直接流式转发。
  - 零参数工具（没有任何参数字节）在关闭前补发 `partial_json = "{}"`，保证 Anthropic SDK 按序拼接 `partial_json` 后得到可解析的 JSON 对象。
- 用量与计费一致性：
  - OpenAI 的 `prompt_tokens` **包含**缓存命中 token，而 Anthropic `input_tokens` **不含** `cache_read_input_tokens`。网关按 `input = prompt_tokens - cached_tokens` 计算非缓存输入（`cached_tokens` 优先取 `prompt_tokens_details.cached_tokens`，缺失时取 DeepSeek 风格的 `prompt_cache_hit_tokens`；若 `cached > prompt_tokens` 或字段为负数/非整数/超出 `i64` 判 `InvalidResponse`），`cache_read_input_tokens = cached_tokens`（未上报则为 `None`），`output_tokens = completion_tokens`。`cache_creation_input_tokens` 恒为缺失（`None`），不按 0 伪报，避免缓存 token 被按普通输入价与缓存价重复扣费。
  - `message_delta` 携带累计确认的最新 usage（合并规则为按字段覆盖而非累加，兼容上游在多个 chunk 重复发送累计 usage）；`message_start` 内部 usage 为全 `None`，避免伪造 `0` 用量触发 0 元扣费。若上游完全没有上报任何 usage，`succeeded` 流按第 4 节规则使用预留金额兜底结算。
  - 为满足 Anthropic SDK 对 `message_start.message.usage` 必填整数字段的解析要求，网关向调用方编码 `message_start` 时始终写出整数 `input_tokens` 和 `output_tokens`（流开始尚未知时在线格式中写 `0`，内部 `TokenUsage` 仍为 `None` 不参与计费合并）。
- 终止与异常边界：只有先收到合法 `finish_reason`（通过上述映射校验、全部工具参数完整可解析为 JSON object 且所有工具均已发出 `content_block_start`、所有 block 已关闭），再以 `data: [DONE]` 结束（允许 `[DONE]` 后无末尾空行直接 EOF），才产出 `message_delta` + `message_stop`。
  - `[DONE]` 前缺少 `finish_reason`、EOF 前未收到 `[DONE]`、`finish_reason` 重复出现、`finish_reason` 后仍出现新文本或工具增量、工具 `arguments` 在结束时非法 JSON/非 object、或工具直到结束仍缺 `id`/`name`：一律判为协议/不完整流错误。若此前尚未产出内容则按 `MessagesService` 失败语义处理，若已产出 `message_start`/增量则流水记 `incomplete`（按已确认 usage 或规则结算），并向调用方发送 SSE `event: error`（Anthropic 错误信封），绝不发送伪造的 `message_stop`。
  - 内存有界：流内累计缓存的工具 `arguments` 总量不超过 2 MiB，单个工具 `id`/`name` 不超过 256 字节，单流分配 block 数与 OpenAI 工具索引数均不超过 1024；超出即判协议错误。单 chunk 解析产出的事件数受 SSE 事件大小与 block 数上限共同约束，队列满时通过有界 `mpsc` 自然形成背压，不缓存完整上游响应体。

## 6. 验证边界

纯单元、Application fake port、本地 Axum mock 和公开路由测试可以验证协议与故障语义，但不等于已经连接任何真实公网 Provider。真实 PostgreSQL 迁移、并发预留、结算幂等测试必须使用独立 PostgreSQL 18 `TIANQI_TEST_DATABASE_URL` 显式运行； ignored 不能计作通过。
