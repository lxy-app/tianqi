# 模型、Provider 与路由资产契约

本文描述资产控制面、本实例快照和 Provider 模型发现行为。真实聊天转发、KMS/Vault 和 Casbin 业务授权不属于本能力。

## 资产定义

- `ModelAsset`：稳定逻辑模型名、文本对话能力、上下文 Token 限制和最大请求报文；最大请求报文不能超过 4 MiB。
- `ProviderAsset`：稳定名称、可选显示名称、`anthropic_messages` 或 `openai_compatible` 闭集协议、固定 Base URL，以及上游模型目录。每个上游模型记录稳定 `provider_model_id`、`upstream_model`、上下文窗口、最大输出、输入类型和可选推理档位。API Key 按 Provider 单独保存为密文，不属于资产定义，也不出现在资产契约中。
- `RoutePolicy`：稳定名称、逻辑模型资产引用和有序 Provider 候选；候选权重为正整数，不能重复，权重总和不要求等于 100。每个候选还必须绑定所选 Provider 当前目录中的 `provider_model_id`。
- 所有资产属于 PostgreSQL 中的 `default` 单租户。名称在资产生命周期内稳定；每个资产只有一份当前定义，创建和编辑都直接保存生效。

没有资产版本、版本差异、发布/人工审核状态、遗留草稿、全局 release 或发布历史。编辑已有资产会原地替换当前定义并更新 `updated_at`；禁用是资产级生命周期操作，不删除定义；保存已禁用资产会清除禁用并重新启用。同模型重复启用路由、缺少或禁用引用、Provider 目录中不存在的上游模型绑定均返回冲突。创建、编辑和禁用请求不应在存储结果未知时盲目重放；调用方可通过详情和审计确认实际状态。Provider 若删除仍被已启用路由引用的上游模型，会以 `provider_model_in_use` 拒绝整个更新；应先修改移除相应候选的路由。

## 管理 API

三类资源分别使用 `/api/admin/v1/models`、`/api/admin/v1/providers` 和 `/api/admin/v1/routes`，并具有一致操作：

| 方法与路径（相对资源根） | 用途 |
|---|---|
| `GET /` | 分页、名称搜索和启用/禁用状态筛选 |
| `POST /` | 创建资产并立即保存生效 |
| `GET /{id}` | 资产详情与当前定义 |
| `PUT /{id}` | 直接替换当前定义并保存生效；已禁用资产会被重新启用 |
| `POST /{id}/disable` | 禁用资产；重复禁用幂等 |

更新请求不接受 `version`、`source_state` 等版本字段；带有未知字段的请求返回 `400 invalid_body`。名称不可通过更新修改。Provider 请求/响应中的 `models` 是当前上游模型目录：创建时省略等同空目录，更新时必填，传 `[]` 表示清空。Provider 列表只额外返回当前显示名称，不展开目录。上游模型 UUID 与 `upstream_model` 的身份必须一致；改变上游 ID 会分配新身份，冲突返回明确错误。

`GET /api/admin/v1/asset-snapshot` 返回**当前进程**的快照修订号（仅用于本实例刷新/对账状态，不是资产版本）、最近成功全量对账时间、最大陈旧阈值和健康状态；它不是多节点集中注册表。

`POST /api/admin/v1/providers/{id}/model-discovery` 不接受请求体，也不接受 URL、API Key、Header、方法或路径覆盖。创建或编辑 Provider 时可通过只写 `api_key` 字段提交或轮换 API Key：服务端校验格式后，用 `credentials.master_key` 或 `credentials.master_key_file` 指定的全局主密钥进行 AES-256-GCM 加密，并把 Provider 名称与 Base URL Origin 作为绑定信息写入认证数据。API Key 不出现在详情、列表、审计、日志或错误响应中；同一 Provider 修改 Base URL Origin 时必须重新填写 API Key，否则保存被拒绝。发现时按已启用 Provider 解密并复核 Origin，未配置密钥、主不可用或归属不一致时返回 `credential_unavailable`，不会退回明文或假成功。

