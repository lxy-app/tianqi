# 模型、Provider、渠道与路由资产契约

本文描述第一阶段已实现的资产控制面、本实例快照、渠道（Channel）凭证和模型发现行为。Anthropic Messages 数据面已另见[Messages 数据面契约](messages.md)；多凭证运行时调度与冷却尚未实现，KMS/Vault 和 Casbin 业务授权不属于本能力。

## 资产定义

- `ModelAsset`：逻辑模型 ID、可选模型名称、上下文 Token 限制和最大请求报文；最大请求报文不能超过 4 MiB。逻辑模型 ID 匹配 `[a-z][a-z0-9._-]{0,63}`，同租户内唯一，可在编辑时修改；模型名称只用于展示，不参与调用。模型定义不保存能力标记，所有逻辑模型都是文本对话模型。
- `ProviderAsset`：稳定名称、可选显示名称、唯一的 `anthropic_messages` 或 `openai_compatible` 协议、固定 Base URL 和供应商模型目录，不保存 API Key 或凭证状态。一个 Provider 的所有 Channel 共享同一协议和 Base URL。每个供应商模型记录稳定 `provider_model_id`、默认 `upstream_model`、上下文窗口、最大输出、输入类型和可选推理档位。
- `ChannelAsset`：稳定名称、所属 Provider、可选 `account_label` / `plan_label`，以及有序的渠道模型目录，不单独保存协议或 Base URL。渠道模型记录稳定 `channel_model_id`、所属 `provider_model_id`、实际发送的 `upstream_model`、是否禁用和目录顺序。渠道模型必须引用所属 Provider 当前目录中的 `provider_model_id`；同一渠道内 `channel_model_id`、`provider_model_id`、`upstream_model` 和 `position` 均不能重复，最多 500 个渠道模型。渠道可以切换 Provider；同一次更新必须把所有保留的 `channel_model_id` 重绑到新 Provider 目录中的模型。未切换 Provider 时，已有 `channel_model_id` 的 `provider_model_id` 绑定不可修改。
- `ChannelCredential`：渠道下的上游 API Key，不属于资产定义。每个渠道可以保存多条凭证，`label` 是渠道内稳定的唯一标识；凭证由服务端全局主密钥加密后存入 PostgreSQL，明文和密文都不出现在资产或凭证响应中。
- `RoutePolicy`：稳定名称、逻辑模型资产引用、默认或用户组作用域、组路由优先级和有序渠道候选。`group_id=NULL` 表示默认路由；组路由必须同时提供非空 `group_id` 和 `1..=10000` 的 `priority`，数字越小优先级越高。候选引用 `channel_id` 和 `channel_model_id`；新保存必须绑定、权重为正整数且同一路由不能重复渠道，权重总和不要求等于 100。`channel_model_id` 为 NULL 的候选（旧数据或渠道模型被删除后）仍可读取，但会被快照排除且不能用于转发。

资产由 PostgreSQL 中的具体租户持有。存量资产属于 `default`；管理列表和创建请求可携带 `tenant_id`，省略时保持 `default` 兼容，非缺省创建要求目标租户存在且为 `active`。Provider、Channel 和 Route 的名称在资产生命周期内稳定，模型 ID 可以通过编辑修改；每个资产只有一份当前定义，创建和编辑都直接保存生效，更新不改变租户归属。

没有资产版本、版本差异、发布/人工审核状态、遗留草稿、全局 release 或发布历史。编辑已有资产会原地替换当前定义并更新 `updated_at`；禁用是资产级生命周期操作，不删除定义；保存已禁用资产会清除禁用并重新启用。同模型重复启用默认路由、同 `(model_id, group_id)` 重复启用路由、同模型组路由优先级重复、缺少或禁用引用、跨租户引用、渠道模型不属于所选渠道、渠道模型已禁用、引用不存在的 ProviderModel 均返回冲突。创建、编辑、禁用和凭证操作不应在存储结果未知时盲目重放；调用方可通过详情、凭证列表和审计确认实际状态。

