# 用户组模型路由与 API Key 绑组设计

> 状态：已实现
> 日期：2026-12-22

## 1. 目标与结论

同一个逻辑模型需要面向不同用户组使用不同的后端 Channel。方案复用现有用户组、模型授权和 Route 资产，不新建独立的 ChannelGroup 资产：

- 每个逻辑模型可以有一条默认 Route，以及多条用户组专属 Route。
- Route 的 `Channel + ChannelModel + weight` 候选集合就是该作用域下的渠道分组。
- 多组用户通过显式优先级只命中一条组 Route。
- 默认 Route 只在未命中组 Route 时使用；命中后不因候选、凭证或上游故障跨组降级。
- API Key 仍归属具体用户，可选绑定一个路由组；绑定只收窄授权与路由上下文，不产生新权限。
- `/v1/messages` 和 `/v1/models` 的公开调用方式不变，客户端不能通过 Header 或 Body 自报组、Route、Channel 或上游地址。

第一版继续以浏览器 OIDC 登录同步的 Dex/IdP 组为权威成员来源，不实现本地手工建组或归组，也不实现组共享 Key、按组差异化定价、多 Key 调度、自动跨渠道重试或降级。

## 2. 当前基础与差距

当前已有 `groups`、`user_group_memberships` 和 `group_model_grants`，一个用户可属于多个组，任一组具有目标模型授权即可通过现有授权检查。组成员只在浏览器 OIDC 登录回调中由 ID Token 的 `groups` claim 全量覆盖同步；API Key 与 OIDC Bearer 数据面认证读取 PostgreSQL 中已同步的关系，不根据客户端或 UserInfo 自报组刷新。

当前 `RouteDefinition` 只有 `model_id + candidates`，候选绑定 Channel、ChannelModel 和正整数权重。一个模型只能有一条启用 Route；快照按模型保存一条 Route，并在输入模态过滤后按权重选择。ChannelModel 不直接引用逻辑模型，因此仅给 Channel 贴组标签不能决定应使用哪个上游模型映射，必须保留 Route 候选这一层。

## 3. 领域模型与不变量

### 3.1 Route 作用域

Route 增加：

- `group_id: Option<Uuid>`：`None` 表示默认 Route，`Some` 表示用户组专属 Route。
- `priority: Option<u32>`：仅组 Route 使用，数字越小优先级越高。

约束：

1. 同一模型最多一条启用的默认 Route。
2. 同一 `(model_id, group_id)` 最多一条启用 Route。
3. 同一模型下，启用组 Route 的 `priority` 唯一，范围为 `1..=10000`。
4. 默认 Route 的 `group_id` 和 `priority` 均为空；组 Route 两者均必填。
5. 组、Model、Route、Channel 和 Provider 必须属于同一租户。
6. 候选数量、渠道唯一性、ChannelModel 归属、启用状态、权重与模态校验沿用现有规则。
7. 允许先保存尚无模型授权的组 Route，但运行时仍要求授权与路由同时满足；管理页面必须提示该配置暂不生效。
8. 将来支持删组时，被 Route、API Key、模型授权或 MCP 策略引用的组不能被静默删除或解绑；历史 `message_calls` 的组引用同样采用 NO ACTION，物理删组前必须另行设计历史归档或匿名化策略，不能简单 `SET NULL` 抹掉审计归因。

### 3.2 API Key 路由组

`user_api_keys` 增加可空 `route_group_id`：

- 空：按用户当前组、模型授权和 Route 优先级选路，兼容存量 Key。
- 非空：Key 的候选组被限定为该组，不再参与其他组的优先级比较。
- 一个 Key 最多绑定一个组；需要多个组时创建多个 Key。
- 创建时设置且不可修改；换组通过新建并撤销旧 Key 完成。
- Key 继续绑定 `user_id`，所有者、余额、用量、状态和审计不因绑组改变。
- 每次调用都重新检查当前成员关系与组模型授权，不能把创建时的关系当作永久授权。
- `route_group_id` 不使用 `ON DELETE SET NULL`，避免删组后意外扩大权限。

## 4. 数据面授权与选路

### 4.1 授权组计算

每次 Messages 调用在现有 `begin_message` PostgreSQL 事务中计算：

```text
如果 API Key 绑定 route_group_id：
    candidate_groups = {route_group_id} ∩ 用户当前所属组
否则：
    candidate_groups = 用户当前所属组

authorized_groups = candidate_groups ∩ 拥有目标模型授权的组
```

`authorized_groups` 为空时返回现有 `403 permission_error`，不预留、不调用上游。事务同时返回 `call_id` 与 `authorized_groups`，后续选路不直接使用认证阶段可能已过期的组快照，避免撤组与选路之间的 TOCTOU 窗口。

