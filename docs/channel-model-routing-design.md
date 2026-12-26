# 渠道、凭证池与模型映射设计

> 文档状态：设计记录；控制面与 Anthropic Messages 最小闭环已实现，后续调度能力仍属规划
> 日期：2026-12-17
> 范围：Provider/Channel 拆分、上游凭证池、对外模型到上游模型的映射、Anthropic Messages 优先的数据面调用链
> 基线：[资产与快照契约](assets.md)、[模型供应商目录设计](provider-model-catalog-design.md)、[架构与 AI 编码规范](architecture.md)、[总体设计](../rust-ai-gateway-design.md)

本文最初是渠道拆分与数据面的实施方案。2026-12-17 第一阶段控制面和第二阶段 Messages 最小闭环已经实现：Provider、渠道、渠道模型、多条渠道凭证、渠道模型发现和路由候选绑定已完成领域、PostgreSQL、管理 API、生成契约及测试。当前 Provider 拥有一个协议、一个 Base URL 和供应商模型目录；Channel 只保存 Provider 引用、账号/套餐与渠道模型，并可保存多条独立凭证。历史 `00007` 迁移曾把现有 Provider 连接迁到同名默认渠道并保留 legacy AAD，后续 `00009` 再把唯一连接归位到 Provider；两步均作为迁移历史保留。`/v1/messages`、双认证、组模型授权、按模型定价币种扣减的货币余额、非流式/SSE 和用量流水已落地，当前准确契约以 [Messages 数据面契约](messages.md) 为准。OpenAI 上游 Messages 转换已实现（当前精确映射与边界见 [Messages 数据面契约](messages.md) 第 5 节）；多凭证运行时调度与冷却和自动对账仍未实现。下文保留原始设计推演，不能据此把后续能力写成现状。

## 1. 核心决策

1. 当前资产关系为 **Provider（单协议、单 Base URL 与供应商模型目录）→ Channel（账号/套餐资源池）→ ChannelCredential（上游凭证）**。Provider 不保存 API Key 或凭证状态。
2. 渠道是可独立路由、启停和审计的上游资源池，不是单个 Key 的别名；一个渠道已可保存同一账号/套餐内的多个席位 Key 或其他同用途 Key。已保存渠道可以切换 Provider，并在显式重绑供应商模型时保留 `channel_model_id`。
3. 模型映射采用 **ModelAsset（对外模型）→ RouteCandidate → ChannelModel（渠道上游模型）→ ProviderModel（供应商模型）**，第一阶段已落地存储、保存校验和领域路由目标。
4. 后续数据面先在 ChannelModel 候选间选择，再在所选渠道内选择 Credential；不能把每个 Key 展开成 RouteCandidate。当前控制面尚无该两级运行时选择。
5. **对外数据面已优先实现 Anthropic Messages 风格协议**，首个端到端切片为 `POST /v1/messages`，支持非流式和 SSE 流式文本消息。
6. 首期只打通 **Anthropic Messages 入站 → Anthropic Messages 上游**（后续版本已完成 OpenAI Compatible 上游转换，见 [Messages 数据面契约](messages.md) 第 5.3 节）。
7. 用户共享的是网关发布的逻辑模型及调用额度，不直接接触上游账号或 Key。数据面双认证和用户组模型授权已先于真实转发执行。

## 2. 实施状态与演进边界

第一阶段控制面已实现：

- Provider 保存显示名称、唯一 `protocol`、唯一 `base_url` 与供应商模型目录 `ProviderModel`，不保存 API Key 或凭证状态；同一 Provider 下所有 Channel 必然共享同一协议和 Base URL；
- 渠道（Channel）只保存 `provider_id`、账号/套餐标签和有序渠道模型目录；渠道模型绑定 `provider_model_id`，保存稳定的 `channel_model_id`、实际 `upstream_model`、禁用状态和顺序；
- 每个渠道可保存多条加密凭证，标签在渠道内唯一；新凭证使用 v2 AEAD，旧 `provider_credentials` 密文在 `20261217000007_channels.sql` 中直接迁移为 `label='default'`、`aad_version=1`，没有离线解密重绑；
- 渠道切换 Provider 时允许保留 `channel_model_id` 并显式重绑到新 Provider 目录中的 `provider_model_id`；未切换 Provider 时，已有渠道模型的 `provider_model_id` 仍不可修改；
- RouteCandidate 已改为 `channel_id + channel_model_id + weight`，同一路由不能重复渠道，并校验渠道、Provider、渠道模型和模型目录引用；
- 渠道模型发现、旧 Provider 发现路径移除、`channel.model_discovery` 审计、凭证创建/轮换/禁用 API、OpenAPI/TypeScript 生成契约和自动化测试已落地；
- 管理后台 `/admin/assets` 已提供渠道标签页、渠道表单/详情、渠道模型编辑、渠道详情凭证管理和路由 Provider → 渠道 → 渠道模型级联；凭证页面对非 `platform_admin` 只读；
- 快照在渠道或 Provider 禁用时排除候选，领域路由选择返回唯一的渠道、渠道模型、来自其当前 Provider 的协议/Base URL 和实际 `upstream_model`；
- 直接保存生效、禁用、审计和完整不可变快照机制继续沿用，不恢复资产版本、发布、人工审核或全局 release。

后续阶段尚未解决：

- 尚无多凭证轮询、冷却、认证失败隔离、凭证级可用性状态和跨实例协调；
- 尚无 unknown 结果自动对账、多实例调度和完整 OTel（OpenAI 上游 Messages 转换已实现）；
- Messages 的当前认证、配额、流水和 SSE 实现以 [Messages 数据面契约](messages.md) 为准。

## 3. 领域概念与职责