- Provider 若删除仍被任意 `ChannelModel` 引用的 `ProviderModel`，会以 `provider_model_in_use` 拒绝整个更新。
- 渠道若删除或禁用仍被已启用路由引用的 `ChannelModel`，会以 `channel_model_in_use` 拒绝整个保存。
- 路由保存要求 Model、渠道、Provider 和所选渠道模型均启用且属于同一租户；所选渠道模型必须属于该渠道，其 `provider_model_id` 必须仍在 Provider 当前目录中。

`route_candidates.channel_model_id` 外键使用 `ON DELETE SET NULL`。渠道模型未被已启用路由引用时可以从渠道中删除；若仅被已禁用路由引用，删除后该路由保留 `channel_asset_id`，对应 `channel_model_id` 变为 NULL。该候选不可用于转发；路由重新编辑或启用前必须重新绑定渠道模型。

### 凭证与 Origin

- 每个渠道可以创建多条凭证；创建请求的 `api_key` 只写，轮换请求只接受新的 `api_key`，标签保持不变。
- 新凭证使用 `channel-credential:v2` AEAD 绑定渠道名称、凭证标签和 Origin，并写入 `aad_version=2`。从旧 `provider_credentials` 迁移的凭证保留原密文，使用 `aad_version=1` 和旧 Provider 名/Origin 绑定，无需离线解密重绑。
- 凭证列表只返回 `id`、`channel_id`、`label`、`disabled_at`、`origin`、`created_at`、`updated_at`；`disabled_at` 为空表示启用。当前没有重新启用凭证的接口，禁用后需新建凭证。
- Provider 修改 Base URL Origin 时，只要其任一渠道还存在启用凭证，保存会被拒绝并返回 `channel_credential_required`；渠道切换到不同 Origin 的 Provider 时也按该渠道的启用凭证执行同样检查。必须先禁用受影响的全部启用凭证再保存。旧凭证仍绑定旧 Origin，不能用于新 Origin；轮换不会重新启用已禁用记录，因此需要新建凭证。同 Origin 的 Provider 编辑或渠道切换可以继续使用原凭证。
- 模型发现读取凭证时，主密钥未配置、解密失败、归属不一致或没有启用凭证会失败关闭，不退回明文或伪造成功。

## 管理 API

四类资产分别使用 `/api/admin/v1/models`、`/api/admin/v1/providers`、`/api/admin/v1/channels` 和 `/api/admin/v1/routes`，并具有一致操作：

| 方法与路径（相对资源根） | 用途 |
|---|---|
| `GET /` | 分页、名称搜索和启用/禁用状态筛选 |
| `POST /` | 创建资产并立即保存生效 |
| `GET /{id}` | 资产详情与当前定义 |
| `PUT /{id}` | 直接替换当前定义并保存生效；已禁用资产会被重新启用 |
| `POST /{id}/disable` | 禁用资产；重复禁用幂等 |

更新请求不接受 `version`、`source_state` 等版本字段；带有未知字段的请求返回 `400 invalid_body`。只有模型 ID 可以通过更新修改：模型更新请求必须携带 `name`，改名与定义替换在同一事务提交，同租户内重名返回 `409 asset_name_conflict`，审计额外记录 `previous_name`；旧 ID 立即失效且不保留别名，路由和用户组授权按资产 UUID 引用，不受改名影响。Provider、Channel 和 Route 的更新请求不接受 `name`。模型创建和更新接受可选 `display_name`（模型名称）。Provider 创建和更新包含 `protocol`、`base_url` 与模型目录；Channel 只包含 `provider_id`、账号/套餐标签和渠道模型，不再接受自己的 `protocol`、`base_url`。Route 创建接受可选 `group_id` 与 `priority`，缺省表示默认路由；更新组路由必须显式携带作用域，缺失字段不能静默改成默认路由，显式 `group_id=null` 才表示默认作用域。Route 列表支持 `model_id`、`group_id` 过滤并返回作用域摘要；Route 详情返回 `group_id`、`route_group_name` 和 `priority`。Provider 和渠道的 `models` 分别是供应商模型目录和渠道模型目录：创建时省略等同空目录，更新时必填，传 `[]` 表示清空。Channel 更新另可携带 `provider_model_additions`，用于把本次发现的新模型与渠道目录在同一事务中保存；省略时保持原行为。Provider 和模型列表额外返回当前显示名称或模型名称，不展开目录。