### 4.2 Route 选择

```text
1. 读取逻辑模型与定价，完成授权和余额预留。
2. 查找 model_id 匹配且 group_id ∈ authorized_groups 的启用组 Route。
3. 命中多条时，只选择 priority 最小的一条。
4. 未命中组 Route 时选择默认 Route。
5. 没有可用 Route 时按现有路由不可用错误处理并释放预留。
6. 只在选中的 Route 内执行输入模态过滤和权重选择。
7. 解密所选 Channel 凭证，执行单次上游调用并结算。
```

绑定组的 Key 只使用绑定组的专属 Route；没有组 Route 时可以使用共享默认 Route，但不能使用其他组 Route。

### 4.3 禁止跨组降级

选中组 Route 后，以下情况均不得改走其他组或默认 Route：

- 所有候选因 Model、Provider、Channel 或 ChannelModel 禁用而不可用；
- 没有支持请求输入模态的候选；
- 输出上限不符合所选 ProviderModel；
- 渠道凭证不可用；
- 上游超时、限流、拒绝、不可用或响应协议异常；
- SSE 已开始输出后发生异常。

禁用整条组 Route 会使它退出匹配，后续请求重新按优先级选择其他已授权组 Route 或默认 Route。管理端禁用确认必须说明这一影响。

快照必须保留“启用但当前候选为空”的组 Route 分配信息，防止快照构建把空 Route 丢弃后误用默认 Route。快照只保存 Route 作用域与候选，不保存用户成员关系、组模型授权或凭证。

## 5. 存储设计

### 5.1 Route

`route_assets` 增加：

```text
user_group_id UUID NULL REFERENCES groups(id)
priority      INTEGER NULL
```

使用 CHECK 保证默认/组作用域字段成对为空或必填，并增加 `(model_asset_id, user_group_id)` 与 `(model_asset_id, priority)` 查询索引。启用唯一性在现有资产全局写锁事务内复核，快照构建再次校验，避免依赖无法跨 `assets.disabled_at` 表达的普通唯一索引。

存量 Route 全部迁移为 `user_group_id = NULL, priority = NULL`，保持原默认路由行为。

### 5.2 调用归因

`message_calls` 增加可空字段：

- `matched_group_id`：实际命中的用户组；默认 Route 为空。
- `route_selection`：`api_key_group`、`group_priority` 或 `default`。
- `route_priority`：命中时的组 Route 优先级快照。

历史记录保持 `NULL`。日志与 Metrics 不增加用户组等高基数身份标签，不记录 Prompt、Secret、Token 哈希、Authorization 或凭证。

## 6. 管理 API 与公开契约

### 6.1 Route API

扩展现有 `/api/admin/v1/routes`：

- 创建和更新增加 `group_id`、`priority`。
- 列表支持 `model_id`、`group_id` 过滤，并返回可辨识的作用域摘要。
- 详情返回 `group_id`、组名称和 `priority`。
- 重复作用域或优先级返回 `409 asset_conflict`；非法组、跨租户或非法优先级返回明确的 4xx。
- 旧客户端创建时省略新字段表示默认 Route。
- 更新组 Route 时必须显式携带作用域；字段缺失不能静默改成默认 Route。
- 写操作仅 `platform_admin`，读权限沿用现有资产管理角色。

Route 创建/更新/禁用审计补充 `model_id`、`group_id`、`priority` 和候选 ID/权重，更新记录前后值；不得写入任何秘密。

### 6.2 API Key API

`POST /api/me/v1/api-keys` 增加可选 `route_group_id`：

- 用户只能选择自己当前所属的组，否则返回 403 或契约定义的无效请求错误。
- 创建响应与列表返回路由组 ID、名称及当前作用域状态。
- Secret 仍只在创建响应出现一次，不写浏览器持久化存储。
- 创建审计记录 Key ID、用户 ID、路由组 ID 和非秘密元数据。
- 暂不支持修改绑定；撤销语义保持不变。

### 6.3 数据面契约

`/v1/messages` 不增加组字段或 Header，响应和 SSE 继续恢复为逻辑模型名。`/v1/models` 只表达组模型授权与模型启用状态，绑定路由组的 API Key 只看到该组授权模型；目录不承诺 Route、凭证或上游连通性。

主要错误语义：

- 无有效组模型授权、绑组关系失效或绑定组无目标模型授权：403 `permission_error`。
- 已授权但没有匹配 Route 或默认 Route：503 `overloaded_error`，内部错误分类可区分 `route_not_assigned`。
- 选中 Route 无活动候选：503 `overloaded_error`，不回退。
- 选中 Route 的候选不支持所需模态：400 `invalid_request_error`，不回退。
- 凭证不可用及上游错误：沿用现有映射，不重放非幂等请求。
- Route 作用域或优先级冲突：管理 API 409 `asset_conflict`。