| 概念 | 职责 | 关键内容 |
|---|---|---|
| `Provider` | 表示一个固定协议与固定上游端点，不表示具体账号 | 稳定名称、显示名、唯一协议/Base URL、供应商模型目录 |
| `Channel` | 一个可独立路由、启停、审计的上游账号/套餐资源池 | Provider 引用、账号/套餐标签、ChannelModel 列表 |
| `ChannelCredential` | Channel 下的一个真实 API Key 或席位 Key | 稳定标签、密文、Origin 绑定、启禁用状态、轮换信息 |
| `ProviderModel` | 供应商层面的标准模型目录项 | 稳定 ID、默认上游模型名、通用能力和限制 |
| `ChannelModel` | 某个 Channel 实际可调用的模型 | ProviderModel 引用、实际 `upstream_model`、稳定 ID、位置和启禁用状态 |
| `ModelAsset` | 网关对调用方暴露的逻辑模型 | 对外模型 ID、可选名称、上下文和最大报文限制 |
| `RoutePolicy` | 将逻辑模型分配到多个 ChannelModel | 有序候选、权重、启禁用状态 |
| `Principal` | 数据面已验证的调用主体 | 用户、应用、分组及受控租户上下文；具体 Token 契约另行确认 |

### 3.1 Channel 划分规则

- 不同上游账号：拆 Channel。
- Coding Plan、Token Plan、按量付费等不同套餐：原则上拆 Channel。
- 不同 Base URL 或协议：必须拆 Provider；同一 Provider 的 Channel 不得各自配置不同连接。
- 同一账号/套餐下的多个席位 Key：可以放入同一个 Channel。
- 生产、测试、灾备等不同用途：建议拆 Channel，避免权重和故障状态混淆。

`account_label`、`plan_label` 仅用于受控展示、筛选和审计，不从套餐名称推断余额、费用、配额窗口或限流值。第一阶段尚未记录凭证级席位额度、用量或可用性状态，后续数据面不得假设同一渠道的 Key 共享余额。

### 3.2 关系

```text
Provider 1 ── n Channel 1 ── n ChannelCredential
   │               │
   │               └── 1 ── n ChannelModel
   │                              │
   └── 1 ── n ProviderModel ──────┘

ModelAsset 1 ── 1 RoutePolicy
                     │
                     └── n RouteCandidate ──→ ChannelModel

Principal ──→ 模型调用授权 ──→ ModelAsset
```

## 4. 模型映射与执行目标

### 4.1 目标定义

```text
ProviderDefinition
  display_name
  protocol: ProviderProtocol
  base_url: ProviderBaseUrl
  models: Vec<ProviderModelDefinition>

ChannelDefinition
  provider_id
  account_label
  plan_label
  models: Vec<ChannelModelDefinition>

ChannelModelDefinition
  channel_model_id
  provider_model_id
  upstream_model
  disabled
  position

RouteCandidate
  channel_id
  channel_model_id: Option<Uuid> // 兼容旧数据；所有新保存要求非空
  weight
```

渠道更新允许修改 `provider_id`。切换 Provider 时，可以保留已有 `channel_model_id`，并由管理员显式把它重绑到新 Provider 当前目录中的 `provider_model_id`；RouteCandidate 继续引用同一对稳定 ID，不按上游模型名称自动猜测映射。未切换 Provider 时，已有 `channel_model_id` 的 `provider_model_id` 仍不可修改，只能改变 `upstream_model`、禁用状态和排序。未知或跨渠道的 `channel_model_id` 仍会被拒绝。

`ProviderModel` 保存供应商级通用默认值，`ChannelModel.upstream_model` 才是目标出站请求实际发送的模型 ID。这样同一供应商模型可以在不同账号、套餐或私有部署中映射为不同上游 ID。

第一阶段只实现了渠道模型的 `upstream_model` 映射、顺序和禁用控制；能力、上下文、输出限制和推理档位仍来自 ProviderModel，不存在受限能力覆盖字段。后续确需渠道能力差异时必须增加经过校验的闭集覆盖，不得引入任意参数名、Header、URL 或请求体覆盖。

### 4.2 示例

以下仅表达映射关系，不表示仓库已经存在对应资产；第一阶段控制面可以保存这种关系，但尚不能发起数据面调用：

| 对外模型 | Channel | ChannelModel 实际值 | 路由权重 | Credential |
|---|---|---|---:|---|
| `coding-chat` | `coding-team-a` | `model-a` | 80 | `seat-01`、`seat-02` |
| `coding-chat` | `payg-backup` | `ep-example` | 20 | `main-key` |

后续数据面调用应先按权重选择某一行，再在该行的渠道内选择一个可用 Key。两个渠道可以属于同一 Provider，也可以属于不同 Provider。

### 4.3 已实现的唯一执行目标

领域路由解析已直接返回完整且唯一的执行目标，不选中候选后再按名称反查。当前 `AssetSnapshot::select_route` 返回：

```text
RouteSelection
  route_id
  model_id
  provider_id
  channel_id
  channel_model_id
  protocol
  base_url
  upstream_model
```

快照构建会在渠道或 Provider 禁用、渠道模型禁用，或旧候选未绑定 `channel_model_id` 时排除候选；悬空引用会使整份快照失败关闭。领域测试已验证选中的渠道和渠道模型不会丢失或错配。`RouteSelection` 已由 Messages 数据面消费，包含有效上限但不包含凭证或 `credential_candidates`。凭证材料不得进入 Domain、资产快照或 HTTP DTO，数据面通过 Application Port 按引用解析凭证。

后续数据面需要使用有效限制时，按以下规则由 Application 组合：

```text
上下文上限 = min(ModelAsset.max_context_tokens, ProviderModel.max_context_tokens)
输出上限   = min(ProviderModel.max_output_tokens, ModelAsset.max_context_tokens)
输入模态   = ProviderModel.input_modalities
```

推理档位和其他协议参数采用闭集映射。不同 Provider 可以声明不同协议，但同一 Provider 的所有 Channel 共享 `Provider.protocol`；适配器按所选 ChannelModel 与 `RouteSelection` 中来自当前 Provider 的协议选择已声明的转换规则。

## 5. 凭证池与调度

