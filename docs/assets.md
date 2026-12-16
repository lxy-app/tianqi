# 模型、Provider 与路由资产契约

本文描述资产控制面、本实例快照和 Provider 模型发现行为。真实聊天转发、KMS/Vault 和 Casbin 业务授权不属于本能力。

## 资产与版本

- `ModelAsset`：稳定逻辑模型名、文本对话能力、上下文 Token 限制和最大请求报文；最大请求报文不能超过 4 MiB。
- `ProviderAsset`：稳定名称、可选显示名称、`anthropic_messages` 或 `openai_compatible` 闭集协议、固定 Base URL、不透明 `credential_ref`，以及版本化上游模型目录。每个上游模型记录稳定 `provider_model_id`、`upstream_model`、上下文窗口、最大输出、输入类型和可选推理档位。
- `RoutePolicy`：稳定名称、逻辑模型资产引用和有序 Provider 候选；候选权重为正整数，不能重复，权重总和不要求等于 100。每个候选还必须绑定所选 Provider 当前已发布目录中的 `provider_model_id`。
- 所有资产属于 PostgreSQL 中的 `default` 单租户。名称在资产生命周期内稳定；每次创建或编辑都生成新的不可变发布版本。

当前版本状态只有 `draft` 和 `published`。正常创建与编辑在**一个 PostgreSQL 事务**中完成候选定义、引用/目标复核、`current_version`、全局 release、历史和审计，不再设置送审、人工审核或驳回状态。`draft` 仅为升级前遗留版本保留，可由 `platform_admin` 直接发布；迁移会把历史 `in_review/approved` 转为 `draft`，不会自动发布。

已发布版本及其关系详情不可原地更新。禁用是资产级生命周期操作，不修改已发布内容；编辑已禁用资产会直接发布恢复版本并重新启用。发布操作本身即管理员的明确确认，只有已发布且未禁用的 Provider 连接可以用于模型发现。每次变更仍记录 actor、`request_id`、版本和结构化差异。

重复发布当前版本或重复禁用不会生成额外版本或 release。不同版本、非法状态转换和同模型重复启用路由返回冲突。创建、更新、发布与禁用请求不应在存储结果未知时盲目重放；调用方可通过详情和审计确认实际状态。Provider 新版本若删除仍被已启用路由引用的上游模型，会以 `provider_model_in_use` 拒绝整个更新；应先发布移除相应候选的路由版本。

## 管理 API

三类资源分别使用 `/api/admin/v1/models`、`/api/admin/v1/providers` 和 `/api/admin/v1/routes`，并具有一致操作：

| 方法与路径（相对资源根） | 用途 |
|---|---|
| `GET /` | 分页、名称搜索和状态筛选 |
| `POST /` | 创建并直接发布版本 1，生成新 release |
| `GET /{id}` | 资产详情和全部版本 |
| `PUT /{id}/draft` | 兼容路径：编辑后直接发布下一版本，或发布遗留草稿的修改 |
| `GET /{id}/diff` | 比较指定版本；缺省比较当前发布版与开放版本 |
| `POST /{id}/publish` | 直接发布遗留草稿；重复发布当前版本幂等 |
| `POST /{id}/disable` | 按预期当前版本禁用并生成新 release |

所有更新请求的 `version` 与 `source_state` 均必填：编辑遗留草稿时，源版本必须仍是开放 `draft`；从已发布版本编辑时，源版本必须仍是 `current_version` 且状态为 `published`。预检和锁内都会复核这两个字段；即使草稿被他人以同号版本发布，旧草稿请求也返回 `409 asset_version_conflict`，不会被重新解释为基于已发布版本的编辑。

Provider 请求/响应中的 `models` 为版本化上游模型目录。创建时省略等同空目录；更新时省略表示保留已有目录，显式 `[]` 才清空。Provider 列表只额外返回当前版本显示名称，不展开目录。上游模型 UUID 与 `upstream_model` 的跨版本身份必须一致；改变上游 ID 会分配新身份，冲突返回明确错误，不改写历史版本。

`GET /api/admin/v1/asset-snapshot` 返回**当前进程**的版本、最近成功全量对账时间、最大陈旧阈值和健康状态；它不是多节点集中注册表。