逻辑模型的 `max_context_tokens`、Provider 模型的 `max_context_tokens` / `max_output_tokens`（包括 Channel 更新的 `provider_model_additions`）继续接受 JSON 正整数，也接受十进制整数字符串或带 `K` / `M` 后缀的字符串。后缀按二进制换算：`K = 1024`、`M = 1024²`，例如 `"1M"` 保存为 `1048576`、`"128K"` 保存为 `131072`；大小写和前后空格不影响解析。小数、其他后缀及超过 `u32` 上限的值返回 `400 invalid_body`，零及上下文/输出关系仍由既有资产规则校验。所有响应始终返回转换后的 JSON 整数。

渠道模型的 `channel_model_id` 在渠道内稳定：创建时省略由服务端分配；更新时省略会按 `provider_model_id` 保留已有 ID，显式提供不属于该渠道的 ID 会返回冲突。未切换 Provider 时，已有 ID 不能改变其 `provider_model_id`；切换 Provider 时则必须重绑，并继续保留原 `channel_model_id`，使现有路由候选无需改写。两种情况下都可以修改 `upstream_model`、启用/禁用状态和排列顺序，但被启用路由引用的模型不能删除或禁用。渠道模型实际出站使用的是自身的 `upstream_model`，不是 Provider 目录中的默认值。

`GET /api/admin/v1/asset-snapshot` 返回**当前进程**的快照修订号（仅用于本实例刷新/对账状态，不是资产版本）、最近成功全量对账时间、最大陈旧阈值和健康状态；它不是多节点集中注册表。

### 渠道模型发现

```http
POST /api/admin/v1/channels/{id}/model-discovery
```

该接口不接受请求体，也不接受 URL、API Key、Header、方法或路径覆盖。它只读取当前已启用的渠道、该渠道当前已启用 Provider 的协议和 Base URL，以及渠道已存入数据库的启用凭证，使用固定 OpenAI/Anthropic Models List operation，并执行目标校验、超时、响应大小和分页上限。旧的 `POST /api/admin/v1/providers/{id}/model-discovery` 已移除；发现仍按渠道发起，因为凭证池属于渠道。

- OpenAI Compatible 使用固定 Models List operation 与 Bearer 认证；Anthropic Messages 使用固定 `/v1/models`、有界 `after_id` 分页、`x-api-key` 和固定 `anthropic-version`。
- 若 Anthropic 端点返回 404/405/501（例如 DeepSeek 的 `/anthropic` Base URL 未实现 `/v1/models`），适配器会在同一已校验 Origin 上回退到固定的 `/models` operation 并使用 Bearer 认证，响应仍按 OpenAI Models List 严格解析；不会切换到其他主机或使用调用方提供的地址。
- 当前凭证解析按创建顺序选择首个启用凭证，用于模型发现和 Messages 数据面；多凭证轮询尚未实现。
- 共享客户端禁代理和重定向，并在连接时返回经过 DNS/IP 策略校验的地址。发现具有进程内并发/频率限制、总超时、每页响应大小、页数和 500 条上限；上游 401/403、超时、不支持与损坏响应均返回明确错误，不伪装为空列表。
- 成功响应包含 `channel_id`、`protocol`、`items`、`truncated` 和 `fetched_at`；进入执行后的成功/失败结果写入 `channel.model_discovery` 审计。渠道不存在、已禁用、限流或初始存储读取失败会在执行审计前直接返回。
- 发现接口只把清洗后的模型与可选元数据返回给调用方，本身不写资产、不创建逻辑模型或路由；管理后台渠道表单可把发现结果合并到本地渠道模型，保存后才生效，上游也可继续全手动登记。
- ChannelModel 必须绑定 Provider 目录中的 `provider_model_id`。发现结果未登记但上下文、最大输出和输入类型元数据完整时，管理后台会生成新的稳定 `provider_model_id`，并通过 Channel 更新请求的可选 `provider_model_additions` 随渠道保存；应用在同一事务内先追加 Provider 目录、再更新 Channel，任一引用校验或写入失败会整体回滚。每个 addition 必须被本次 Channel `models` 引用；该字段只允许追加，不能删除或替换已有 Provider 模型，也不会借渠道保存重新启用已禁用的 Provider。相同身份与定义的重复保存按 no-op 幂等处理，身份相同但元数据不同仍拒绝。上游未返回完整元数据的新发现项可由管理员在弹窗中补填正整数上下文、最大输出和输入类型，校验通过后再加入；未补齐或仍非法的项不会加入，不编造模型限额。