### 5.1 两级选择（最小闭环已实现，运行时调度尚未实现）

1. **路由选择**：按 RoutePolicy 权重选择 ChannelModel。
2. **凭证选择**：在该 Channel 内选择一个当前可用 Credential。

RouteCandidate 权重表达业务流量分配，Credential 轮询表达渠道内资源使用，两者不能混成同一层权重。不得通过增加重复 Key 的方式隐式放大 Channel 路由权重。

当前 Messages 已按快照选择 ChannelModel，再读取所选渠道首个启用凭证；尚未实现调用期多凭证轮询、冷却和自动降级，因此不能把“一个渠道内多个 Key”描述成已经运行的负载均衡池。

### 5.2 已实现的控制面

- 每个渠道可以保存多条凭证，标签在渠道内唯一；创建、轮换、禁用与对应 `channel.credential.*` 审计、凭证状态变更和快照修订号递增在同一事务提交，提交后才发送不含秘密的有界通知。
- 新凭证使用 `tianqi:channel-credential:v2` AEAD 绑定渠道名称、凭证标签和 Origin，并保存 `aad_version=2`；凭证列表只返回 ID、渠道 ID、标签、禁用状态、Origin 和创建/更新时间，不回显明文或密文。
- Provider 的 Base URL Origin 变化时，只要其任意 Channel 仍存在启用凭证，就拒绝保存并返回 `channel_credential_required`；必须先禁用该 Provider 下所有 Channel 的全部启用凭证。渠道切换 Provider 时也比较切换前后 Provider 的 Origin；若 Origin 不同，必须先禁用该渠道的全部启用凭证。旧凭证仍绑定旧 Origin，不能用于新 Origin，当前也没有重新启用凭证的接口。
- 模型发现和 Messages 都按创建顺序选择所选渠道的首个启用凭证，校验当前 Provider 连接的 Origin 后解密；Channel 或 Provider 禁用、没有启用凭证、主密钥不可用或归属不一致时失败关闭。
- 资产快照不包含凭证或凭证密文，只保存资产定义；模型发现每次从 PostgreSQL 读取当前 Channel、其当前 Provider 连接和启用凭证，并在发现结束后复核二者，不把秘密放入快照或通知。
- 隔离 `401/403/429`、并发上限、冷却、凭证级用量和状态均尚未在数据面实现；现有失败语义仅覆盖发现操作返回的明确错误。

### 5.3 Legacy AAD 兼容方案（已实现）

`20261217000007_channels.sql` 为每个存量 Provider 创建一个同名默认渠道，并把 `provider_credentials` 的密文、nonce、Origin 直接复制为 `channel_credentials` 中 `label='default'`、`aad_version=1` 的记录。迁移不读取明文、不重新加密、不要求管理员逐条重填。

- `aad_version=1`：继续使用旧的 `tianqu:provider-credential:v1` 绑定，以默认渠道名称（与旧 Provider 同名）和保存的 Origin 作为关联数据，不含凭证标签。
- `aad_version=2`：新建凭证和轮换凭证使用 `tianqi:channel-credential:v2` 绑定，以渠道名称、稳定 `label` 和 Origin 作为关联数据；更名前保存的 `tianqu:channel-credential:v2` 密文仍可按同一版本解密。
- 读取凭证时根据数据库中的 `aad_version` 选择对应绑定；无法解开、Origin 不一致或主密钥不可用时返回凭证不可用，不退回明文。主密钥更换后旧密文不再可读，需要在管理 API 重新创建或轮换凭证。

### 5.4 后续数据面调度与运行状态（尚未实现）

以下能力属于后续数据面设计，当前没有运行时状态表、轮询器或调用流水：

- Channel 内启用 Key 使用普通轮询；确有权重的需求出现后再独立增加凭证权重，不得把 Key 数量隐式变成路由权重。
- 为 Channel、Credential 设置有界并发上限，使用 `Semaphore` 等机制实施背压；禁用 Key 不再进入新请求，正在执行的流按取消和停机策略处理。
- 每次真实调用通过 `ChannelCredentialResolver` 按引用读取并解密，复核 Channel、Origin 和当前状态；未实现前不得声称有凭证级调度。

| 状态 | 含义 | 存储边界 |
|---|---|---|
| `enabled/disabled` | 管理员明确启禁用 | PostgreSQL 权威状态 |
| `cooldown` | 超时、连接异常或限流后的短暂冷却 | 可重建的运行时状态 |
| `quarantined` | 凭证疑似失效，等待检查或轮换 | 运行状态；是否持久化由故障策略决定 |
| `unknown` | 请求发出后结果不确定 | 调用流水状态，不是 Key 状态 |

后续数据面故障处理原则：

- `401`：暂停该 Key 并告警，等待验证或轮换。
- `403`：可能是模型或套餐权限问题，不直接推断整个 Key 失效。
- `429`：按有上限的冷却处理，不通过轮换 Key 规避上游限流。
- `400`：优先检查请求、参数和模型映射，不惩罚 Key。
- 上游用量不可得时标记 `missing`，不能按零 Token 记账。

进程内轮询、并发计数、冷却和熔断只具备单实例语义。多实例部署若要求全局限制，需要后续引入 Redis 等短时协调状态；Redis 不作为凭证、授权、审计或用量的权威副本。以上冷却、隔离和运行状态目前均未实现。

## 6. Anthropic Messages 优先的数据面

> 本节是最初的数据面设计。最小闭环现已实现，当前公开字段、认证、配额和故障语义以 [Messages 数据面契约](messages.md) 为准；多 Key 调度和自动降级仍未实施。

### 6.1 首期公开协议

后续首期计划新增（当前不存在）：

```http
POST /v1/messages
```

请求采用 Anthropic Messages 风格，优先支持：

- `model`：网关逻辑模型名，不是上游模型名；
- `messages`：文本消息序列；
- `system`：可选系统提示；
- `max_tokens`：输出 Token 上限，并受有效治理上限约束；
- `stream`：非流式或 SSE 流式响应。