OpenAI Compatible 使用固定 Models List operation 与 Bearer 认证；Anthropic Messages 使用固定 `/v1/models`、有界 `after_id` 分页、`x-api-key` 和固定 `anthropic-version`。若 Anthropic 端点返回 404/405/501（例如 DeepSeek 的 `/anthropic` Base URL 未实现 `/v1/models`），适配器会在同一已校验 Origin 上回退到固定的 `/models` operation 并使用 Bearer 认证，响应仍按 OpenAI Models List 严格解析；不会切换到其他主机或使用调用方提供的地址。共享客户端禁代理和重定向，并在连接时返回经过 DNS/IP 策略校验的地址。发现具有进程内并发/频率限制、总超时、每页响应大小、页数和 500 条上限；上游 401/403、超时、不支持与损坏响应均返回明确错误，不伪装为空列表。成功和失败结果写入 `provider.model_discovery` 审计。

发现只把清洗后的模型与可选元数据返回到管理表单。勾选合并不自动写资产、不创建逻辑模型或路由；仍需点击“保存并生效”保存到 Provider 当前定义。上游也可继续全手动登记。

读操作允许任一现有管理角色；所有写操作和模型发现仅 `platform_admin`。路由仍统一经过管理会话、`Cache-Control: no-store` 和 Cookie 写请求同源校验。创建、编辑和禁用审计包含 actor、`request_id`、资产 ID、类型、名称和是否变更；凭证轮换单独记录 Provider 与 Origin，不记录 Key 内容。凭证明文、密文和主密钥不属于这些 API，Asset 详情只返回是否已配置、绑定 Origin 与更新时间。

## 目标安全

Base URL 只接受 HTTP(S)，禁止用户信息、Query 和 Fragment。非本地目标必须使用 HTTPS 和默认/显式 443 端口；HTTP 仅允许精确 `localhost` 或回环 IP 的本机开发例外。回环（非本地例外）、链路本地、metadata、未指定、组播和广播地址被拒绝，私有 HTTPS 目标可用于受审核的内部兼容 Provider。

保存和每次全量快照校准会重新解析 DNS 并检查所有结果，解析失败或超时失败关闭。模型发现客户端另外通过自定义 DNS Resolver 把实际连接限制到本次已校验地址，并禁用代理和重定向；未来真实数据面转发仍必须采用同等级连接时防护。当前不宣称已有网络基础设施出口白名单。

## 一致性与故障策略

创建/编辑/禁用事务同时提交：

1. 资产当前定义或生命周期状态；
2. 资产变更审计事件；
3. 本实例快照修订号递增。

提交后才发送进程内有界 watch 通知。通知只加速本实例刷新，不是可靠事件总线，也不提供跨实例通知；通知失败不会把已提交保存改成失败。所有实例必须依靠周期全量校准收敛。

快照加载在 PostgreSQL `READ ONLY REPEATABLE READ` 事务中读取同一 MVCC 视图。完整引用、协议、目标和权重校验成功后才一次性替换不可变快照。失败时保留上一良好快照，不暴露半份数据。

- 无良好快照：数据面解析失败关闭，`readyz` 不就绪。
- PostgreSQL 暂时不可用：管理认证和读写按现有边界失败；数据面可继续使用仍未陈旧的良好快照。
- 超过 `assets.max_staleness_seconds`：既有快照也失败关闭，`readyz` 不就绪。
- 禁用 Model：其路由不可用；禁用 Provider：仅移除该候选，不重整剩余权重，无剩余候选时路由不可用。
- 悬空引用、重复有效路由或损坏定义：整份快照拒绝，保留上一良好快照。

陈旧时间从最近一次成功全量对账计算，而不是从上次保存时间计算。进程重启没有 warm snapshot；初始加载失败会阻止服务启动。示例的 30 秒刷新和 120 秒陈旧阈值是初始配置，不是已经验收的撤权收敛 SLO，生产多节点部署必须另行评审。

集中式多节点状态上报仍由后续 Issue 完成。上游模型目录、路由绑定和只读模型发现已经进入资产契约；真实聊天调用、推理参数翻译、KMS/Vault 密文凭证管理仍由后续 Provider Issue 验收。KMS/Vault 托管密钥、企业级集中撤权和自动轮换仍未实现。
