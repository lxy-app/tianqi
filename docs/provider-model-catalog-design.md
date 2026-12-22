# 模型供应商目录与左侧导航设计

> 文档状态：设计记录；Provider/Channel 职责由 [渠道、凭证池与模型映射设计](channel-model-routing-design.md) 同步修订，Messages 现状另见 [Messages 数据面契约](messages.md)
> 日期：2026-12-12
> 更新：2026-12-17，Provider 保存唯一协议、固定 Base URL 和模型目录；Channel 保存 Provider 引用、账号/套餐、渠道模型与多凭证，旧 Provider 模型发现路径已移除
> 范围：模型供应商登记/编辑、按协议发现上游模型、上游模型目录配置、路由绑定、左侧导航分组
> 基线：[资产与快照契约](assets.md)、[渠道、凭证池与模型映射设计](channel-model-routing-design.md)、[架构与 AI 编码规范](architecture.md)

**当前实现说明**：Provider 保存唯一 `protocol`、固定 `base_url` 和供应商模型目录是当前契约；Channel 不再保存这两个连接字段，只保存 Provider 引用、账号/套餐和 ChannelModel，并独立管理多凭证。本文保留早期 Provider 单 Key、Provider 内直接发现和路由候选直接绑定 ProviderModel 的设计记录；这些内容仍属历史，不代表现行代码。当前实现请以[资产与快照契约](assets.md)、[渠道、凭证池与模型映射设计](channel-model-routing-design.md)和[架构与 AI 编码规范](architecture.md)为准。

## 1. 结论

1. 当前 Provider 维护显示名称、唯一协议、固定 Base URL 和供应商模型目录；同一 Provider 的所有 Channel 共享该连接。Channel 只维护 Provider 引用、账号/套餐标签和渠道模型，渠道凭证独立管理。
2. 上游模型目录属于 Provider 当前定义，不是逻辑模型资产；渠道模型引用 Provider 模型并保存实际上游模型名。发现结果不自动创建 `ModelAsset`、渠道模型或路由，仍需管理员显式保存并生效。
3. 路由候选绑定渠道与渠道模型，不再直接绑定 Provider 的上游模型；没有绑定 `channel_model_id` 的旧候选可读取但不能用于转发。
4. 发现请求不接受浏览器传入的 Base URL、API Key、任意 Header 或路径。它只读取服务端已保存且启用的 Channel、该 Channel 当前 Provider 的协议/Base URL 和渠道凭证，由协议适配器使用固定 operation 发起，并执行目标校验、超时、响应大小和分页上限。
5. 左侧导航按“运行观测 / 模型接入 / MCP 接入 / 系统管理”分组，桌面折叠宽度为 64px；移动端 Drawer 保持 224px。侧边导航布局沿用现有页面结构，渠道管理位于 `/admin/assets` 的渠道标签页。

## 2. 现状与设计约束

### 2.1 当前代码事实

- Provider 当前定义包含显示名称、唯一 `protocol`、固定 `base_url` 和上游模型目录，不包含 API Key 或凭证状态。[asset.rs](../crates/tianqi-gateway/src/domain/asset.rs) 与 [DTO](../crates/tianqi-gateway/src/adapter/inbound/http/control/assets/dto.rs)。
- 渠道资产只包含 `provider_id`、账号/套餐标签和有序渠道模型；渠道模型保存稳定的 `channel_model_id`、`provider_model_id`、实际 `upstream_model`、禁用状态和位置。一个渠道可以有多个加密凭证，标签在渠道内唯一。
- 已保存渠道可以切换 Provider；切换时允许保留 `channel_model_id` 并显式重绑目标 Provider 当前目录中的 `provider_model_id`，未切换 Provider 时该绑定不可修改。
- 路由候选引用渠道和该渠道当前目录中的 `channel_model_id`，保存时要求相关资产启用、同租户且引用一致。
- 每个资产只有一份当前定义，创建、编辑直接保存生效，禁用为生命周期操作；不存在资产版本、版本差异、草稿、发布、审核或全局 release。
- 新凭证以只写 `api_key` 提交，由全局主密钥加密后按渠道保存；新凭证使用 v2 AEAD 绑定渠道名、标签和 Origin，旧 `provider_credentials` 迁移为 `label='default'`、`aad_version=1`。发现和 Messages 调用时解密并复核渠道与 Origin，SSRF 防护已实现；KMS/Vault 托管密钥尚未实现。[README.md](../README.md)
- Provider Origin 更新会检查其全部 Channel 的启用凭证；Channel 切换 Provider 时比较原/目标 Provider Origin，若不同则要求先禁用该 Channel 的全部启用凭证。旧 Origin 凭证不得静默复用。
- 当前协议闭集只有 `openai_compatible` 与 `anthropic_messages`；Gemini 协议尚未落地，不能因为参考图提到就默认为已支持。
- 管理面写操作、凭证写操作和模型发现仅 `platform_admin`；左侧菜单按运行观测、模型接入、MCP 接入、系统管理分组，桌面折叠 64px。[AdminLayout.tsx](../web/src/app/layouts/AdminLayout.tsx)

### 2.2 不可破坏的边界