`x-api-key` 可作为 Anthropic SDK 兼容的网关凭证承载 Header，`anthropic-version` 按公开契约校验；这不等于数据面 Token 格式已经确定。数据面密钥的生成、存储哈希、过期、撤销和主体绑定仍需单独确认。客户端凭证绝不透传给上游。

工具调用和用户 base64 图片输入已按 `docs/messages.md` 的白名单实现；URL 图片、assistant/tool_result 图片、Extended Thinking、Batch、Files 和其他 Anthropic 能力不因路径兼容而自动支持。未承诺字段必须明确拒绝或列入后续白名单，不能静默丢弃后继续调用。

`/v1/chat/completions` 不是首期入口；是否后续增加 OpenAI 风格入站协议由独立需求决定。

### 6.2 请求与响应映射

```text
Anthropic Messages 入站 DTO
→ ChatCommand（Application 内部类型）
→ RouteSelection（领域解析）+ 后续 Application 调用上下文
→ Anthropic 上游请求 DTO
```

- 入站 `model` 用于逻辑模型解析。
- 出站适配器写入 `ChannelModel.upstream_model`，调用方不能覆盖。
- 对外响应中的 `model` 保持逻辑模型名，上游模型名不暴露给普通调用方。
- 上游认证使用所选 ChannelCredential，固定注入 `x-api-key` 和受控 `anthropic-version`。
- 请求路径由 Anthropic 协议适配器根据已登记 Base URL 固定构造，不接受前端或数据面传入 URL、方法和路径。
- 非流式响应校验上游消息结构、内容块、停止原因和 usage 后再转换为公开 DTO。
- 错误响应使用 Anthropic 风格协议错误，由入站适配器映射 Application 错误，不复用管理 API 的 JSON 错误信封，也不透传上游完整错误链。

### 6.3 完整调用链

```text
POST /v1/messages
→ Inbound DTO 解析、请求大小和结构校验
→ 数据面身份认证，得到可信 Principal
→ 查找启用的 ModelAsset
→ 校验 Principal 是否拥有该模型的 messages/chat 权限
→ 用户/应用配额与并发检查
→ 参数规范化、能力和上下文限制校验
→ 从不可变快照选择 RouteCandidate
→ 得到唯一 ChannelModel、upstream_model 和所选 Channel 在快照中对应 Provider 的协议/Base URL
→ Channel 内选择 Credential
→ ChannelCredentialResolver 解密并复核绑定关系
→ Anthropic ProviderClient 构造固定 Messages operation
→ 连接时 DNS/IP 复核，禁代理、禁未审核重定向，注入上游凭证
→ 非流式响应或 Anthropic SSE 流式转发
→ 持久化用量、结束/中断/unknown 状态和审计
```

Application 统一编排“授权 → 配额 → 路由 → 调用”，不能把这些决策散落在 Handler、通用中间件和 Outbound Adapter 中。

### 6.4 SSE 流式语义

- 按 Anthropic Messages 语义处理 `message_start`、内容块开始/增量/结束、`message_delta`、`message_stop` 等事件。
- 即使入站和上游都是 Anthropic 风格，也要解析、校验并重新编码受支持事件，不做无边界原始字节透传。
- 普通流式响应不得先缓存完整 Body；事件解析、队列和缓冲必须有上限。
- 复用组合根创建的共享 Client，分别设置连接、首字节、空闲和总超时。
- 记录 TTFT、完整流耗时、客户端取消、上游取消和异常中断。
- 客户端断连应取消不再需要的上游流。
- 已开始向下游输出后，不得切换 Channel 或 Key 拼接结果。
- 已开始响应后不能再改 HTTP 状态或改发普通 JSON 错误；只能按 Anthropic SSE 契约发送受控错误事件或终止流。
- 流中断时保留已确认用量，缺失用量标记为 `missing`，不能补零。

### 6.5 重试与降级

第一版采用保守策略：

- 只有明确尚未向上游发送任何字节时，才允许因本地构造、凭证解析或连接前失败选择其他候选。
- 请求一旦发出，超时、连接中断或 `5xx` 默认不自动重放，调用流水记录 `unknown` 或相应中断状态。
- 已开始下游输出后禁止任何自动降级拼接。
- 对明确响应的 `401/403/429` 是否允许换 Key 或换 Channel，后续按上游执行和计费语义单独评审，不在首期默认开启。
- 调用方手动重试是新的请求，不能被描述成原请求安全重放。

### 6.6 OpenAI Compatible 上游转换（已实现，原设计约束）

`openai_compatible` 资产协议同时支持模型发现和 `/v1/messages` 聊天上游转换（后者在出站适配器 `openai_messages.rs` 中实现，并通过协议分发器与 Anthropic Messages 上游共用应用用例）。当前精确字段映射、usage、stop_reason 与流式边界以 [Messages 数据面契约](messages.md) 第 5 节为准。以下转换要求已落地：

- Anthropic Messages 参数到 OpenAI Chat Completions 参数的闭集映射；
- OpenAI 流式 chunk 到 Anthropic 内容块和消息事件的转换；
- `stop_reason`、usage、工具调用等语义差异处理；
- 不完整流、缺失 usage、未知字段和协议错误测试。

该转换属于独立 Outbound Adapter/协议防腐层，不能在 Handler 中拼接，也不能把上游原始 OpenAI SSE 直接返回给 Anthropic 客户端。

## 7. 用户共享、授权与调用流水

> 本节是最初的用户共享设计。双认证、逐次组模型授权、累计余额和调用流水已实现，当前语义以 [Messages 数据面契约](messages.md) 为准。

### 7.1 共享方式

```text
网关用户/应用
→ 获得网关自己的数据面身份
→ 获得一个或多个 ModelAsset 的调用授权
→ 由网关统一使用 ChannelCredential
```