### 渠道凭证 API

```text
GET  /api/admin/v1/channels/{id}/credentials
POST /api/admin/v1/channels/{id}/credentials
POST /api/admin/v1/channels/{id}/credentials/{credential_id}/rotate
POST /api/admin/v1/channels/{id}/credentials/{credential_id}/disable
```

创建凭证请求体包含 `label` 和只写的 `api_key`；同一渠道内重复 `label` 返回 `credential_label_conflict`。轮换请求体只包含新的 `api_key`。禁用接口不接受请求体，重复禁用幂等。列表、创建和写操作仍统一经过管理会话、`Cache-Control: no-store` 和 Cookie 写请求同源校验。

读操作允许任一现有管理角色；所有资产写操作和模型发现仅 `platform_admin`，凭证列表允许任一管理角色，凭证创建、轮换和禁用仅 `platform_admin`。创建、编辑和禁用审计包含 actor、`request_id`、资产 ID、类型、名称和是否变更，改名时编辑审计额外包含 `previous_name`；Route 审计还包含模型、组作用域、优先级及候选 ID/权重，更新额外保存 `previous_route`；凭证操作分别记录 `channel.credential.create`、`channel.credential.rotate`、`channel.credential.disable`，包含渠道 ID、凭证 ID、标签、Origin 与操作信息，不记录 Key 内容。凭证明文、密文和主密钥不属于这些 API，Asset 详情不返回凭证状态。

## 目标安全

Provider Base URL 只接受 HTTP(S)，禁止用户信息、Query 和 Fragment。非本地目标必须使用 HTTPS 和默认/显式 443 端口；HTTP 仅允许精确 `localhost` 或回环 IP 的本机开发例外。回环（非本地例外）、链路本地、metadata、未指定、组播和广播地址被拒绝，私有 HTTPS 目标可用于受审核的内部兼容 Provider。

保存 Provider、保存引用它的渠道和每次全量快照校准会重新解析 DNS 并检查所有结果，解析失败或超时失败关闭。模型发现客户端另外通过自定义 DNS Resolver 把实际连接限制到本次已校验地址，并禁用代理和重定向。Messages 数据面使用同等级连接时防护；当前不宣称已有网络基础设施出口白名单。

## 一致性与故障策略

资产创建/编辑/禁用事务同时提交：

1. 资产当前定义或生命周期状态；
2. 资产变更审计事件；
3. 本实例快照修订号递增。

凭证创建、轮换和禁用也分别与凭证审计及快照修订号递增在同一事务提交。提交后才发送进程内有界 watch 通知。通知只加速本实例刷新，不是可靠事件总线，也不提供跨实例通知；通知失败不会把已提交保存改成失败。所有实例必须依靠周期全量校准收敛。

携带 `provider_model_additions` 的渠道更新还在同一事务中提交 Provider 目录追加及其审计；Provider 与 Channel 分别递增修订号，任一失败不会留下另一方的部分写入。发现接口自身仍保持只读。

快照加载在 PostgreSQL `READ ONLY REPEATABLE READ` 事务中读取同一 MVCC 视图。完整引用、协议、目标和权重校验成功后才一次性替换不可变快照。失败时保留上一良好快照，不暴露半份数据。渠道凭证不进入资产快照；模型发现通过数据库读取当前渠道、Provider 和启用凭证，并在发现结束后复核渠道与 Provider 定义均未发生变化。