- 上传目标、凭证和请求方法必须来自受控资产，不能由调用方任意覆盖。
- 发现失败不能返回空数组冒充成功；超时、401/403、协议不兼容和响应损坏必须区分。
- 发现结果不自动写资产；管理后台渠道表单把结果合并到本地渠道模型，由管理员显式保存并生效。
- 不记录 API Key、Authorization、完整上游响应或带查询参数的 URL。
- 前端校验不能替代 Domain/Application 校验；未实现能力不得展示为可用成功路径。

## 3. 核心产品决策

### 3.1 逻辑模型与上游模型分离

| 概念 | 所属 | 回答的问题 | 示例 |
|---|---|---|---|
| 逻辑模型 `ModelAsset` | 全局模型资产 | 网关对外提供什么稳定模型名，治理上限是什么 | `k3.1-pro`，上下文上限 1,048,576 |
| 上游模型 `ProviderModel` | Provider 当前定义的模型目录 | 供应商层面的模型身份与通用能力 | `provider_model_id`、`k3.1-pro` |
| 渠道模型 `ChannelModel` | 渠道当前定义 | 该渠道实际调用哪个供应商模型、发送哪个上游 ID | `channel_model_id → provider_model_id`，实际值 `k3.1-pro-highspeed` |
| 路由候选 `RouteCandidate` | 路由资产 | 某个逻辑模型可以选择哪个渠道的哪个渠道模型 | `k3.1-pro → acme-channel/channel-model`，权重 100 |

因此：

- 同一逻辑模型可以绑定多个渠道上的不同渠道模型。
- 渠道模型显示名只是目录内的别名，实际上游 ID 由渠道模型保存，不改变对外模型名。
- 供应商目录不自动生成 `ModelAsset`，避免发现列表污染对外模型目录。

### 3.2 参数归属

| 参数 | 归属 | 原因 |
|---|---|---|
| `max_context_tokens` | 逻辑模型 + ProviderModel 各有一份 | 逻辑模型是治理上限，ProviderModel 是实际能力；后续数据面取两者较小值 |
| `max_request_bytes` | 逻辑模型 | 属于网关请求体保护，不随上游模型重复 |
| `max_output_tokens` | ProviderModel | 上游输出能力和协议参数不同 |
| `input_modalities` | ProviderModel | 同时支持文本/图片是供应商模型能力 |
| 推理档位与 API 参数值 | ProviderModel | 各协议和模型的参数值不同，且必须由协议适配器翻译 |
| `protocol` / `base_url` | Provider | 每个 Provider 恰有一个协议和固定 Base URL，其所有 Channel 共享 |
| 渠道凭证 | 渠道（Channel） | 每个渠道可保存多条；写入后不回显，发现和 Messages 当前使用首个启用凭证，尚无数据面轮询 |

后续数据面有效限制按以下规则计算：

```text
上下文上限 = min(逻辑模型.max_context_tokens, ProviderModel.max_context_tokens)
输出上限 = min(ProviderModel.max_output_tokens, 逻辑模型.max_context_tokens)
输入类型 = ProviderModel.input_modalities
```

逻辑模型不保存能力标记。Messages 数据面当前接受文本和用户 base64 图片块，并按 `ProviderModel.input_modalities` 过滤路由候选；图文混合请求要求同一候选同时支持 `text` 与 `image`。URL 图片、assistant/tool_result 图片及其他模态仍未支持，公开边界以 `docs/messages.md` 为准。

### 3.3 发现只返回结果，不直接写入

点击“获取可用模型”后：

1. 只读取当前已启用且已保存的 Channel、其当前已启用 Provider 的协议/Base URL，以及该 Channel 的启用凭证；
2. 返回上游模型列表到弹窗；
3. 用户勾选后只更新调用方本地表单或选择，不自动写入 Provider/渠道资产，也不自动创建 `ModelAsset` 或路由；
4. 管理员通过 Provider 或渠道的保存 API 显式保存并生效。管理后台渠道表单使用该接口，发现结果只在本地合并，保存后才生效。

“更新目录”是早期页面概念，不是后端保存动作，也不是独立写入接口。这样避免一次发现绕过 Provider/渠道定义校验。

### 3.4 安全前置：发现使用 Channel 当前 Provider 的已保存连接

参考图允许在新建表单里直接填 API Key 并发现。天启不允许把任意表单 URL 和未保存的 Key 直接发到上游，因此第一阶段采用以下边界：

- **发现只对已保存且启用的 Channel 可用，并要求其当前 Provider 也已启用且已保存唯一连接**；
- 渠道凭证通过渠道凭证 API 创建并加密入库，保存后才发现按钮/API 可用；
- 管理后台在未保存的新渠道、渠道已禁用或 Provider 选择/连接变更尚未保存时禁用发现；未配置启用凭证时由 API 返回明确错误；
- 标准路径是：保存 Provider 协议/Base URL → 保存 Channel 的 Provider 引用 → 创建渠道凭证 → 发现并配置模型 → 再次保存模型目录。

这比参考图多一次保存，但维持了“上游目标和凭证来自已登记启用资产”的安全语义。若业务坚持新表单内直接发现，需要单独完成安全评审，并明确允许对未保存目标发起受审计的出站请求；本文不默认放宽。

### 3.5 不采用的做法