禁止采用“给用户分配或展示上游 Key”的共享方式。授权默认拒绝，发现或模型列表的可见性过滤不能代替每次 `/v1/messages` 调用授权。

该模型可以实现：

- 用户只能看到被授权的逻辑模型；
- 用户无法读取实际上游账号、Base URL、模型 ID 和 Key；
- 可按用户、应用和分组统计调用量；
- 可单独撤销某个用户而不影响其他共享者；
- 上游 Key 轮换不影响下游调用方；
- 可追踪具体用户经由哪个 Channel、ChannelModel 和 Credential 发起调用。

### 7.2 数据面身份（已确定并实现）

当前管理后台 OIDC 会话不能直接视为数据面长期凭证。实施前需要确定：

- 使用网关 API Key、OIDC/OAuth Access Token，或两者并存；
- 凭证与用户、应用、分组和租户的绑定方式；
- 哈希存储、过期、撤销、轮换及紧急撤权语义；
- 模型授权的主体、动作和默认拒绝策略。

不得信任调用方自报的 `x-user`、分组或租户 Header。

### 7.3 调用流水（最小闭环已实现）

建议至少保存：

```text
request_id、principal_id、client_id
logical_model_id、route_id、snapshot_revision
channel_id、channel_model_id、credential_id
执行状态、尝试次数、错误分类
输入/输出 Token、usage 来源、TTFT、完整流耗时
创建时间、首字节时间、结束时间
```

要求：

- 开始上游调用前建立受控执行记录，结束后异步或同步完成状态更新，但不持有数据库事务跨越整个上游流。
- 进程崩溃或上游中断造成结果不确定时保留 `unknown/incomplete`，不能把未结束记录当成成功。
- 调用流水是审计和后续计费的事实基础，普通日志或 OTel 指标不能替代它。
- Credential ID 可以进入受控流水，但不能作为通用 Metrics 标签。
- Prompt、模型回复、工具参数、Authorization、API Key 和完整上游响应默认不记录。
- 成本字段和金额单位在业务口径明确前不设计为可结算结果。

## 8. 存储与领域 invariant

### 8.1 已实现的表

| 表 | 当前实现 |
|---|---|
| `assets` | 资产标识、类型（含 `channel`）、名称、启用/禁用状态与时间戳 |
| `provider_assets` | Provider 显示名称、唯一协议、唯一 Base URL |
| `provider_models/provider_catalog` | 供应商模型稳定身份、通用能力和顺序 |
| `channel_assets` | Provider 引用、账号/套餐标签；不保存协议或 Base URL |
| `channel_models` | 渠道、ProviderModel、稳定 `channel_model_id`、实际 `upstream_model`、禁用状态和顺序；渠道内 `provider_model_id` 与 `upstream_model` 均唯一 |
| `route_candidates` | 引用 `channel_asset_id + channel_model_id`、顺序和权重；`channel_model_id` 允许为空以读取旧数据，新保存要求非空 |
| `channel_credentials` | 渠道下多条加密凭证；`(channel_asset_id, label)` 唯一，含 `aad_version` |
| `asset_change_state` | 单行快照修订号，仅用于本实例刷新/对账状态，不是资产版本 |

`channel_credentials` 当前字段：

```text
id、channel_asset_id、label、origin、nonce、ciphertext、aad_version
disabled_at、created_at、updated_at、updated_by
```

所有 UUID 主键沿用 PostgreSQL 18 `DEFAULT uuidv7()`，应用 INSERT 省略 ID。`aad_version=1` 和 `aad_version=2` 的绑定差异见 5.3；凭证 ID 不参与当前 AEAD 关联数据。调用流水表、用量事实表尚未创建，属于后续数据面工作。

### 8.2 已实现的领域规则

- ChannelModel 必须属于所选渠道，其 `provider_model_id` 必须属于渠道对应的 Provider。
- RouteCandidate 不允许跨渠道错配 ChannelModel；路由保存要求 Model、渠道、Provider 和 ChannelModel 均启用且同租户。
- 同一路由禁止重复渠道；同一 Provider 的多个不同渠道可以作为不同候选。
- 渠道可修改 `provider_id`。切换 Provider 时允许保留 `channel_model_id` 并显式重绑新 Provider 的 `provider_model_id`；未切换 Provider 时该绑定不可修改。两种情况下都可修改渠道模型的 `upstream_model`、禁用状态和排序，且最终引用必须属于所选 Provider 当前目录。
- 删除被任意 ChannelModel 引用的 ProviderModel 以 `provider_model_in_use` 拒绝整个更新；删除或禁用被已启用路由引用的 ChannelModel 以 `channel_model_in_use` 拒绝整个保存。
- `route_candidates.channel_model_id` 外键使用 `ON DELETE SET NULL`。ChannelModel 未被已启用路由引用时允许删除；若仅被已禁用路由引用，删除后路由保留 `channel_asset_id` 且其 `channel_model_id` 变为 NULL，该候选不可用于转发，重新编辑/启用路由前必须重新绑定。
- Provider 禁用使其所有渠道候选不可用；渠道禁用只影响该渠道；渠道模型禁用只排除该型号候选，不重整剩余权重。
- Provider Origin 变化时检查其全部 Channel，任一启用凭证都会使保存返回 `channel_credential_required`；Channel 切换 Provider 且目标 Origin 不同时检查该 Channel 的启用凭证。旧凭证不得静默复用，需禁用相应启用凭证并新建凭证。
- 快照必须完整校验后原子替换，悬空引用不能形成部分可用执行目标；旧候选未绑定 `channel_model_id` 时被排除而非整份失败。
- 模型发现没有启用凭证时返回 `credential_unavailable`；Messages 在选定渠道后同样失败关闭，多凭证选择策略仍属后续调度要求。
- 密钥明文、密文和主密钥不进入公开 DTO、日志、审计详情和 Trace。

## 9. 管理 API 与页面

### 9.1 已实现的管理 API