- 无良好快照：快照解析失败关闭，`readyz` 不就绪。
- PostgreSQL 暂时不可用：管理认证、写入和需要读取凭证的模型发现按现有边界失败；本地快照可在未陈旧时继续存在。
- 超过 `assets.max_staleness_seconds`：既有快照失败关闭，`readyz` 不就绪。
- 禁用 Model：其路由不可用；禁用 Provider：其所有渠道候选不可用；禁用 Channel：仅该渠道候选不可用；禁用 ChannelModel：仅该型号候选不可用；不重整剩余权重，无剩余候选时路由不可用。
- 同一模型可保存一条默认路由和多个用户组路由。数据面只从本次事务确认的授权组中选择路由：组路由按 `priority` 最小者命中，API Key 绑组时只考虑该组；未命中组路由才使用默认路由。选中后候选为空、模态不匹配、凭证或上游失败均不跨组回退。禁用整条组路由会使它退出后续匹配。
- 悬空引用、重复有效路由、跨租户引用或损坏定义：整份快照拒绝，保留上一良好快照。
- 路由候选未绑定 `channel_model_id`：仅排除该候选；无可用候选时路由不可用。
- 启用但当前解析候选为空的组路由仍保留在快照中，用于阻断默认路由回退；重复默认作用域、重复组作用域或同模型重复优先级即使候选为空也会拒绝整份快照。

路由快照选择返回唯一的 `route_id`、`model_id`、`provider_id`、`channel_id`、`channel_model_id`、`protocol`、`base_url`、有效限制和 `upstream_model`，并返回 `matched_group_id`、`route_priority` 与 `route_selection`（`api_key_group` / `group_priority` / `default`），确保同一 Provider 的多个模型不会被错误混用且调用可以归因。Messages 数据面已消费该执行目标；凭证不在快照中，仍通过 Application Port 按引用解析。

## 用户组路由迁移

`20261222000013_group_routing.sql` 为 Route 增加可空用户组与优先级，存量 Route 全部保留为默认路由；为 API Key 增加可空 `route_group_id`，存量 Key 继续跟随用户组规则；为调用流水增加命中组、选择原因和优先级快照，历史记录保持 NULL。Route、API Key 与调用流水的组外键均不使用 `ON DELETE SET NULL` 或级联删除，避免组删除后静默扩大权限。启用作用域和优先级唯一性继续在资产写锁事务内复核，快照构建再次校验。

## 连接配置迁移

`20261217000009_provider_connections.sql` 将既有 `channel_assets.protocol/base_url` 归并到所属 `provider_assets`，凭证密文、nonce、Origin 和 `aad_version` 保持不变。同一 Provider 的多个渠道必须具有完全一致的协议和 Base URL；存在冲突，或 Provider 没有任何渠道可用于确定连接时，迁移显式失败，不会猜测默认值。升级前必须先对齐这些定义。迁移同时将渠道模型的渠道外键改为仅按渠道引用，使应用能够在同一事务中切换 Provider 并重绑模型；`(provider_asset_id, provider_model_id)` 对供应商模型的外键仍保留。

陈旧时间从最近一次成功全量对账计算，而不是从上次保存时间计算。进程重启没有 warm snapshot；初始加载失败会阻止服务启动。示例的 30 秒刷新和 120 秒陈旧阈值是初始配置，不是已经验收的撤权收敛 SLO，生产多节点部署必须另行评审。

## 当前限制

OpenAI Compatible 上游已支持 Anthropic Messages 的非流式与 SSE 转换（映射规则见 [Messages 数据面契约](messages.md) 第 5 节）；调用重试与降级、多凭证轮询调度和运行冷却尚未实现。Messages 文本/图片/工具转发、数据面身份/组授权、SSE、用量流水和每实例并发上限见[Messages 数据面契约](messages.md)。KMS/Vault 托管密钥、企业级集中撤权和自动轮换仍未实现；集中式多节点状态上报仍由后续 Issue 完成。