- 不在浏览器拼接 `/models` 地址或携带 API Key。
- 不把“勾选模型”直接转换成已保存逻辑模型/路由。
- 不允许未加入供应商目录的 `upstream_model` 直接透传。
- 不为 Gemini 协议预留假选项；当前只做两个已存在协议。
- 不把发现列表缓存成新的权威模型目录；已保存的 Channel/Provider 当前定义才是权威。

## 4. 信息架构与页面结构

> 第 4–5 节保留早期页面设计。Provider 协议/Base URL 与模型目录已重新成为当前契约；Provider API Key 输入和 Provider 内直接发现仍是历史设计。当前凭证由 Channel 详情中的凭证卡片管理，发现从已保存 Channel 发起并读取其当前 Provider 连接。

### 4.1 左侧导航

```text
┌──────────────────────────┐
│ [天] 天启 AI 网关         │
│      管理控制面           │
│                          │
│ 运行观测                  │  ← 分组标题，不可点击
│  ◉ 运行概览               │
│                          │
│ 模型接入                  │
│  ◇ 模型                   │
│  ◇ 模型供应商             │
│  ◇ 路由策略               │
│                          │
│ 系统管理                  │
```

### 4.2 页面与路由

| 页面 | 路由 | 说明 |
|---|---|---|
| 模型列表 | `/admin/assets?tab=model` | 现有逻辑模型 |
| 模型供应商列表 | `/admin/assets?tab=provider` | 本期主要改造页 |
| 路由策略列表 | `/admin/assets?tab=route` | 增加上游模型绑定列 |
| Provider 详情 | `/admin/assets/provider/{id}` | 目录、当前定义与禁用操作 |
| Provider 编辑 | 列表/详情内的 960px 弹窗 | 保存后直接生效 |

供应商列表列：

| 列 | 内容 |
|---|---|
| 显示名称 / Provider ID | 主标题为显示名称，副标题为稳定 ID |
| 协议 | OpenAI Compatible / Anthropic Messages |
| Base URL | 单行省略，完整值用 Tooltip；不显示凭证 |
| 上游模型 | 当前定义的目录数量 |
| 状态 | 已启用 / 已禁用 |
| 更新时间 | 现有时间格式 |
| 操作 | 查看详情；有权限时“编辑” |

## 5. 模型供应商编辑页

> 本节图示保留早期 Provider 单 Key 与内置发现交互，不代表当前页面结构。当前 Provider API 接受显示名称、唯一协议、固定 Base URL 和模型目录，但不接受 API Key；凭证属于 Channel，发现使用已保存 Channel 的当前 Provider 连接。

### 5.1 结构

使用 960px 宽弹窗（或同宽右侧 Drawer），单列滚动，底部操作栏吸底。

```text
┌─ 登记模型供应商 / 编辑模型供应商 ───────────────────── × ┐
│                                                             │
│ Provider ID *                                               │
│ [ acme-gateway                                          ]   │
│ 小写字母开头，保存后不可修改；用于唯一标识和派生凭证名。        │
│                                                             │
│ 显示名称                                                     │
│ [ ACME 网关                                             ]   │
│                                                             │
│ API 地址 *                                                   │
│ [ https://gateway.example/v1                            ]   │
│                                                             │
│ API 协议 *                                                   │
│ [ OpenAI Compatible                                  v ]   │
│                                                             │
│ API Key *                                                   │
│ [ •••••••••••••••••••••••••••••••••••••                  ]   │
│ 保存后加密入库，不回显；留空保持现有 Key，填写新值即轮换。     │
│                                                             │
│ ─────────────────────────────────────────────────────────── │
│ 模型目录                              已选 4 个              │
│ [ + 添加模型 ]                         [ 获取可用模型 ]       │
│                                                             │
│ 尚未选择模型。可获取可用模型或手动添加；未加入目录的模型        │
│ 不会被路由使用。                                              │
│                                                             │
│ [取消]                                           [保存并生效]  │
└─────────────────────────────────────────────────────────────┘
```

### 5.2 字段与文案

| 字段 | 必填 | 规则 | 编辑态 |
|---|---|---|---|
| Provider ID | 是 | 复用资产 `name`；当前允许可见 ASCII，建议新值限制 `[a-z][a-z0-9._-]{0,63}`，已有值不追溯 | 不可改 |
| 显示名称 | 否 | 去首尾空格；为空时回退 Provider ID；长度上限与资产名称一致 | 可改 |
| API 地址 | 是 | 继续使用现有 Base URL 安全校验；仅 HTTP(S)，禁止用户信息、Query、Fragment | 可改 |
| API 协议 | 是 | 当前两个闭集；修改协议视为连接变化 | 可改 |
| API Key（早期设计，当前 Provider 不适用） | 否 | 当前由 Channel 凭证 API 独立创建/轮换；Provider Origin 变化时先禁用其全部 Channel 的启用凭证 | 在 Channel 管理 |
| 模型目录 | 否 | 有序；最多 500 个；随 Provider 定义一起保存 | 可增删改 |

当前 Provider 详情不显示凭证状态。Channel API Key 保存后只显示“标签/启禁用状态/绑定 Origin/更新时间”，不显示明文或密文。全局主密钥由 `[credentials].master_key` 或 `[credentials].master_key_file` 提供，KMS/Vault 托管尚未实现。