```text
GET/POST /api/admin/v1/providers
GET/PUT  /api/admin/v1/providers/{id}
POST     /api/admin/v1/providers/{id}/disable

GET/POST /api/admin/v1/channels
GET/PUT  /api/admin/v1/channels/{id}
POST     /api/admin/v1/channels/{id}/disable
POST     /api/admin/v1/channels/{id}/model-discovery

GET/POST /api/admin/v1/channels/{id}/credentials
POST     /api/admin/v1/channels/{id}/credentials/{credential_id}/rotate
POST     /api/admin/v1/channels/{id}/credentials/{credential_id}/disable
```

- Provider API 维护显示名称、唯一协议、唯一 Base URL 和模型目录，不接受 API Key 或凭证状态。
- 渠道 API 维护 `provider_id`、账号/套餐标签和 ChannelModel 映射，不接受协议或 Base URL；路由候选保存 `channel_id + channel_model_id`，并要求引用对象启用且一致。
- 渠道更新可以修改 `provider_id`；切换时允许保留 `channel_model_id` 并重绑目标 Provider 的 `provider_model_id`，未切换时已有绑定不可修改。`upstream_model`、禁用状态和排序可按规则修改。
- 凭证列表只返回 `id`、`channel_id`、`label`、`disabled_at`、`origin`、`created_at`、`updated_at`，不回显秘密；创建和轮换的 `api_key` 只写，禁用接口无请求体且重复调用幂等。当前没有重新启用凭证接口。
- 模型发现入口仍是渠道维度，但连接读取该 Channel 当前 Provider 的唯一协议/Base URL，凭证仍来自该 Channel；请求不接受任意 URL、Key、Header、方法或路径。ChannelModel 必须绑定 Provider 当前目录中的 `provider_model_id`；管理后台对元数据完整的新发现项生成目录身份，并在 Channel 保存时通过 `provider_model_additions` 与渠道模型同事务追加到 Provider。元数据不足时可由管理员在发现弹窗中补填，未补齐或校验未通过的项不会加入，不编造模型限额。
- 旧 `/api/admin/v1/providers/{id}/model-discovery` 已移除，Provider/Channel 拆分是已发生的管理 API 破坏性变更；不存在旧 Provider 写接口与新渠道写接口并存的双写实现。

管理写操作和模型发现仍仅 `platform_admin`，资产读操作和凭证列表允许任一管理角色；进入执行后的成功/失败结果写入 `channel.model_discovery` 审计，渠道不存在、已禁用、限流或初始存储读取失败会在执行审计前直接返回。管理后台 `/admin/assets` 提供渠道标签页、渠道表单/详情、渠道模型编辑、凭证卡片和路由级联；凭证卡片只显示标签、状态、绑定 Origin 与更新时间，API Key 只写，写按钮按角色展示且服务端授权仍为最终边界。

所有 DTO 继续保持 `deny_unknown_fields`，由后端契约重新生成 OpenAPI 和 TypeScript 类型，不手改生成文件。

## 10. 事务、快照与存量迁移

### 10.1 保存和刷新

- Provider/渠道定义、ChannelModel、生命周期变更与资产审计同事务提交。
- 凭证创建、轮换和禁用已与对应审计及快照修订号递增保持一致；凭证操作先校验标签/密钥，再在锁内复核 Channel 及其当前 Provider 连接和 Origin 未发生不兼容变化。
- 提交后只发送不携带秘密的有界刷新通知。
- 快照加载继续在同一 PostgreSQL MVCC 视图中读取完整数据，完整校验后原子替换。
- 数据库暂时不可用时可保留未陈旧快照，但模型发现需要从数据库读取当前 Channel、Provider 和凭证，因此会失败关闭，不复用快照或日志中的秘密。Messages 无法安全取得并复核凭证时也不得调用上游。
- 多实例仅依靠周期校准收敛时，不得宣称已实现企业级即时撤权。

### 10.2 存量迁移（已实现）

`20261217000007_channels.sql` 已对每个现有 Provider 执行以下转换：

1. Provider 保留名称、显示名和模型目录，删除 `protocol` 与 `base_url` 列。
2. 创建一个与 Provider 同名的默认渠道，写入原协议、Base URL 和空账号/套餐标签。
3. 原 ProviderModel 复制为对应 ChannelModel，沿用实际上游模型名，并建立稳定 `channel_model_id`。
4. 原 RouteCandidate 改指向默认渠道和对应渠道模型；旧的未绑定候选保持为空，后续保存时必须补齐。
5. `provider_credentials` 的密文、nonce、Origin 原样复制为该渠道下 `label='default'`、`aad_version=1` 的凭证，随后删除旧表；既有密文继续使用旧 Provider 名（默认渠道同名）与 Origin 绑定解密。
6. 保留旧审计作为历史事实，新操作使用渠道和渠道凭证审计事件。

迁移不执行离线解密重绑，不要求管理员在升级后逐条重填旧凭证；`aad_version=1` 记录通过旧绑定读取，之后新建或轮换的凭证写入 `aad_version=2`。若旧密文因主密钥更换、Origin 不一致或数据损坏无法解密，读取时返回凭证不可用，不回退到明文。

`00007` 在该历史步骤中不保留旧 Provider 连接列，并移除了旧模型发现路径；它不曾支持当前 `00009` 的 Provider 单连接结构。当前连接归属和换绑规则由下述后续迁移定义，不存在两套同时生效的写入路径。

### 10.3 Provider 单连接归位（`20261217000009_provider_connections.sql`）

`00009` 在保留 `00007` 历史结果的前提下执行当前结构迁移：