`POST /api/admin/v1/providers/{id}/model-discovery` 使用请求中的 `connection_version` 绑定当前已发布、未禁用连接；请求不接受 URL、API Key、Header、方法或路径覆盖。服务端通过 `[provider_credentials]` 的精确引用配置读取静态 API Key；每项必须同时绑定不可变 Provider 名称和 `allowed_origin`，并在读取文件前复核当前连接，防止复用引用把密钥发往其他目标。文件每次重读且内容不进入浏览器、业务数据库、日志或审计。

OpenAI Compatible 使用固定 Models List operation 与 Bearer 认证；Anthropic Messages 使用固定 `/v1/models`、有界 `after_id` 分页、`x-api-key` 和固定 `anthropic-version`。共享客户端禁代理和重定向，并在连接时返回经过 DNS/IP 策略校验的地址。发现具有进程内并发/频率限制、总超时、每页响应大小、页数和 500 条上限；上游 401/403、超时、不支持与损坏响应均返回明确错误，不伪装为空列表。成功和失败结果写入 `provider.model_discovery` 审计。

发现只把清洗后的模型与可选元数据返回到管理表单。勾选合并不自动写资产、不创建逻辑模型或路由；仍需点击“保存并生效”发布 Provider 新版本。上游也可继续全手动登记。

读操作允许任一现有管理角色；所有写操作和模型发现仅 `platform_admin`。路由仍统一经过管理会话、`Cache-Control: no-store` 和 Cookie 写请求同源校验。创建、发布和禁用审计包含 actor、`request_id`、资产版本、release 和结构化差异。`credential_ref` 可以出现在资产契约和差异中，凭证明文、密文和主密钥不属于这些 API。

## 目标安全

Base URL 只接受 HTTP(S)，禁止用户信息、Query 和 Fragment。非本地目标必须使用 HTTPS 和默认/显式 443 端口；HTTP 仅允许精确 `localhost` 或回环 IP 的本机开发例外。回环（非本地例外）、链路本地、metadata、未指定、组播和广播地址被拒绝，私有 HTTPS 目标可用于受审核的内部兼容 Provider。

发布和每次全量快照校准会重新解析 DNS 并检查所有结果，解析失败或超时失败关闭。模型发现客户端另外通过自定义 DNS Resolver 把实际连接限制到本次已校验地址，并禁用代理和重定向；未来真实数据面转发仍必须采用同等级连接时防护。当前不宣称已有网络基础设施出口白名单。

## 一致性与故障策略

发布/禁用事务同时提交：

1. 资产版本或生命周期状态；
2. 全局 release 版本和历史；
3. 结构化审计事件。

提交后才发送进程内有界 watch 通知。通知只加速本实例刷新，不是可靠事件总线，也不提供跨实例通知；通知失败不会把已提交发布改成失败。所有实例必须依靠周期全量校准收敛。

快照加载在 PostgreSQL `READ ONLY REPEATABLE READ` 事务中读取同一 MVCC 版本。完整引用、状态、协议、目标和权重校验成功后才一次性替换不可变快照。失败时保留上一良好快照，不暴露半版本。

- 无良好快照：数据面解析失败关闭，`readyz` 不就绪。
- PostgreSQL 暂时不可用：管理认证和读写按现有边界失败；数据面可继续使用仍未陈旧的良好快照。
- 超过 `assets.max_staleness_seconds`：既有快照也失败关闭，`readyz` 不就绪。
- 禁用 Model：其路由不可用；禁用 Provider：仅移除该候选，不重整剩余权重，无剩余候选时路由不可用。
- 悬空引用、重复有效路由或损坏版本：整版拒绝，保留上一良好快照。

陈旧时间从最近一次成功全量对账计算，而不是从 release 发布时间计算。进程重启没有 warm snapshot；初始加载失败会阻止服务启动。示例的 30 秒刷新和 120 秒陈旧阈值是初始配置，不是已经验收的撤权收敛 SLO，生产多节点部署必须另行评审。

集中式多节点状态上报仍由后续 Issue 完成。上游模型目录、路由绑定和只读模型发现已经进入资产契约；真实聊天调用、推理参数翻译、KMS/Vault 密文凭证管理仍由后续 Provider Issue 验收。当前文件解析器只支持静态 API Key，并已绑定 Provider 名称和允许 Origin；KMS/Vault 密文管理、企业级集中撤权和自动轮换仍未实现。