### 5.3 模型目录行

收起态：

```text
⠿  k3.1-pro                             K3.1 Pro                ↑   ⌄   🗑
   upstream_model                       目录显示名              排序    展开 删除
```

展开态：

```text
上下文窗口 *                    最大输出 token *
[ 1048576                    ]  [ 128K                       ]
```

### 5.4 目录合并与摘要

1. 已加入目录的项显示“已加入”标签；重新勾选不覆盖已有配置。
2. 发现结果中缺少、但当前目录已有的模型放入“本次未发现但已在目录中”区并默认保留，防止分页截断或上游临时故障造成批量删除。
3. 新勾选的模型按 `upstream_model` 去重；用户点击“更新目录”后合并：
   - 新项追加到末尾，参数留空；
   - 已存在项保留原配置；
   - 明确取消勾选的已存在项从表单移除，但弹窗关闭前展示“将移除 1 个模型”的摘要。
4. “更新目录”只关闭弹窗并更新本地表单；主表单仍有“保存并生效”。不得把“更新目录”做成后端即时保存。
5. 用户取消弹窗时，不改动主表单。
6. 发现接口返回 `truncated=true` 时显示“结果已截断，仅展示前 500 个；不会自动移除未展示的已有模型”，仍允许搜索本地结果。

点击“更新目录”后，主表单顶部以轻量 Alert 显示：

```text
目录已更新：新增 2 个、保留 3 个、移除 1 个。请点击“保存并生效”保存到 Provider。
```

关闭 Alert 不影响待保存状态。

## 6. 路由绑定设计（第一阶段修订）

### 6.1 路由目标

当前路由候选绑定渠道与渠道模型；管理后台路由表单按以下顺序级联：

```text
Provider *          渠道（Channel）*       渠道模型 *              权重 *
[ acme-gateway v ]  [ coding-team-a v ]   [ k3.1-pro-highspeed v ] [ 100 ]
```

- 选择 Provider 后只列出属于该 Provider 的渠道；选择渠道后列出该渠道的 `ChannelModel`。
- 保存字段是 `channel_id` 和稳定的 `channel_model_id`，实际出站模型名来自该渠道模型的 `upstream_model`。
- 渠道模型为空或全部禁用时不能选择；切换渠道清空已选渠道模型，避免跨渠道错配。
- 同一路由内禁止重复渠道；同一 Provider 的不同渠道可以作为不同候选。
- 已有历史候选若没有 `channel_model_id`，显示“历史未绑定，不可用于转发”，需要补选后才能保存。

### 6.2 更新影响

- Provider 删除仍被任意渠道模型引用的 `ProviderModel` 会以 `provider_model_in_use` 拒绝整个更新；应先解除渠道模型引用。
- 渠道删除或禁用仍被已启用路由引用的 `ChannelModel` 会以 `channel_model_in_use` 拒绝整个保存；应先修改移除该候选的路由。
- 已保存渠道可以修改 `provider_id`。切换 Provider 时允许保留 `channel_model_id` 并显式重绑目标 Provider 的 `provider_model_id`；未切换 Provider 时该绑定不可修改。两种情况下均可修改 `upstream_model`、禁用状态和排序，最终引用必须属于目标 Provider 当前目录。
- `route_candidates.channel_model_id` 外键使用 `ON DELETE SET NULL`；ChannelModel 未被已启用路由引用时允许删除，若仅被已禁用路由引用，删除后路由保留 `channel_asset_id` 且绑定变为 NULL，重新编辑或启用前必须重新绑定。
- Provider 修改 Base URL Origin 且其任一 Channel 仍有启用凭证时返回 `channel_credential_required`；必须先禁用该 Provider 下所有 Channel 的启用凭证。Channel 切换到不同 Origin 的 Provider 时，也必须先禁用该 Channel 的全部启用凭证；之后创建新 Origin 凭证。
- 快照加载执行完整引用校验；悬空的渠道、Provider 或渠道模型引用使整份快照失败。未绑定 `channel_model_id` 的旧候选和因禁用被过滤的候选不会上线，但不会让整份快照失败。

## 7. 数据模型（第一阶段）

### 7.1 Domain 定义

`ProviderDefinition` 当前包含供应商信息、唯一连接和模型目录：

```text
ProviderDefinition
  display_name: Option<String>
  protocol: ProviderProtocol
  base_url: ProviderBaseUrl
  models: Vec<ProviderModelDefinition>       // 有序，最多 500
```

`CreateProviderRequest` / `UpdateProviderRequest` 接受 `display_name`、`protocol`、`base_url` 与 `models`，从不接受 `api_key`。Channel 只保存 Provider 引用、账号/套餐与渠道模型，凭证由独立的渠道凭证 API 管理：

```text
ChannelDefinition
  provider_id: Uuid
  account_label: Option<String>
  plan_label: Option<String>
  models: Vec<ChannelModelDefinition>

ChannelModelDefinition
  channel_model_id: Uuid                // 渠道内稳定标识
  provider_model_id: Uuid               // 必须存在于所属 Provider 目录
  upstream_model: String                // 实际发送给上游的模型 ID
  disabled: bool
  position: u32
```