1. 锁定相关资产表，先检查每个 Provider 是否至少有一个 Channel，以及同一 Provider 下所有 Channel 的 `(protocol, base_url)` 是否完全一致。
2. 为 `provider_assets` 增加非空 `protocol` / `base_url` 和闭集校验，从唯一确定的 Channel 连接回填，然后删除 `channel_assets` 的对应列。
3. 将 `channel_models(channel_asset_id, provider_asset_id)` 对 `channel_assets` 的复合外键替换为 `channel_asset_id` 单列 `ON DELETE CASCADE` 外键，使同一事务可以先切换 Channel Provider、再更新保留的 ChannelModel。`(provider_asset_id, provider_model_id)` 对 `provider_models` 的外键继续保留，应用层仍校验最终 Channel/Provider/ProviderModel 一致性和同 Provider 不可换绑规则。
4. `channel_credentials` 的 Origin、nonce、ciphertext、`aad_version` 和启禁用状态均不变，不做离线解密或重加密。

若同一 Provider 存在多种 `(protocol, base_url)`，或 Provider 没有任何 Channel 可供确定连接，迁移会显式报错并整体失败；不会任意选择一个渠道，也不会发明默认协议或地址。升级前必须先拆分/对齐冲突渠道，或为无渠道 Provider 建立能唯一确定连接的受审核配置，再重新执行迁移。

## 11. 代码落位

### 11.1 第一阶段已实现的落位

```text
domain::asset / domain::snapshot
  Provider、Channel、ChannelModel、RouteCandidate 定义与引用不变量
  完整快照和唯一 RouteSelection 领域路由目标

application::asset
  资产/凭证直接保存与禁用、渠道模型发现、快照刷新和消费方 Port

adapter::inbound::http::control::assets
  模型、Provider、渠道、路由、渠道凭证和模型发现的 DTO/Handler

adapter::outbound::credential
  MasterKeyCipher（v2 渠道绑定，兼容 v1 legacy 绑定）与 DatabaseCredentialResolver

adapter::outbound::provider / model_discovery
  共享 Client 的固定协议模型发现与有界响应

adapter::outbound::postgres
  资产、渠道模型、渠道凭证、发现审计、事务与迁移持久化

main.rs / app.rs
  共享 Client、连接池和应用服务组装
```

### 11.2 数据面最小闭环落位（已实现）

```text
adapter::inbound::http::llm
  Anthropic Messages DTO、认证上下文、HTTP/SSE 和错误协议映射

application::llm
  Messages 用例、授权/配额/路由顺序、重试边界、调用结果和用量编排
  RouteResolver、ModelAuthorizer、ChannelCredentialResolver、ProviderClient、UsageStore 等消费方 Port

domain::asset / domain::snapshot
  复用已实现的 Provider/Channel/ChannelModel/RouteCandidate invariant 与快照目标

adapter::outbound::provider
  Anthropic Messages 上游适配器、协议分发器（dispatch.rs）与
  OpenAI Compatible → Anthropic Messages 独立转换适配器（openai_messages.rs）
  请求/响应防腐、SSE 解码、超时与取消

adapter::outbound::postgres（扩展）
  后续 Messages 用量流水与执行记录持久化

main.rs / app.rs
  共享 Client、连接池、应用服务和有界运行资源的组合注入
```

不创建平行 `handlers + services + repositories`，不让 Domain 依赖 Axum、SQLx、reqwest 或具体 Provider SDK，也不把 `AppState` 扩展为任意服务定位器；新增数据面代码必须沿用上述边界，不能把当前控制面资产直接当成已完成调用链。

## 12. 安全与可观测要求

- 上游 Base URL、固定 operation、协议和 Credential 只能来自已登记启用资产。
- Provider 保存、Channel 选择或切换 Provider、全量快照校准和模型发现都执行相应 Provider 目标校验；模型发现客户端禁用代理和未审核重定向，Messages 客户端采用同等级连接时防护。
- 模型发现及后续数据面上游请求只注入明确允许的 Header，不透传下游 Authorization、Cookie、内部 Header 或敏感 Trace 属性。
- 对外错误不暴露 SQL、凭证、内部 URL、上游响应头或完整错误链。
- 普通日志不记录 Prompt、响应正文、URL Query、API Key、Authorization 或完整上游响应。
- 后续数据面指标必须使用受控低基数字段，用户、凭证、请求和 Channel ID 不作为通用 Metrics 标签。
- 后续数据面 Trace 可表达 `llm.messages → authz → quota → route.select → provider.request → stream_complete`，但不携带秘密或消息内容；当前没有该链路或导出。
- 启用共享席位 Key 前需确认上游 Coding Plan/Token Plan 条款允许多用户共享；未来的池化用于容量和可用性管理，不用于绕过席位、配额或限流约束。

## 13. 测试与验收

### 13.1 第一阶段已覆盖

- Domain 与快照：Provider/Channel/ChannelModel 所有权和复合引用、重复渠道、零权重、禁用过滤、悬空引用、旧未绑定候选排除，以及选中渠道、渠道模型和实际 `upstream_model` 的准确性。
- 迁移与引用：`20261217000007_channels.sql` 已在真实 PostgreSQL 18 实例上验证存量 Provider 升级：Provider 变为同名默认渠道、目录变为 ChannelModel、路由重绑到新的 `channel_model_id`、旧密文复制为 `label='default'` 且 `aad_version=1`；同时验证删除 ChannelModel 后 `route_candidates.channel_model_id` 置为 NULL。
- Application 与 API：渠道模型发现仅 `platform_admin`、发现不写资产、无 URL/Key 覆盖、渠道凭证创建/轮换/禁用的只写语义、渠道内标签唯一、Provider Origin 变更和 Channel 换 Provider 的 Origin 约束、`channel_credential_required` / `channel_model_in_use` / `provider_model_in_use` 错误和删除保护。
- 持久化：`channels.sql` 历史存量迁移、Provider 单连接读写、渠道切换时保留 `channel_model_id` 的重绑、Provider 下全部 Channel 的启用凭证检查、凭证状态事务、审计以及快照修订号一致性。`00009` 的冲突与无渠道失败路径也必须在真实 PostgreSQL 18 升级验收中显式验证，不能以 ignored 测试代替。
- 模型发现适配器：OpenAI/Anthropic 固定 operation、鉴权 Header、有界分页与响应、禁用代理和重定向、目标校验、无秘密泄漏。
- v2 AEAD 渠道/标签/Origin 绑定，以及 legacy `aad_version=1` 旧 Provider 名/Origin 绑定和默认渠道兼容读取。
- OpenAPI 与 TypeScript 生成契约、相应后端测试以及管理前端的渠道、渠道模型、凭证和路由级联组件测试已同步。