## 7. 管理后台与用户控制台

### 7.1 Route 管理

现有 Route 表单增加：默认/组路由类型、用户组、优先级、逻辑模型和现有 Provider → Channel → ChannelModel 候选编辑。列表支持按模型、组和状态筛选，并展示作用域、优先级与候选摘要。

### 7.2 用户组治理

`/admin/access` 在现有模型授权基础上展示组路由覆盖情况：组专属 Route、使用默认 Route、已授权未覆盖、已配置 Route 但缺少模型授权。组成员第一版只读，不新增本地手工归组。

### 7.3 API Key 页面

创建弹窗的“高级路由设置”允许选择“跟随我的用户组规则”或本人一个当前组。列表显示关联组和作用域异常状态；组关系失效时提示新建或撤销 Key，不能显示为会自动回退。

保存失败保留草稿，409 不自动覆盖，网络失败/503 不盲目重放。所有页面不暴露 Base URL、上游模型或凭证。

## 8. 最终调用链

控制面：

```text
Route/API Key HTTP API
→ Application 用例与角色校验
→ Domain 作用域、优先级和引用 invariant
→ PostgreSQL 写锁内复核
→ 业务定义 + 审计 + 必要的 snapshot revision 同事务提交
→ 提交后通知与周期快照刷新
```

数据面：

```text
POST /v1/messages
→ OIDC/API Key 双认证
→ 快照读取逻辑模型与定价
→ PostgreSQL 事务计算 authorized_groups + 原子预留
→ Domain 按 authorized_groups 选择组/默认 Route
→ 模态过滤与权重选择 ChannelModel
→ 解密所选 Channel 凭证
→ 单次 Provider 调用
→ 结算并保存 API Key、命中组、Route、Channel 与快照归因
```

## 9. 验收与测试

核心验收：

1. A、B 两组请求同一逻辑模型，稳定命中各自 Channel。
2. 多组用户命中结果只由显式优先级决定，不依赖 UUID 顺序。
3. A 组授权不能与 B 组渠道拼接使用。
4. 绑定 B 组的 Key 在 A 组优先级更高时仍只走 B；B 组无授权或成员关系失效时返回 403，不回退 A。
5. 组 Route 不可用时跨组调用次数为 0。
6. 未配置组 Route 的存量用户和存量 API Key 保持原默认 Route 行为。
7. 每次成功选路可以追溯 API Key、命中组、Route、Channel、ChannelModel 和快照修订号。
8. 数据面协议不变，客户端无法覆盖组路由。

测试层级：

- Domain：默认/组路由、多组优先级、重复作用域、重复优先级、空候选阻断、模态与权重。
- Application fake port：事务授权组传递、Key 绑组、预留释放、无跨组重试、调用归因。
- HTTP：旧 DTO 兼容、组 Route CRUD、冲突与角色、Key 创建/列表、秘密不泄漏。
- Web：作用域表单、Key 组选择、错误保留草稿、失效状态与权限。
- PostgreSQL 18：存量迁移、事务与并发唯一性、撤组/撤授权、Key 绑组、调用字段持久化。

实施后运行 `make api-generate` 并审查生成差异，再运行 `make verify-all`。涉及 SQL 与迁移，必须使用隔离 PostgreSQL 18 显式运行 `make test-postgres`；普通 `make verify` 或 ignored 测试不能计作数据库验证通过。

## 10. 实施与验证结果

已于 2026-12-22 完成上述 Route 组作用域、事务授权组传递、API Key 可选单组绑定、管理 API、Web 配置与覆盖视图、审计和调用归因实现。补充了模型目录的 Key 绑组过滤、Route 详情组名、默认 Route 孤立优先级拒绝，以及响应优先级范围约束。

最终实际验证：

- `make api-generate` 与 `make api-check`：通过。
- `make verify-all`：通过；Rust 单元测试 218 项通过，公开路由集成测试全部通过，Web 32 个测试文件共 190 项测试通过，生产构建成功。
- 隔离 PostgreSQL 18 `make test-postgres`：17 项全部通过，覆盖迁移、组作用域与优先级、事务授权、Key 绑组、撤组/撤授权和调用归因。
- 独立静态审查未发现阻断或高风险越权/跨组回退问题；审查指出的契约与展示问题已修正并复测。

未进行真实公网 Provider 或浏览器连接真实后端的联调。本地组创建、成员维护及组内模型/渠道管理见[本地分组管理设计](group-management.md)；IdP 组仍只读，未实现组共享 Key、自动跨组降级或物理删组。