渠道凭证不属于资产定义，以多条密文记录保存在独立的 `channel_credentials` 表中，按渠道管理；新凭证的 `api_key` 只写，使用 v2 AEAD 绑定渠道名、标签和 Origin，旧 Provider 凭证以 `aad_version=1` 保留。

`ProviderModelDefinition`：

```text
ProviderModelDefinition
  provider_model_id: Uuid                   // 稳定标识，跨目录编辑保持
  upstream_model: String                    // 供应商目录模型 ID；渠道模型另存实际上游 ID
  display_name: Option<String>
  max_context_tokens: u32                   // > 0
  max_output_tokens: u32                    // > 0 且 <= max_context_tokens
  input_modalities: BTreeSet<InputModality> // text | image，至少一项
  reasoning: Option<ReasoningDefinition>
  position: u32                             // 目录顺序，唯一
```

`ReasoningDefinition`：

```text
ReasoningDefinition
  levels: Vec<ReasoningLevel>               // 1..=8，档位不可重复
```

`ReasoningLevel`：

```text
ReasoningLevel
  level: ReasoningLevelKey                  // off | low | medium | high | max
  api_value: Option<String>                 // off 可为空；其他档必填，长度受限
```

`RouteCandidate`：

```text
RouteCandidate
  channel_id: Uuid
  channel_model_id: Option<Uuid>            // 兼容存量；新保存要求非空
  weight: u32
```

约束：

- `input_modalities` 不允许空集合；本期只接受 `text`、`image`。
- `max_output_tokens <= max_context_tokens`。
- `upstream_model` 去首尾空格后非空，最多 256 字节；禁止控制字符；保留大小写。
- `display_name` 去首尾空格，最多 100 字符；为空时回退 `upstream_model`。
- `provider_model_id` 在 Provider 内稳定且不可复用；同一 Provider 目录内 `upstream_model` 唯一。
- `channel_model_id` 在渠道内稳定；同一渠道内 `provider_model_id` 和实际上游模型名唯一，渠道最多 500 个渠道模型。
- 同一路由禁止重复渠道，同一 Provider 的不同渠道可以作为不同候选；候选保存要求相关资产启用、同租户且引用一致。
- `api_value` 不是任意参数名/路径。协议适配器只翻译已声明的档位；`api_value` P0 仅支持标量字符串，禁止换行和超长内容。任意 Header、URL、方法或请求体覆盖一律拒绝。
- 推理等级为网关规范档位，不直接暴露上游枚举；适配器负责将规范档位映射到协议字段。

### 7.2 关系表

| 表 | 说明 |
|---|---|
| `assets` | 资产标识、类型（`model` / `provider` / `channel` / `route`）、名称、启用/禁用状态与时间戳；每个资产只有一行 |
| `model_assets` | 模型当前定义：能力上限与最大请求字节数 |
| `provider_assets` | Provider 当前定义：显示名称、唯一协议和固定 Base URL |
| `provider_models` | 稳定上游模型身份：`id`、`provider_asset_id`、`upstream_model`、`created_at`；`UNIQUE(provider_asset_id, upstream_model)` |
| `provider_catalog` | Provider 当前目录：`provider_model_id`、显示名、上下文/输出、输入类型、推理开关与顺序 |
| `provider_catalog_reasoning_levels` | 当前目录各模型的推理档位与 API 值 |
| `channel_assets` | 渠道当前定义：Provider 引用、账号/套餐标签，不含协议或 Base URL |
| `channel_models` | 渠道当前目录：稳定 `channel_model_id`、`provider_model_id`、实际上游模型名、禁用状态与顺序；Channel 单列外键允许切换 Provider，Provider/ProviderModel 复合外键继续校验重绑 |
| `route_assets` | 路由当前定义：逻辑模型引用 |
| `route_candidates` | 路由当前候选：`channel_asset_id`、`channel_model_id`、顺序与权重；复合外键保证渠道模型属于所选渠道 |
| `channel_credentials` | 渠道下的多条加密凭证：`label`、`origin`、nonce、ciphertext、`aad_version`、禁用状态与更新信息 |
| `asset_change_state` | 单行快照修订号，仅用于本实例刷新/对账状态，不是资产版本 |

不新增“发现结果”持久表。发现属于只读外部操作，结果只返回调用方；发现结果数量、成功/失败和耗时写入 `channel.model_discovery` 审计，禁止写入原始响应和凭证。调用流水和用量事实表尚未创建。

### 7.3 兼容与迁移