### 13.2 后续数据面待补测试

- Anthropic Messages 入站与上游契约：`/v1/messages` 的 `model` 映射、`max_tokens` 上限、非流式消息与 usage 转换，以及 `message_start`、内容块、`message_delta`、`message_stop` 等 SSE 事件、分片 JSON、损坏事件、背压、空闲超时和取消。
- 数据面身份认证、逐次模型授权、配额、路由 → 凭证选择、并发上限、多 Key 轮询、冷却、隔离、客户端取消与上游中断。
- 请求发出后的超时产生 `unknown` 且不自动重放、已开始输出后不切换候选、用量缺失标记和不写零 Token。
- 调用流水、TTFT/完整流耗时、未知结果对账，以及数据库或凭证解析失败不会退化为未认证或明文调用。

实现代码后按仓库要求运行：

```bash
make api-generate
make verify-all
```

真实 PostgreSQL 迁移与并发测试按仓库要求使用独立 PostgreSQL 18 测试实例显式运行，不以默认 ignored 测试冒充通过。

## 14. 分阶段实施

### 阶段一：控制面拆分（已完成）

> 本阶段以下条目记录 `00007` 完成时的历史行为，尤其是当时的 Provider/Channel 不可变规则。当前 Provider 单连接、可切换 Provider 与条件换绑规则见第 4、8、10 节。

- 增加渠道资产、ChannelModel 和多渠道凭证，领域、PostgreSQL、管理 API、OpenAPI/TypeScript 生成契约均已落地。
- 完成 `20261217000007_channels.sql` 存量迁移：默认渠道、模型与路由迁移、旧凭证密文原样迁移并标记 `aad_version=1`，不进行离线解密重绑。
- 路由候选改绑渠道和渠道模型，新增 `provider_model_in_use` / `channel_model_in_use` 删除保护并移除旧 Provider 发现路径，新增 `channel.model_discovery` 与 `channel.credential.*` 审计。
- 渠道 `provider_id` 与已有渠道模型的 `provider_model_id` 已实现不可变校验；删除仅被禁用路由引用的 ChannelModel 时由 `ON DELETE SET NULL` 将路由候选绑定置空，重新编辑前必须重新绑定。
- 快照校验和领域路由目标覆盖渠道/Provider/渠道模型禁用与引用一致性；迁移 7 已在真实 PostgreSQL 18 实例上验证上述存量升级与 `ON DELETE SET NULL` 行为，领域/API/PostgreSQL 测试已覆盖。
- 管理后台已适配渠道、渠道模型、凭证和路由级联页面；此阶段仍不开放 Messages 转发。

### 阶段一后续：Provider 单连接与渠道换绑（已实现）

- `20261217000009_provider_connections.sql` 将唯一确定的协议/Base URL 归位到 Provider；冲突或无渠道时显式失败，凭证密文不变。
- Provider 当前定义包含唯一协议、Base URL 和模型目录；Channel 不再保存连接字段，只保留 Provider 引用、账号/套餐和 ChannelModel。
- Channel 可以切换 Provider 并保留 `channel_model_id` 重绑目标 `provider_model_id`；同 Provider 内已有绑定仍不可变。Provider Origin 更新检查全部子 Channel，Channel 切换检查目标 Origin 与自身启用凭证。
- 模型发现仍以 Channel 为入口，但使用其当前 Provider 连接，并在发现前后复核 Channel 与 Provider。

### 阶段二：Anthropic Messages 最小闭环（已实现）

- 已明确 OIDC UserInfo 与受控自助 API Key 双认证、用户组模型授权和按模型定价币种（CNY/USD）扣减的货币余额契约。
- 已实现 Anthropic 入站 → Anthropic 兼容上游的文本 Messages 非流式和 SSE 流式转发。
- 后续已补齐 Anthropic 入站 → OpenAI Compatible 上游（Chat Completions）的文本/图片/工具 Messages 非流式与 SSE 转换，契约见 [Messages 数据面契约](messages.md) 第 5.3 节。
- 已实现固定协议映射、目标校验、超时、取消和调用流水。
- 请求已发送后的自动重试和跨渠道降级默认不启用。

### 阶段三：多 Key 调度和用户治理（部分实现）

- 在已有多凭证控制面上实现调用期轮询、并发上限、运行冷却、认证失败隔离和告警。
- 用户级 CNY/USD 余额、用量查询、API Key 撤销和用户禁用已实现；应用级配额、多 Key 调度和跨实例紧急撤权协调尚未实现。

### 阶段四：生产增强（尚未实施）

- 多实例调度、分布式短时状态和撤权收敛验证。
- OpenAI Compatible 上游到 Anthropic Messages 的独立转换。
- 更精细的容量、套餐和健康度策略。
- KMS/Vault、可靠事件分发和完整 OTel。

## 15. 后续实施前需要确认的决策

1. 后续运行池是否沿用“一个账号/套餐一个渠道”的划分约定；第一阶段资产模型支持该约定，但不强制账号归属。
2. 数据面凭证已确定采用网关 API Key 与 OIDC Access Token 并存，具体校验和自助开关见 [Messages 数据面契约](messages.md)。
3. 首期字段白名单、`anthropic-version=2023-06-01` 和文本 SSE 范围已实现，扩展字段需独立评审。
4. 上游 Coding Plan/Token Plan 是否允许多用户共享席位 Key，以及是否存在必须分别配置的单 Key 限额。
5. 数据面遇到 401/403/429 时是否允许切换凭证或渠道，以及冷却上限和多实例一致性要求；未评审前不默认开启。