- 升级迁移只保留每个资产当前生效的定义；遗留草稿资产、历史版本、差异与 release 历史被删除。
- 现有 Provider 迁移后保留当前已生效的模型目录；没有当前定义的 Provider 模型目录为空，不允许自动猜测上游模型。
- `20261217000007_channels.sql` 为每个现有 Provider 创建同名默认渠道，复制模型和路由绑定；`provider_credentials` 的旧密文直接复制为 `label='default'`、`aad_version=1` 的凭证，旧 Provider 名/Origin 绑定继续兼容读取。
- `20261217000009_provider_connections.sql` 随后将唯一确定的 `protocol` / `base_url` 从 Channel 归位到 Provider，删除 Channel 连接列，并把 ChannelModel 对 Channel 的复合 Provider 外键改为 Channel 单列 `ON DELETE CASCADE` 外键，以支持保留 `channel_model_id` 的事务内重绑。凭证密文、Origin 和 AAD 版本不变。
- `00009` 若发现同一 Provider 的 Channel 具有不同 `(protocol, base_url)`，或 Provider 没有 Channel 可供确定连接，会显式失败并回滚；不会任意选值或生成默认连接。升级前必须先拆分/对齐冲突，或为无渠道 Provider 建立受审核的唯一连接来源。
- 存量路由候选 `channel_model_id` 为 NULL 时仍可读取，但会被快照排除且不能用于真实转发；下次保存必须补齐，否则拒绝。
- `CreateProviderRequest` / `UpdateProviderRequest` 包含 `display_name`、`protocol`、`base_url` 与 `models`：
  - 创建时 `models` 省略等同空目录；
  - 更新时 `models` 必填，显式 `[]` 才清空；
  - 响应始终返回完整目录。
- 渠道创建和更新请求只包含 `provider_id`、可选 `account_label`/`plan_label` 与 `models`，不包含 `protocol` / `base_url`；渠道凭证由独立接口创建、轮换和禁用。更新可切换 Provider，并按上述规则保留和重绑 `channel_model_id`。
- 所有 API DTO 保持 `deny_unknown_fields`；新字段由 OpenAPI 重新生成，禁止手改生成物。
- 凭证操作分别记录 `channel.credential.create`、`channel.credential.rotate`、`channel.credential.disable`，包含渠道 ID、凭证 ID、标签、Origin 与操作信息，不记录 Key 内容。

### 7.4 示例

```json
{
  "name": "acme-gateway",
  "display_name": "ACME 网关",
  "protocol": "openai_compatible",
  "base_url": "https://gateway.example/v1",
  "models": [
    {
      "provider_model_id": "0198f5d0-7d1a-7a59-9d1e-5e8e7f4a1001",
      "upstream_model": "k3.1-pro",
      "display_name": "K3.1 Pro",
      "max_context_tokens": 1048576,
      "max_output_tokens": 131072,
      "input_modalities": ["text", "image"],
      "reasoning": {
        "levels": [
          {"level": "off", "api_value": null},
          {"level": "low", "api_value": "low"},
          {"level": "high", "api_value": "high"},
          {"level": "max", "api_value": "max"}
        ]
      }
    }
  ]
}
```

渠道示例（仅表达结构）：

```json
{
  "name": "acme-coding-team-a",
  "provider_id": "0198f5d0-7d1a-7a59-9d1e-5e8e7f4a0001",
  "account_label": "team-a",
  "plan_label": "coding-plan",
  "models": [
    {
      "provider_model_id": "0198f5d0-7d1a-7a59-9d1e-5e8e7f4a1001",
      "upstream_model": "k3.1-pro-highspeed"
    }
  ]
}
```

该示例只表达结构，不代表当前已有该 Provider、渠道或模型。

## 8. 模型发现接口

### 8.1 接口

```http
POST /api/admin/v1/channels/{id}/model-discovery
```

旧 `/api/admin/v1/providers/{id}/model-discovery` 已移除。发现请求不接受请求体，也不接受 Base URL、API Key、任意 Header 或路径覆盖。入口 ID 是 Channel，实际协议/Base URL 来自该 Channel 当前 Provider。使用 `POST` 是因为该操作会解析受控凭证并发起有边界的出站请求，需要明确授权、审计和禁止缓存；它不写业务资产。

成功响应：

```json
{
  "channel_id": "0198f5d0-7d1a-7a59-9d1e-5e8e7f4a0001",
  "protocol": "openai_compatible",
  "items": [
    {
      "upstream_model": "k3.1-pro",
      "display_name": "K3.1 Pro"
    }
  ],
  "truncated": false,
  "fetched_at": "2026-12-12T14:00:00Z"
}
```

不返回上游原始 JSON、请求 Header、凭证、完整错误链或 Base URL 查询参数。

### 8.2 协议适配

| 协议 | 模型发现 operation | 鉴权与固定 Header | 解析 |
|---|---|---|---|
| OpenAI Compatible | 基于 Channel 当前 Provider 已保存 Base URL 的模型列表 operation，路径由适配器固定 | `Authorization` 由凭证解析器注入；不接受前端 Header | 读取模型 ID、可选显示名及可确认的上下文/输出/模态/推理元数据；忽略未知字段 |
| Anthropic Messages | Anthropic Models List operation，路径与分页由适配器固定 | `x-api-key` 与 `anthropic-version` 由服务端凭证/配置注入 | 只读取模型 ID、显示名和可确认的元数据；未知字段忽略 |
| Anthropic Messages 回退 | 主 operation 返回 404/405/501 时，在同一 Origin 使用固定 `/models` 并采用 Bearer | 不跨 Origin，不使用前端 Header | 按 OpenAI Models List 严格解析；仍失败时返回不支持 |

- 同一 Base URL 的尾斜杠、版本段和路径拼接规则由适配器契约测试锁定；前端不拼接。
- 适配器必须禁用跨域重定向，连接时重新校验解析后的 IP，限制响应体大小、分页页数、并发和总超时。
- 发现只读；不支持通过发现接口发任意 HTTP 方法或调用聊天接口。
- 当前由渠道凭证 API 保存密文（主密钥来自 `[credentials].master_key` 或 `file`），发现按创建顺序使用首个启用凭证，并校验 Channel/Provider 启禁用、当前 Provider Origin 与 AEAD 绑定；新凭证使用 v2 渠道名/标签/Origin 绑定，迁移凭证使用 v1 旧 Provider 名/Origin 绑定。未配置、主不可用或归属不一致时返回 `credential_unavailable`，不会回退到明文或假成功。

### 8.3 授权与审计

- 仅 `platform_admin` 可触发；`viewer`/`auditor` 不可触发，即使只读调用。
- 要求管理会话、同源校验、`Cache-Control: no-store`；不把响应缓存到浏览器或共享缓存。
- 执行阶段的审计记录为 `channel.model_discovery`，包含 actor、`request_id`、渠道 ID、协议、结果类型、发现数量、是否截断、耗时；不记录模型原始响应和凭证。渠道不存在、已禁用、限流或初始存储读取失败会在执行审计前直接返回。
- 错误码：`channel_not_found`、`channel_connection_unavailable`、`channel_connection_changed`、`model_discovery_unsupported`、`credential_unavailable`、`upstream_unauthorized`、`model_discovery_rate_limited`、`upstream_timeout`、`upstream_unavailable`、`invalid_discovery_response`、`discovery_store_unavailable`；`truncated=true` 是成功响应字段，不是错误。
- 写接口超时结果未知时不自动重试；发现是只读操作，允许用户手动重试，但需防重复点击。

### 8.4 调用链

```text
POST /channels/{id}/model-discovery
→ 管理会话 + platform_admin 授权 + 同源校验
→ Handler / DTO
→ DiscoverChannelModels（Application）
→ 读取当前已启用 Channel 及其当前已启用 Provider 定义与限流基线
→ ChannelTargetValidator（复核 Provider 的协议/Base URL 目标）
→ CredentialResolver（按渠道读取首个启用凭证并解密）
→ ChannelModelDiscovery Port
→ OpenAI/Anthropic 出站适配器（固定路径、有界分页/响应体、超时、禁重定向）
→ 结果清洗、截断标记
→ 复核 Channel 与其当前 Provider 定义未变化 + `channel.model_discovery` 审计（不写资产）
→ DiscoveryResponse
```

Provider 保存走以下链路：

```text
PUT /providers/{id}
→ Application 资产用例
→ Provider Base URL 目标预检与 Domain ProviderDefinition 校验（唯一协议、连接、目录、推理档位、上限）
→ Origin 变化时检查该 Provider 全部 Channel 的启用凭证
→ 事务替换 Provider 当前定义及目录明细
→ 审计与快照修订号递增
```

渠道保存走独立链路：

```text
PUT /channels/{id}
→ Application 资产用例
→ 当前/目标 Provider 连接目标预检
→ Domain ChannelDefinition 校验（Provider 引用、渠道模型、实际上游名）
→ 可选 `provider_model_additions` 与现有 Provider 目录合并校验，仅允许追加
→ 同一事务追加 Provider 目录并记录 Provider 审计，再更新 Channel
→ 事务复核 Provider 模型引用、允许的条件换绑、被启用路由引用的渠道模型和切换目标 Origin/启用凭证约束
→ 当前定义 + 审计 + 快照修订号递增
```

## 9. 前端组件拆分建议（早期设计，当前已适配）

> 以下组件拆分沿用早期 Provider 单 Key 与 Provider 内发现方案，仅保留作历史设计背景。Provider 单协议/Base URL 是当前契约，但当前凭证和发现分别由 Channel 凭证卡片与渠道发现流程承担；另有渠道模型编辑组件，不能把下表当作现行模块清单。

| 组件 | 职责 |
|---|---|
| `AssetFormModal` | 连接字段 + 目录容器；保存并直接生效；复用外层状态 |
| `ProviderModelCatalog` | 空态、行列表、排序、添加/删除、批量摘要 |
| `ProviderModelRow` | 收起/展开、上下文/输出/输入类型/推理配置、行级校验 |
| `ReasoningLevelEditor` | 档位选择、API 参数值、增删与去重 |
| `ModelDiscoveryModal` | 搜索、过滤后全选、发现结果、未发现但已选、更新目录 |
| `ProviderModelSummary` | 详情页/列表的目录数量与关键参数汇总 |
| `RouteProviderModelSelect` | Provider → 上游模型级联选择 |

复用 `AssetDetailPage` 的当前定义展示、编辑与禁用组件，不新建另一套 Provider 流程。模型发现使用独立请求状态，失败不得让主表单进入成功状态。

## 10. 早期验收标准（已被第一阶段修订）

> 以下保留早期页面、数据与测试验收记录，其中 Provider 保存 API Key、路由直接绑定 ProviderModel 和旧 Provider 发现接口不再适用；Provider 单协议/Base URL 则已重新成为当前契约。当前验收范围见[资产与快照契约](assets.md)和[渠道、凭证池与模型映射设计](channel-model-routing-design.md)。

### 10.1 页面与交互

- 供应商列表能区分显示名称与稳定 Provider ID，不展示凭证。
- 未选模型时明确说明默认拒绝，不出现“目录外 ID 可直接发送”。
- 获取弹窗支持搜索、仅对搜索结果全选、全选计数、已加入标记和取消。
- 更新目录只改表单；未保存离开有二次确认。
- 发现结果缺失的已有模型默认保留，截断时不静默删除。
- 每个模型可配置上下文、最大输出、输入类型、推理开关和档位；参数校验可判定。
- 路由候选必须显示并保存 Provider + 上游模型；未绑定项有明确警示。
- 左侧菜单按三组展示；桌面折叠宽度为 64px，Tooltip、键盘和移动端仍可用。

### 10.2 数据与安全

- Provider 当前定义保存后原地生效；没有版本、差异或发布流程。
- 删除被已启用路由引用的上游模型会被服务端拒绝，且提示可操作下一步。
- 发现接口不接受任意 URL、凭证、方法或 Header；只使用已启用 Channel 的当前已启用 Provider 连接。
- 非 `platform_admin` 触发发现返回 403；未启用连接返回 409；不泄露上游响应和凭证。
- 日志、审计和错误响应不含 API Key、Authorization、完整上游响应。
- 快照遇到悬空 `provider_model_id` 时整份失败关闭。
- 旧 Provider/旧路由数据可读，未绑定上游模型的数据不可用于真实转发。

### 10.3 测试

- Domain 纯单元测试：模型数量/上限、上下文与输出关系、档位唯一性、`off` 语义、删除被引用模型。
- Application fake port：发现成功、空结果、401/403、超时、响应损坏、截断、连接变化。
- Outbound adapter 契约测试：两种协议的固定路径、鉴权 Header、分页上限、响应解析、禁重定向。
- HTTP 契约测试：权限、同源、稳定错误码、无敏感字段。
- PostgreSQL 迁移与并发更新测试：当前定义迁移、目录替换、复合外键和并发保存审计唯一。
- 前端组件/交互测试：目录合并、截断保留、路由级联、折叠宽度和分组导航可访问性。

### 10.4 指标

只定义观测项，不预造目标值：

- Provider 从登记到首次可路由的完成率与耗时；
- 发现请求成功率、空结果率、超时率和手动添加兜底率；
- 目录配置校验失败率与常见错误字段；
- 新路由的上游模型绑定覆盖率；
- 已启用 Provider 被路由引用的模型删除拦截次数；
- 折叠导航使用率、导航相关误点/回退和键盘操作成功率。

## 11. 分期与实施状态

### 第一阶段控制面（已完成）

- 左侧导航“运行观测 / 模型接入 / MCP 接入 / 系统管理”分组，模型、模型供应商、渠道、路由策略、MCP 网关 URL 深链，桌面折叠 64px。
- 管理后台 `/admin/assets` 已提供渠道标签页、渠道表单/详情、渠道模型编辑、渠道凭证卡片和路由 Provider → 渠道 → 渠道模型级联；凭证页面对非 `platform_admin` 只读，API Key 只写。
- Provider 显示名称、唯一协议、固定 Base URL、上游模型目录、上下文窗口、最大输出、输入类型、推理档位与 API 参数值。
- 渠道、渠道模型和路由候选新模型已落地：渠道只保存 Provider 引用、账号/套餐标签和渠道模型；路由候选绑定 `channel_id + channel_model_id`，并校验启用状态、同租户和引用一致性。Channel 可切换 Provider 并保留 `channel_model_id` 重绑，未切换时不可换绑。
- `channel_credential` 支持多渠道凭证、只写 `api_key`、标签唯一、创建/轮换/禁用、v2 AEAD 渠道/标签/Origin 绑定，以及 Provider Origin 更新/Channel 切换目标 Origin 的保护；`20261217000007_channels.sql` 将旧 Provider 凭证密文直接迁移为 `label='default'`、`aad_version=1`。
- `20261217000009_provider_connections.sql` 将唯一连接归位到 Provider，并允许 Channel 保留模型 ID 换绑；同 Provider 多渠道连接冲突或 Provider 无渠道时迁移显式失败，不修改凭证密文。
- 渠道模型发现 API、`channel.model_discovery` 审计、OpenAI/Anthropic 发现适配器、进程内限流、连接时地址校验和结果审计已实现；旧 Provider 发现路径已移除。
- 删除仍被渠道模型引用的 ProviderModel 返回 `provider_model_in_use`，删除或禁用被已启用路由引用的 ChannelModel 返回 `channel_model_in_use`。
- 领域快照、路由选择、渠道模型和凭证相关的 PostgreSQL 关系、迁移、OpenAPI/TypeScript 契约及后端测试已同步。
- 资产版本、差异、草稿、人工审核、全局 release 和相关 API 已移除；每个资产只保存一份当前定义，管理员保存后直接生效。

### 尚未落地

- 多 Key 运行时调度与冷却（OpenAI Compatible 上游到 Anthropic Messages 的请求/响应/SSE 转换已实现，见 `docs/messages.md` 第 5 节）。
- 多凭证运行时轮询、并发上限、认证失败隔离、冷却、重试/降级和凭证级席位状态。
- KMS/Vault 托管主密钥、自动轮换和跨实例协调。
- Gemini 协议、自动创建逻辑模型/路由、批量参数模板。
