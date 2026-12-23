# 天启 AI 网关架构与 AI 编码规范

> 文档状态：实施规范
> 版本：v1.0
> 日期：2026-12-12
> 适用范围：本仓库全部 Rust crate、HTTP/CLI 适配代码，以及与后端契约直接相关的前端代码
> 架构基线：[总体设计](../rust-ai-gateway-design.md)、[可行性评估](feasibility-assessment.md)
> 参考思想：[Alibaba COLA](https://github.com/alibaba/COLA)，包括 COLA v5 的轻量级分层思路；本工程不引入 Java COLA 组件

本文同时服务人类评审和 AI 编码代理。它不是产品能力清单，也不要求为套用架构而一次性重构现有代码。本文中的目录若标注为“目标结构”，只有承载真实代码时才创建。

## 0. AI 快速约束

开始编码前，AI 必须先阅读本节、现有 `README.md` 和拟修改模块；涉及认证、授权、MCP、流式转发、存储或写操作时，还必须阅读总体设计对应章节。

### 0.1 十条不可违反的规则

1. **依赖必须朝向业务核心**：`start → adapter → application → domain`；出站基础设施实现内部定义的端口，内部层不得反向依赖基础设施。
2. **先定位真实调用链，再改代码**：不得只按文件名猜测，不得把规划文档中的能力当作已实现能力。
3. **模块优先，crate 后置**：不得为了复制 Java COLA 的 Maven 模块而立即为每层创建 crate。
4. **协议模型、应用输入输出、领域模型、持久化记录不得混用**：不得把 Axum `Json`、HTTP 状态码、SQLx Row 或 Provider 响应传入领域层。
5. **端口由调用方定义**：trait 放在使用它的 `application` 或 `domain` 模块，不得集中放入基础设施层，也不得为每个 struct 机械增加 trait。
6. **组合只在入口发生**：具体数据库、HTTP Client、Provider、KMS 等实现由 `main.rs` / `app.rs` 组装；Handler 和领域对象不得自行构建它们。
7. **异步资源必须有界**：不得持锁跨 `.await`，不得按请求无界 `tokio::spawn`，不得为每个请求新建连接池，不得无界缓冲 SSE/MCP 数据。
8. **安全边界不得被架构重构削弱**：默认拒绝；认证与授权分离；禁止任意 URL 转发；发现过滤不能代替调用授权；写调用超时不得盲目重试。
9. **测试必须匹配变更层**：领域规则测试不启动 HTTP/数据库，应用用例用 fake port，适配器测试验证真实协议映射，路由测试验证公开契约。
10. **不得伪造完成状态**：占位命令必须失败退出；未运行的检查必须标注“未运行”；未实现能力不得写入成功响应、README 当前能力或测试断言。

### 0.2 当前代码事实

截至本文日期，以下事实优先于任何目标结构示意：

- workspace 只有 `tianqi-gateway` 与 `tianqi-cli` 两个显式成员，默认成员是 `tianqi-gateway`；两个 crate 当前彼此独立，CLI 不调用 gateway。
- 技术基线为 Rust 2024、Rust 1.95.0、Tokio、Axum；PostgreSQL 18 及以上作为权威业务存储；workspace 禁止 `unsafe_code`。
- package 名为 `tianqi-gateway`，Rust crate 路径为 `tianqi_gateway`，网关二进制使用 package 默认名；CLI package 为 `tianqi-cli`，二进制名为 `tq`。
- 网关已有服务信息、`healthz`、`readyz`、请求 ID、基础 Trace、panic 隔离和优雅停机。
- 网关使用 `tracing` 输出结构化日志；`logging.format` 支持 `pretty` 与 `json`，缺省为 `pretty`。每个 HTTP 请求产生一条完成事件，包含请求 ID、方法、匹配路由模板、状态码和耗时，默认不采集原始 URL 查询参数或请求/响应内容。
- 网关使用 `utoipa` 生成服务自身的 OpenAPI 文档；`docs.enabled=true` 时挂载 `/docs` 与 `/api-docs/openapi.json`，关闭时这些路径返回 404。`web/openapi.json` 和 `web/src/shared/api/generated.ts` 是受校验的生成契约。
- `healthz` 始终只表示进程存活；生产组合根在启动时加载完整资产快照，`readyz` 同时检查停机状态和快照是否存在且未超过配置的陈旧阈值，不检查 Provider 上游。无快照或快照陈旧时失败关闭。
- 管理 API 包含 overview、用户列表/详情、用户状态/角色更新、审计查询，以及模型/Provider/渠道（Channel）/路由资产的分页、详情、创建/编辑直接保存、禁用和本实例快照状态；渠道另有按当前已启用渠道及其 Provider 连接和渠道启用凭证执行的受控模型发现，并可管理多条凭证。`/api/admin/v1/**` 统一要求 PostgreSQL 服务端会话，任一固定管理角色才可进入管理面，用户管理、资产写操作、凭证写操作和模型发现要求 `platform_admin`，审计查询允许 `platform_admin` 或 `auditor`，资产读操作和凭证列表允许任一管理角色。匿名返回 JSON 401，已认证未授权返回 403，未注册管理路由使用 JSON 错误信封，普通未注册路由和 panic 不能据此推断为相同错误格式。
- Dex OIDC Authorization Code + S256 PKCE 已接入；ID Token 固定 RS256，并校验签名、`iss`、`aud`、`exp` 与 nonce。登录事务短时且一次性，并以独立预登录 Cookie 绑定浏览器；回调同时匹配 state 与该 Cookie 的哈希。当前会话和预登录 Cookie 为 `tianqi_session`、`tianqi_login`，更名前的 `tianqu_session`、`tianqu_login` 继续兼容。会话 Cookie 为 HttpOnly/SameSite=Lax，生产必须 Secure；数据库只保存会话 Token 的 SHA-256 哈希。用户禁用、角色变化、最后管理员保护、会话撤销和审计在 PostgreSQL 事务中完成。非回环部署必须通过受控 secret 文件提供数据库 URL 与 Dex client secret。
- 启用后的 `/docs` 与 `/api-docs/openapi.json` 也要求管理会话；探针保持匿名。当前明确采用仅本地登出，不把原始 ID Token 以 `id_token_hint` 放入 URL；Dex/上游 IdP 会话由其自身管理。
- `tianqi-cli` 的 `quota show` 和 `admin recharge` 仍是失败退出的占位命令；CLI 尚未接入网关，后端余额单位为 micro（10⁻⁶ 主单位），调额契约是 `currency + delta_micros`。
- 服务只从启动时当前目录的 `config.toml` 读取配置，不自动读取示例文件，也不读取 `.env` 或 `TIANQI_*` 环境变量。实际启动需要 `database` 与 `auth` 配置，缺失会在监听前失败，不存在匿名管理面回退。
- 模型、Provider、渠道和路由资产已使用 PostgreSQL 关系表保存每个资产的一份当前定义，支持创建、编辑直接保存生效、禁用和审计；资产定义或生命周期变更与审计同事务提交，不再存在资产版本、版本差异、发布/人工审核状态、遗留草稿或全局 release。只有模型 ID 可以在编辑时修改并带可选模型名称和必填定价（币种与四档 micro / 每百万 Token 单价，输出单价必须大于 0），模型定义不保存能力标记；Provider 保存唯一协议、固定 Base URL、显示名称和供应商模型目录，不保存 API Key 或凭证状态；渠道保存 Provider 引用、账号/套餐标签和渠道模型目录，不单独保存连接。每个模型支持一条默认路由和多条用户组路由，组路由保存非空组引用及 `1..=10000` 的显式优先级；路由候选绑定渠道及渠道模型，渠道模型引用 Provider 的 `provider_model_id` 并保存实际上游模型名；路由保存要求组、Model、渠道、Provider 和渠道模型引用有效、同租户且定义一致，同作用域或同模型优先级冲突返回 `asset_conflict`，删除被渠道模型引用的 ProviderModel 返回 `provider_model_in_use`，删除或禁用被启用路由引用的 ChannelModel 返回 `channel_model_in_use`。渠道可保存多条由全局主密钥加密的凭证，新凭证使用 `tianqi` v2 AEAD 绑定渠道名、标签和 Origin，更名前的 `tianqu` v1/v2 密文保留兼容解密；KMS/Vault 托管主密钥仍由后续 Issue 实现。
- 迁移 `20261217000007_channels.sql` 为每个存量 Provider 创建同名默认渠道，复制供应商模型为渠道模型、迁移路由候选，并将 `provider_credentials` 密文原样复制为默认渠道下 `label='default'`、`aad_version=1` 的凭证；迁移不执行离线解密重绑，旧绑定由 v1 解密路径继续支持。
- 迁移 `20261217000009_provider_connections.sql` 将既有渠道协议和 Base URL 归并到 Provider；同一 Provider 连接冲突或没有渠道可确定连接时失败，不发明默认值或改写凭证。渠道模型的渠道外键改为单列引用，以支持事务内 Provider 切换和稳定 ChannelModel 身份重绑。
- 渠道可以修改 `provider_id`，同一次事务必须把保留的 `channel_model_id` 重绑到新 Provider 的 `provider_model_id`，使既有路由候选继续引用稳定身份；未切换 Provider 时该模型绑定不可修改。`route_candidates.channel_model_id` 使用 `ON DELETE SET NULL`。应用层拒绝删除仍被已启用路由引用的 ChannelModel；仅被禁用路由引用时允许删除并将对应绑定置为 NULL，路由在重新编辑或启用前必须重新绑定。Provider Origin 变化会检查其全部渠道的启用凭证，渠道切换至不同 Origin 的 Provider 也执行同等检查。
- 迁移 `20261223000015_group_management.sql` 将用户组区分为 `idp` / `local` 来源并把名称唯一键调整为 `(tenant_id, source, name)`；OIDC 登录只重建 IdP 组成员，保留本地成员。管理 API 支持本地组创建、改名、空组删除和成员全量替换，删除前检查成员、授权、Route、API Key、MCP 策略和 Messages 归因引用，IdP 组写操作拒绝。
- 本地资产快照通过 `READ ONLY REPEATABLE READ` 全量加载，完整校验后原子替换；进程内 watch 通知只加速刷新，周期全量校准保证通知丢失后的收敛。上一良好快照在数据库故障时保留，超过配置的陈旧阈值后失败关闭。每个逻辑模型可以有一条默认 Route 和多条用户组 Route；快照在渠道或 Provider 禁用时排除对应候选，但保留启用空候选组 Route 以阻断默认回退。路由选择按事务确认的授权组与显式优先级返回唯一渠道、渠道模型、命中组、选择原因、有效限制和实际 `upstream_model` 领域执行目标，供 Messages 数据面使用；凭证和用户成员关系不在快照中。
- 管理后台 `/admin/assets` 已提供模型、Provider、渠道、路由标签页的列表、详情、直接编辑保存、禁用和当前实例快照状态；渠道详情提供凭证列表及新增/轮换/禁用，渠道表单支持已保存渠道的模型发现，路由表单支持默认/用户组作用域、显式优先级和 Provider → 渠道 → 渠道模型级联选择。`/admin/access` 提供租户 API Key 策略、用户组模型全量授权和组路由覆盖状态；`/admin/groups` 提供本地组创建、改名、空组删除和成员全量维护，IdP 组只读，组详情可维护模型授权与按模型渠道路由；用户详情提供用户级策略和 `currency + delta_micros` 幂等余额调整；`/admin/usage` 提供按用户/模型的实时用量汇总、UTC+8 趋势和分页榜单，用户详情支持按需加载统计与调用明细；无管理角色的 active 用户进入 `/console/models`，可查看本人已授权逻辑模型、创建/撤销访问密钥并查询 CNY/USD 余额、Token 汇总、小时/自然日趋势和按模型分布，创建 Key 时可选绑定本人一个路由组；`/console/usage` 以 Token/费用双柱图联动展示用量，默认今日按小时并每 30 秒准实时刷新，页面后台暂停。写按钮由角色控制展示但服务端授权仍为最终边界；左侧导航按运行观测、模型接入、MCP 接入、系统管理分组，桌面折叠 64px。
- `GET /v1/models` 已实现 Anthropic 兼容的数据面模型目录，复用 OIDC UserInfo 或受控自助 API Key 认证，只返回当前用户组已授权且启用的逻辑模型（`display_name` 取模型名称，未配置时回退为逻辑模型 ID），并支持有界游标分页；`POST /v1/messages` 已实现 Anthropic Messages 与 OpenAI Compatible 渠道（后者转换为 OpenAI Chat Completions）的文本、用户 base64 图片与工具调用非流式/SSE 转发，Anthropic Messages 渠道还支持 enabled/disabled Extended Thinking、签名 thinking/redacted_thinking 响应与历史回放，OpenAI Compatible 渠道对 thinking 请求和历史块明确拒绝，按 ProviderModel 输入模态过滤路由候选，以 PostgreSQL 用户组关系逐模型授权并在同一事务返回授权组集合，按授权组/API Key 可选绑组选择默认或用户组 Route，选中后不跨组降级，再按模型定价币种（CNY/USD）的货币余额预留/结算并保存调用、命中组与账本流水。当前契约和边界见 `docs/messages.md`，设计见 `docs/group-routing.md`。多凭证运行时调度与冷却、自动对账、Casbin、Redis、KMS/Vault 和 OpenTelemetry 导出仍尚未实现；SCIM、`tenant_admin` 与可配置角色集也不在本期现状内。旧 Provider 模型发现路径已移除；当前没有跨实例可靠通知或集中式快照节点注册表。
- MCP 只读 MVP 已实现：管理 REST API/固定 GET Operation、工具与不可变工具版本、服务与不可变 Release、完整组级策略 Release；`POST /mcp/{service}` 使用 `rmcp 3.16.0` 提供 Streamable HTTP 的 `initialize`、`tools/list`、`tools/call`。每个 HTTP 请求重新认证并检查当前策略的服务使用授权，每次 `tools/call` 重新检查确切工具版本级的 `tool.invoke`，默认拒绝且显式拒绝优先；`tools/list` 过滤不替代调用授权。当前只支持无凭证的上游 GET Operation、JSON Schema 安全子集、固定 Base URL/Path/Query 映射、禁用重定向/代理、受控 DNS、超时和有界响应；执行记录不保存参数或输出。MCP 管理 API 与策略发布已接入 OpenAPI 和审计；管理后台 `/admin/mcp` 提供 REST API、工具、服务与策略页签（管理角色可读，写操作仅 `platform_admin`），当前没有执行记录查询、上游凭证引用、写工具/审批/幂等/对账、OpenAPI 导入、用户 human/digital 类型、AgentRef、ABAC 参数条件、配额/限流/并发隔离、远程 MCP 聚合或跨节点会话恢复。当前契约和边界见 `docs/mcp.md`。多凭证运行时调度与冷却、自动对账、Casbin、Redis、KMS/Vault 和 OpenTelemetry 导出仍尚未实现；SCIM、`tenant_admin` 与可配置角色集也不在本期现状内。旧 Provider 模型发现路径已移除；当前没有跨实例可靠通知或集中式快照节点注册表。

新增代码不得擅自改变这些行为。需求确实要求改变时，应同步修改调用方、测试、README、示例配置和本文相关事实。

平台托管型多租户的当前契约见 `docs/tenants.md`：租户生命周期和身份预绑定仅由 `platform_admin` 操作；存量数据留在 `default`，新身份可通过 `(issuer, subject)` 预绑定入租，未绑定身份保持 default JIT 兼容。`User.tenant` 是不可变 slug，也是数据面快照分区键；快照登记空租户，Messages/MCP 使用认证主体的租户解析模型、服务和策略，绝不回退其他租户。禁用租户在事务中撤销会话，认证与 Messages 预留再次检查租户状态。调用、账本、调额和 MCP 执行记录固化 `tenant_id`，管理审计按目标资源归属记录。

## 1. 从 Java COLA 到 Rust 的映射

COLA 对本工程的价值是**业务与技术分离、依赖倒置、用例编排和可落地约束**，而不是 Java 包名、注解或 Spring Bean 的复制。

| COLA 概念 | 本工程对应物 | 核心职责 |
|---|---|---|
| `start` | `main.rs`、`app.rs`、`config.rs`、`telemetry.rs` | 启动、配置、具体依赖组装、生命周期 |
| Driving Adapter | `adapter::inbound::*` | HTTP/CLI 协议解析、校验、响应和错误映射 |
| Application | `application::*` | 用例编排、事务边界、权限/配额顺序、端口调用 |
| Domain | `domain::*` | 业务实体、值对象、业务不变量（invariant）、领域规则和领域错误 |
| Domain/Application Gateway | 调用方模块内的 `port.rs` | 用 Rust trait 表达出站依赖 |
| Driven Adapter / Infrastructure | `adapter::outbound::*` | PostgreSQL、Redis、Provider、REST、KMS 等技术实现 |
| Client API/DTO | 按需新增的 `tianqi-client` crate | 给其他 Rust 调用方使用的稳定契约；不是当前必需模块 |
| COLA 扩展点 | trait、泛型、`Arc<dyn Trait>`、闭集 enum、显式 registry | 编译期或运行期多态，不使用 Java 注解和反射 |

本文采用以下语义：

- **必须 / 不得**：强制规则，违反即需要修改或有明确评审记录。
- **应 / 不应**：默认规则，偏离需说明理由。
- **可**：可选策略，不代表已经实施。

## 2. 当前结构与渐进目标

### 2.1 当前分层归因

| 当前路径 | 架构归因 | 注意事项 |
|---|---|---|
| `crates/tianqi-gateway/src/main.rs` | start / composition root | 只做配置、遥测和应用启动 |
| `app.rs` | start | 负责监听、HTTP 装配和优雅停机 |
| `adapter/inbound/http/router.rs` | inbound HTTP adapter 聚合 | 只负责根路由、文档开关和通用中间件 |
| `adapter/inbound/http/system.rs` | 系统入口 Handler/DTO | 服务信息、存活和就绪探针，不含业务用例 |
| `adapter/inbound/http/openapi.rs` | inbound HTTP 契约聚合 | 只聚合服务自身 API；不同于后续作为资产导入的第三方 OpenAPI |
| `adapter/inbound/http/control/` | 管理面入站适配器 | DTO、错误、Handler 和子路由；Serde/utoipa 不进入 Application |
| `application/control/overview.rs` | application query | 接收服务元数据和 ready，返回 `OverviewView`，不依赖 HTTP 或 `AppState` |
| `domain/identity.rs` | domain | 用户、Principal、固定管理角色与最后平台管理员 invariant，不依赖 Web/DB/Tokio |
| `domain/tenant.rs` | domain | 租户名称、不可变 slug、描述和 active/disabled 状态的纯校验 |
| `domain/asset.rs` + `domain/snapshot.rs` | domain | 模型、Provider、渠道和路由当前定义、默认/用户组作用域、启用状态、引用/优先级/权重/目标 invariant、完整快照与按授权组的渠道模型权重选择 |
| `domain/mcp.rs` + `domain/policy.rs` + `domain/execution.rs` | domain | REST Operation/工具版本/服务 Release 定义、Schema 子集与固定映射、组级默认拒绝策略、工具版本级授权和 MCP 执行状态 |
| `application/asset/` | application use case + port | 资产/凭证直接保存与禁用事务、渠道模型发现、通知、凭证/上游/目标验证 Port 和快照刷新 |
| `application/mcp/` | application use case + port | REST API/工具/服务/策略发布、发现与调用编排、执行记录与固定 REST 执行 Port |
| `application/identity/` | application use case + port | OIDC 登录、会话认证、用户/角色/审计、租户生命周期与身份预绑定用例；Port 由消费方定义 |
| `adapter/inbound/http/auth/` | inbound HTTP adapter | 登录/回调/登出、Cookie、认证中间件和写请求同源校验 |
| `adapter/inbound/http/mcp/` | inbound MCP adapter | Streamable HTTP 会话、数据面认证中间件、MCP 错误映射和工具结果协议转换 |
| `adapter/outbound/oidc.rs` | outbound OIDC adapter | Dex Discovery、PKCE、Token 协议防腐与 RS256 验证 |
| `adapter/outbound/rest.rs` | outbound REST adapter | 只执行固定 GET Operation；受控 DNS、禁用重定向/代理、超时和有界响应 |
| `adapter/outbound/postgres/` + `migrations/` | outbound PostgreSQL adapter | SQL、Row 映射、事务、会话撤销、资产/渠道凭证/MCP 版本与策略/执行记录/修订号和审计持久化，含存量迁移 |
| `adapter/outbound/provider_target.rs` | outbound target validator | Provider 保存、渠道引用和全量校准执行有界 DNS/IP 检查；发现 Client 复用同一地址策略 |
| `adapter/outbound/credential.rs` + `provider/model_discovery.rs` | outbound credential/provider adapter | 主密钥 AEAD 加解密（v2 渠道绑定、兼容 v1 旧绑定）、按渠道解析数据库凭证、共享 Client、连接时地址校验、固定发现协议与有界响应 |
| `state.rs` | 进程运行态与部署侧元数据 | 显式保存认证/用户/资产应用服务与不可变快照句柄，不是无边界全局容器 |
| `tianqi-cli/src/commands/` | CLI adapter 占位分发 | 不得在占位命令中伪造额度或充值结果 |

当前真实调用链只有以下几条；不得从中脑补 Repository、认证或 Provider：

```text
启动：main → AppConfig::load → telemetry::init → app::run → PostgreSQL migrate + 初始完整快照 → 有界刷新 worker + build_router_with_docs → axum::serve
概览：认证/管理角色中间件 → HTTP Handler → application::control::get_overview(ServiceMetadata, ready) → OverviewView → OverviewResponse
资产保存：认证/同源中间件 → AssetService → Provider 目标 DNS 预检 → AssetWriteTransaction 锁内复核 Domain/引用/启用状态/权重与 Origin 凭证约束 → 当前定义/生命周期 + 审计单事务提交并递增快照修订号（Channel 发现新增项可选同事务追加 Provider 目录）→ 有界通知
渠道模型发现：认证/同源中间件 → DiscoverChannelModels → 当前已启用渠道、Provider 与限流检查 → 目标复核 + 数据库 CredentialResolver（首个启用凭证）→ 固定协议 ChannelModelDiscovery → 渠道和 Provider 定义复核 + PostgreSQL `channel.model_discovery` 审计
凭证操作：认证/同源中间件 → AssetService → 标签/密钥与当前 Provider Origin 校验 → v2 AEAD 加密 → 锁内复核渠道和 Provider 未变化 → 凭证写入/轮换/禁用 + `channel.credential.*` 审计 + 快照修订号递增事务提交 → 有界通知
快照刷新：通知或周期 tick → AssetSnapshotStore::load_snapshot（只读 Repeatable Read）→ DNS/IP + Domain 完整校验 → 原子替换上一良好快照；失败保留并计算陈旧时间
数据面模型目录：GET /v1/models → OIDC UserInfo 或受控 API Key → GovernanceService 查询当前用户组已授权且启用的逻辑模型 → 有界游标分页 → Anthropic Models List DTO
Messages：POST /v1/messages → OIDC UserInfo 或受控 API Key（可绑定一个路由组）→ 快照逻辑模型 → 用户组授权并返回授权组集合 + PostgreSQL 原子余额预留 → 按授权组/绑组选择默认或组 Route → 按输入模态过滤并权重选择 ChannelModel（不跨组回退）→ 解密渠道凭证 → 按协议分发到固定 Anthropic Messages 或 OpenAI Chat Completions 上游 operation（文本、base64 图片与工具块；OpenAI 转换在出站适配器完成）→ 非流式/SSE → 同事务结算与用量/命中组流水
MCP 控制面：认证/同源中间件 → McpControlService → Domain/引用与不可变规则 → PostgreSQL 单事务（REST/Operation、工具版本、服务 Release、策略 Release、审计和快照修订号）→ 有界通知
MCP 数据面：POST /mcp/{service} → OIDC/API Key 认证 + 当前策略 service.use → rmcp 会话 → 每次 tools/call 重新检查 service.use/tool.invoke 与工具版本 → Schema 子集校验 → 固定 GET REST 映射 → 受控 DNS/无重定向执行 → 执行记录与 MCP 结果
自助与治理：active 会话（自助）或管理角色 → ApiKeyService / GovernanceService → PostgreSQL 授权模型/策略/CNY 与 USD 余额/用量查询，以及策略、授权、余额写入与审计
登录：GET /auth/login → AuthService → OidcProvider + AuthStore → 一次性登录事务 → Dex 302
回调：GET /auth/callback → 原子消费 state → Dex code+PKCE 交换 → ID Token 验证 → PostgreSQL JIT/bootstrap + 会话 + 审计事务 → Set-Cookie + 站内 303
用户更新：认证/同源中间件 → DirectoryService → Domain invariant → UserUpdateTransaction → 状态/角色 + 会话撤销 + 审计同事务提交
租户管理：认证/同源中间件 → TenantService → Tenant Domain 与授权 → PostgreSQL 单事务（租户、MCP 空策略、身份绑定或会话撤销 + 目标租户审计）
停机：Ctrl-C/SIGTERM → AppState::begin_shutdown → ready=false → 等待在途请求并停止快照刷新 worker
CLI：Cli::parse → commands::execute → 对应占位分支 → stderr + ExitCode::FAILURE
存量迁移：migrate → 20261217000007_channels.sql 派生默认渠道并迁移旧凭证 → 20261217000009_provider_connections.sql 归并 Provider 单连接并解除渠道模型对旧 Provider 的复合外键锁定
```

`OverviewResponse` 由 inbound adapter 通过 `From<OverviewView>` 显式构造。`lib.rs` 中保留的 `router`、`openapi` 和 `control::router` 只是公开 facade re-export，实际实现只有 `adapter::inbound::http` 这一份。

### 2.2 目标模块结构

新增完整业务能力时采用以下结构。**这是一张按需生长的地图，不是要求一次性创建的空目录。**

```text
crates/tianqi-gateway/
├── src/
│   ├── main.rs                     # 唯一进程入口；只允许薄启动
│   ├── lib.rs                      # 库入口；仅公开必要的 facade
│   ├── app.rs                      # 组装、监听、生命周期、停机
│   ├── config.rs                   # 启动配置反序列化与校验
│   ├── state.rs                    # 就绪状态、共享服务句柄、快照句柄
│   ├── telemetry.rs                # 进程级 tracing/未来 OTel 初始化
│   │
│   ├── domain/                     # 不依赖 Web、DB、RPC、Tokio
│   │   ├── asset/                  # ModelAsset、RestApiAsset、ToolBinding 等
│   │   │   ├── mod.rs
│   │   │   ├── model.rs
│   │   │   ├── error.rs
│   │   │   └── port.rs             # 仅当领域规则本身需要该端口
│   │   ├── policy/                 # Principal、授权输入、PolicyRelease 等
│   │   ├── execution/              # 执行状态、幂等、unknown outcome
│   │   ├── pricing.rs              # 币种、模型定价与预留/结算纯规则
│   │   └── quota/                  # 余额值对象与纯规则
│   │
│   ├── application/                # 一个文件围绕一个用例，而非围绕技术类型
│   │   ├── control/                # 概览、资产和策略管理用例
│   │   ├── authn/                  # 验证身份并构建可信 Principal
│   │   ├── authz/                  # 组织授权判定；不替代 domain::policy
│   │   ├── llm/                    # 模型调用、路由、流式响应编排
│   │   │   ├── mod.rs
│   │   │   ├── chat.rs
│   │   │   ├── dto.rs              # ChatCommand / ChatResult，不含 Serde HTTP 注解
│   │   │   ├── port.rs             # 本用例消费的 RouteProvider、ProviderClient 等
│   │   │   └── error.rs
│   │   ├── mcp/                    # tools/list、tools/call 等独立用例
│   │   ├── snapshot/               # 完整快照加载、校验、原子发布流程
│   │   └── audit/                  # 审计记录用例；不等同于日志中间件
│   │
│   └── adapter/
│       ├── inbound/
│       │   └── http/
│       │       ├── mod.rs
│       │       ├── router.rs       # 根路由和通用中间件聚合
│       │       ├── system.rs       # 服务信息与探针 Handler/DTO
│       │       ├── openapi.rs      # 服务自身 OpenAPI 聚合，不含业务规则
│       │       ├── control/
│       │       │   ├── router.rs
│       │       │   ├── dto.rs
│       │       │   ├── handler.rs
│       │       │   └── error.rs
│       │       ├── llm/
│       │       └── mcp/
│       └── outbound/
│           ├── postgres/           # Row、SQL、事务适配、端口实现
│           ├── redis/              # 可重建缓存、限流、通知
│           ├── provider/           # 各模型 Provider 协议实现
│           ├── rest/               # 已审核固定资产的 REST 执行器
│           └── kms/                # 凭证解析与加密，不暴露给内部层
└── tests/                          # 对外 HTTP/库 facade 的集成测试
```

简单模块可合并文件，例如 `domain/quota.rs` 或 `application/control/overview.rs`。只有出现多个独立职责时才拆目录；不得一个类型一个文件，也不得建立无所不包的 `common`、`utils`、`misc` 或 `base`。

### 2.3 模块迁移与兼容规则

为避免文档落地时产生两套架构，按以下方式渐进处理：

1. Gateway 基线的 overview、系统 HTTP 入口和 OpenAPI 已使用目标结构；后续修复直接修改新路径，不在 crate 根重建 `control/`、`router.rs` 或 `openapi.rs` 实现。
2. `lib.rs` 为现有库调用方保留的 facade 只能做 re-export，不得添加业务逻辑。需要调整公开 Rust 模块路径时，必须同步 facade 使用方和集成测试。
3. 新增 `llm`、`mcp` 等完整垂直能力时直接使用目标结构，不在 crate 根再建一套平行的 `handlers + services + repositories`。
4. 同一用例不得同时存在新旧两条 Handler/Service 调用链。迁移后删除旧实现并更新测试。
5. 任何迁移都必须保持 `/healthz`、`/readyz`、请求 ID、404 行为、OpenAPI 文档和现有错误信封的回归测试通过。

### 2.4 crate 拆分门槛

当前保持单 `tianqi-gateway` 库加二进制。只有满足至少一个真实条件时才新增 crate：

- 需要被另一个独立部署单元复用；
- 需要由 Cargo 强制阻止反向依赖；
- 独立编译、特性裁剪或发布边界带来明确收益；
- crate 的所有权和公开 API 已能稳定定义。

拆分时依赖方向必须保持：

```text
tianqi-client（可选，独立契约）
tianqi-domain
       ↑
tianqi-application
       ↑                 ↑
inbound adapters    tianqi-infrastructure
       ↑                 ↑
       └──── start / 部署 crate ────┘
```

箭头表示“依赖于”。部署 crate 可以同时依赖内部层和具体实现以完成组装，但其他 crate 不得依赖部署 crate。不要因为 CLI 与网关使用相似词汇就复制领域逻辑；CLI 应通过明确的应用入口或客户端契约复用能力。

新增或拆分 crate 时还必须同步处理：

- 根 `Cargo.toml` 使用显式 `members`，不是 `crates/*`；新 crate 必须加入 workspace，并按需决定是否加入 `default-members`。
- 每个 crate 都要显式继承所需的 `version/edition/rust-version/license/publish`，并通过 `[lints] workspace = true` 继承 `unsafe_code = "forbid"`。
- 当前服务名和版本使用 `env!("CARGO_PKG_NAME")` / `env!("CARGO_PKG_VERSION")`。把代码移到新 application/domain crate 后，这些宏会改为返回新 crate 的元数据；因此拆分时必须由组合根注入服务元数据，不能直接搬迁后沿用旧断言。
- 移动源码时检查 `include_str!("../../../config.example.toml")` 等相对路径；重命名 CLI 二进制时检查 `CARGO_BIN_EXE_tq`、进程测试和文档。
- 根目录无参数的 `cargo run` / `cargo test` 受 `default-members` 影响，不能代替本文要求的 `--workspace` 验证。

## 3. 依赖方向与模块可见性

### 3.1 标准调用链

```text
HTTP / CLI
    ↓
Inbound Adapter：反序列化、基础校验、身份请求上下文、协议映射
    ↓
Application Use Case：编排授权、配额、事务、领域规则和出站端口
    ↓
Domain：执行业务 invariant 和状态转换
    ↓
Application Result
    ↓
Inbound Adapter：状态码、DTO、错误信封、流式协议

Application / Domain Port
    ↑ 实现
Outbound Adapter：SQLx / Redis / reqwest / Provider / KMS
    ↑ 构造与注入
main.rs / app.rs
```

“授权 → 配额 → 路由 → 调用”等具体顺序属于用例设计，不得隐式散落在多个中间件和适配器中。跨用例的安全顺序还应与总体设计保持一致。

### 3.2 依赖矩阵

| 当前层 | 可依赖 | 禁止依赖 |
|---|---|---|
| `domain` | `std`、同层其他无环领域模块、必要的纯计算库 | `application`、任何 adapter、`axum`、`sqlx`、`reqwest`、`config`、具体凭证/存储类型 |
| `application` | `domain`、自身端口与输入输出、无环的其他应用服务 | inbound/outbound 具体实现、HTTP 状态码、SQL/Row、Provider SDK 类型 |
| inbound adapter | application 公开 API、契约 DTO、映射所需的领域类型 | outbound 具体实现、直接 SQL/Redis/上游 HTTP、绕过用例执行写操作 |
| outbound adapter | 所实现的端口及其参数/返回类型、技术 SDK | inbound adapter、start、在实现类中重新编排跨用例业务流程 |
| `start` | 所有需要组装的层 | 承载具体业务规则、变成另一个 Service 层 |
| `client`（可选） | 稳定契约所需的少量依赖 | application/domain 内部实现、数据库和 Web 框架 |

补充规则：

- Application Query 在没有 invariant 可保护时可不经过 Domain，但必须通过查询端口获取数据，不能因此让 Handler 或 Application 直接依赖 SQLx。
- Outbound Adapter 可以做协议防腐、技术重试和错误转换，不得擅自改变授权、资产定义/启用状态、审批或业务幂等语义。
- 同 crate 内的模块也不能循环依赖。能通过编译不代表依赖方向合理。
- `lib.rs` 只公开集成测试或其他 crate 必需的 facade。内部实现优先使用私有模块或 `pub(crate)`，禁止为了“以后可能用到”把所有模块设为 `pub`。
- 注意 Rust 的 lib/bin 是不同 crate：`main.rs` 只能访问库公开 API，因此通常只公开 `app::run`、配置和遥测入口，不公开内部领域实现。

## 4. 各层编码责任

### 4.1 Start：启动与组合根

`main.rs` / `app.rs` 必须负责：

- 加载并校验配置，尽早失败；
- 初始化遥测；
- 创建共享的 `reqwest::Client`、数据库 Pool、Redis 管理连接等具体资源（对应能力引入后）；
- 创建出站实现并注入应用用例；
- 构建只包含必要共享句柄的 `AppState`；
- 绑定端口、处理信号、停止接收请求并执行优雅停机。

不得在 Handler、Domain 或请求函数里读取全局配置、初始化全局 Client、建立连接池或隐式使用环境变量覆盖配置。

`AppState` 只保存请求间确实共享且需要内部可变性的内容，以及部署侧提供的不可变服务元数据，例如就绪状态、应用服务句柄和不可变快照句柄。它不得包含任意 `HashMap<String, ...>` 式服务定位器，也不得提供绕过 Application 的公共写方法。

当前 ready 标志并不代表依赖健康检查框架。接入必要策略、快照或存储后，必须根据总体设计重新定义就绪条件和失败关闭行为，同时更新探针测试；不得继续“启动即就绪”却声称依赖已经验证。

### 4.2 Inbound Adapter：协议适配

Handler 应按以下顺序保持薄层：

```text
提取受控输入 → 反序列化/格式校验 → 转换为 Command/Query
→ 调用一个 Application Use Case → 映射 Result/Error → 返回协议响应
```

具体要求：

- Axum extractor、Path/Query/Header、`Json<T>`、HTTP `StatusCode` 只出现在本层和 start 的通用中间件。
- DTO 使用 `XxxRequest` / `XxxResponse`，应用输入使用 `XxxCommand` / `XxxQuery`，两者通过显式 `From`/`TryFrom` 或映射函数转换。
- `utoipa::path` / `ToSchema` 等 HTTP 契约注解只放在 Handler/DTO 等入站适配类型上；OpenAPI 聚合模块只登记真实公开 API，不把 Application/Domain 类型变成文档 schema。
- DTO 的格式校验不能替代 Domain invariant；例如“字符串非空”属于输入校验，“该工具版本能否执行”属于领域/用例规则。
- Handler 不直接拼接上游 URL、选择 Provider 凭证、决定重试、更新配额或写审计流水。
- 认证中间件只构造可信身份上下文，不把业务授权决定隐藏在通用中间件中。
- 管理 API 的结构化错误沿用 `{"error":{"code":"...","message":"..."}}` 信封；新增错误码采用稳定、可机读的 `snake_case`。当前只有管理路由 fallback 的 `not_found` 已确定实现，不得据此宣称所有普通 404、panic 或未来业务错误都已统一。
- 对外错误不泄露 SQL、凭证、内部 URL、上游响应头或完整错误链；诊断细节进入受控日志。
- 未实现路由不得“暂时转发试试”。未注册路径继续返回 404。

### 4.3 Application：用例与事务边界

一个 Application 用例对应一个可描述的业务动作或查询，例如 `GetOverview`、`InvokeTool`、`ChatCompletion`、`PublishAsset`。

它负责：

- 定义 Command/Query、Result/View 和用例错误；
- 编排认证后的授权、参数规范化、配额、资产解析、执行和审计；
- 调用 Domain 保护业务规则；
- 定义事务边界和跨步骤失败语义；
- 通过端口访问外部资源，不关心端口由 PostgreSQL、Redis 还是 HTTP 实现。

它不负责：

- 生成 HTTP 响应或感知 CLI `ExitCode`；
- 在字符串错误中传递所有失败语义；
- 为每个技术调用添加无意义的一层转发；
- 把多个无关业务用例塞进 `CommonService`。

无外部依赖的简单查询可使用函数；需要注入端口和共享配置时，使用小型 struct + `impl`。命名使用业务动作，不使用 `ServiceImpl`、`Manager` 或 `BizUtil`。

事务规则：

- 跨多个写入的一致性边界由 Application 明确控制，Repository 不得暗中开启跨用例大事务。
- 不把 `sqlx::Transaction` 泄漏为 Application 公共类型；通过端口/工作单元抽象或适配层受控回调实现。
- 不在数据库事务持锁期间等待上游 LLM/MCP HTTP 流。
- 审计、用量或发布事件需要可靠一致性时，按总体设计使用同事务记录、Outbox 等明确方案，不能依赖“提交后再尽力发一条”却声称可靠。

### 4.4 Domain：纯业务核心

Domain 应尽量同步、确定、可单元测试。适合放入：

- ID、版本、金额、风险等级等值对象及其构造校验；
- 资产保存/启用、策略生效、执行状态转换等 invariant；
- 不依赖 I/O 的路由筛选、权限组合和配额计算规则；
- 有业务含义的 `XxxError`。

不适合放入：

- Axum extractor、Serde API DTO、SQLx Row；
- Tokio runtime、定时器、Socket、文件路径加载；
- 具体 Casbin Enforcer、Provider Client、Redis Script；
- 仅为持久化或 JSON 序列化而添加的字段和默认值。

领域实体只在有身份和生命周期时引入。纯数据查询结果、一次性算法输入不必伪装成 Entity；Rust struct + 关联函数通常比“继承式领域基类”更合适。跨模块复用的值对象必须具有稳定业务语义，不能只因为字段相同就合并。

### 4.5 Port 与 Outbound Adapter：依赖倒置

端口命名使用能力角色，例如 `AssetRepository`、`PolicyAuthorizer`、`ProviderClient`、`ToolExecutor`、`CredentialResolver`，不加 Java 风格 `I` 前缀或 `Trait` 后缀。

端口设计规则：

- trait 定义在**消费它且需要反向依赖的最内层模块**。
- Application 编排所独有的端口放在 `application/<context>/port.rs`；Domain 规则直接需要的端口才放在 `domain/<context>/port.rs`。
- 方法参数和返回值使用内部类型，不能出现 SQLx、reqwest、rmcp 或某 Provider 的 SDK 类型。
- 端口只表达当前用例需要的最小能力，不设计包罗万象的 `Gateway`。
- 纯函数、不会被替换且没有外部副作用的逻辑不应强行抽象成 trait。
- 测试替换需求不是无限拆接口的理由；优先按真实外部边界切分。

具体实现命名同时体现技术与角色，例如 `PostgresAssetRepository`、`RedisRateLimiter`、`OpenAiProviderClient`。实现负责：

- 技术连接、编码、协议和错误链；
- 内部模型与 Row/外部请求响应之间的双向转换；
- 受控超时、连接复用和明确可重试的技术错误；
- 将底层失败映射为端口约定的错误，不吞错、不默认成功。

### 4.6 Client：可选的稳定契约

当前不创建 `tianqi-client`。只有需要向其他 Rust 调用方发布 SDK/契约 crate 时才增加，并遵守：

- 只包含 API trait、DTO、错误契约和必要文档，不包含 Axum Handler、Domain 或基础设施实现。
- 不让客户端 DTO 反向成为服务端 Domain。
- 当前服务自身 API 已由 `utoipa` 生成 OpenAPI，`make api-generate` 导出 `web/openapi.json` 并通过 `openapi-typescript` 生成 `web/src/shared/api/generated.ts`。这两个生成文件不得手工编辑；业务前端应从生成类型建立别名或组合类型。
- 修改 Handler/DTO/OpenAPI 注解后必须运行 `make api-generate`，审查生成差异，并用 `make api-check` 验证运行时文档、导出文件和 TypeScript 类型一致。手工写的示例响应不能替代真实契约。
- 当前生成链只覆盖服务自身 HTTP API 与 TypeScript 类型，不等于已生成 Rust client，也不等于第三方 REST 资产的 OpenAPI 导入/转换能力已经实现。

## 5. Rust 专项规范

### 5.1 多态、所有权与依赖注入

按场景选择，不一律使用 `Arc<dyn Trait>`：

| 场景 | 首选方式 |
|---|---|
| 纯计算、生命周期短、无需替换 | 函数与泛型参数 |
| 编译期已知单一实现，追求静态分派 | 泛型 `T: Port` |
| 运行期选择多个 Provider/Adapter | `Arc<dyn Port + Send + Sync>` 或显式 registry |
| 固定且封闭的少量变体 | enum + `match`，避免无收益 trait 对象 |
| 跨请求共享只读配置/快照 | `Arc<T>`，配合明确的原子替换机制 |

Rust 原生 `async fn in trait` 与 trait object 的 `dyn` 兼容能力并不等价。需要动态异步端口时，应选择项目统一且经过验证的 boxed future 或 `async_trait` 方案；不得为通过编译随意删除 `Send` 约束，也不得只在一处悄悄引入不同风格。

所有权规则：

- 借用能表达时优先 `&T` / `&mut T`，`Arc` 只表示真实的共享所有权。
- 不得为消除借用检查器错误而机械 `.clone()`、扩大 `'static`、加 `Mutex` 或改为全局变量。
- 内部可变性必须有明确并发语义；不得默认 `Arc<Mutex<T>>` 包装一切。
- `unsafe` 被 workspace 禁止，不得通过局部允许绕过。

### 5.2 异步、流与取消

- 网络、数据库和 Redis I/O 使用 Tokio 异步生态；CPU 密集或阻塞工作按总体设计使用有界 `spawn_blocking` 或专用线程。
- 任何锁 guard 都必须在 `.await` 前释放；优先先取快照/克隆少量数据，再进入异步等待。
- Channel、队列、并发数和缓冲区必须有上限；使用 `Semaphore`、背压和超时控制资源。
- 不为每个 SSE event 无界创建任务；后台任务必须明确归属、取消和停机策略。
- 客户端断连应取消不再需要的上游流；不能把断连当成继续完整读取并缓存响应的理由。
- 区分连接、首字节、空闲和总时限。已经开始下游输出后，不得默认切换 Provider 拼接响应。
- 普通流式响应不得先缓存完整 Body；确需缓冲时必须写出大小上限和背压策略。

### 5.3 错误与结果

| 层 | 错误风格 | 示例语义 |
|---|---|---|
| Domain | 小而具体的业务 enum | 非法状态转换、工具禁用、配额不足 |
| Application | 用例错误 enum，保留授权/冲突/不可用/未知结果等区别 | `InvokeToolError`、`PublishAssetError` |
| Inbound Adapter | 将用例错误映射为 HTTP/MCP/CLI 契约 | 状态码、稳定错误码、非零退出码 |
| Outbound Adapter | 保留技术 source，再映射到端口错误 | 超时、连接失败、协议错误、上游拒绝 |
| Start | 启动期错误链和尽早失败 | 当前 `main` 的 boxed error 可接受 |

规则：

- 请求路径、领域规则和库代码不得使用 `unwrap()` / `expect()` 处理可失败输入；测试和已证明不可失败的启动不变量可按项目评审使用。
- 不用 `String` 或万能 `InternalError` 抹平授权拒绝、不存在、冲突、限流、上游超时等可处理差异。
- 不在内部层引入 HTTP 状态码，也不在适配层按错误字符串猜测状态码。
- 若引入 `thiserror` / `anyhow`，必须明确边界：具体错误用于 Domain/Application/Port，错误聚合只用于 start 或合适的适配层，并更新直接依赖与 lockfile。
- 非幂等上游写操作超时后必须表达 `unknown`/待对账状态，不能映射为可安全重试的普通失败。

### 5.4 配置与依赖

- 保持 `#[serde(deny_unknown_fields)]` 的显式配置风格；新增字段必须有校验、示例和测试。
- 当前仅加载 `./config.toml`。新增环境变量、热更新或 secret 来源属于独立需求，不能顺手改变。
- `docs.enabled` 默认关闭，本地示例为便于开发显式开启。管理认证边界尚未完成前，不得在不可信网络暴露 Swagger UI/OpenAPI 文档；文档开启也不得绕过任何 API 授权。
- `config.example.toml` 不得写入真实凭证；本地 `config.toml` 继续保持忽略。
- 新增第三方依赖前，先确认现有依赖能否完成，再说明许可证、维护状态、Tokio/TLS/feature 兼容性和安全问题。
- 依赖添加到实际使用它的 crate；workspace 内复用版本时可使用 workspace 依赖，但不得保留无用直接依赖。
- 日常验证使用 `--locked`。有意升级依赖时更新 `Cargo.lock` 并运行完整检查，不能只改 manifest 声称兼容。

## 6. 天启业务安全不变量

以下规则优先于“少写几层”“快速打通”或“让测试先通过”。详细理由和故障策略见总体设计。

### 6.1 身份、授权与租户

- 认证回答“是谁”，授权回答“能做什么”，两者必须分成独立用例/端口。
- 不信任客户端自报的 `x-user`、分组或租户；Principal 只能来自已验证身份和受控上下文。
- 默认拒绝；策略未加载、判定异常或必要快照过旧时失败关闭。
- Agent、用户、任务和下游权限取交集，不能因网关服务账号而扩大权限。
- `tools/list` 的可见性过滤与 `tools/call` 的执行授权是两个独立用例；每次调用都要重新授权。
- 工具级授权不替代数据行、字段或参数范围校验。

### 6.2 资产与上游

- 禁止实现 `rest.invoke(url, method, headers, body)` 形式的任意转发入口。
- 上游 Base URL、方法、路径映射、凭证解析结果、允许的 Header 和资产定义来自已登记启用的注册表，调用方不得覆盖。
- 新 Provider、REST 工具或协议变体必须进入显式 registry/映射，不接受请求中任意实现名或目标地址。
- 重定向、DNS/IP、端口和出站限制需要按 SSRF 威胁模型验证，不能只做字符串前缀检查。
- 凭证按最小权限解析和使用，不进入 Domain、资产定义、响应 DTO、Trace 标签或前端响应；仅允许通过显式只写凭证字段提交，并由服务端加密持久化。

### 6.3 快照、存储与写操作

- PostgreSQL 是权威业务数据；Redis 只存可重建或短时数据，不作为唯一权限、审计、幂等或账本副本。
- PostgreSQL 最低版本为 18，以利用内置 `uuidv7()` 函数生成时间有序的主键 ID。所有 `uuid PRIMARY KEY` 列统一使用 `DEFAULT uuidv7()`，应用侧 INSERT 省略 `id` 列；复合主键（如 `login_attempts.state_hash`）不受此约束。
- 热路径优先使用完整、不可变的本地快照；不得每请求重载全部资产和 Casbin 策略。
- 快照必须完整校验后原子替换；通知丢失仍能通过修订号检查和周期全量校准恢复。
- 高风险写操作必须明确授权、审批、幂等、执行记录、审计、超时对账和紧急撤权策略。
- 不因超时自动重放非幂等写操作；先记录 `unknown` 并查询对账。

### 6.4 遥测与日志

#### 组件、配置与输出

- Rust 日志统一使用 `tracing` 事件与 Span；`tracing-subscriber` 负责过滤和格式化，`tower-http::trace::TraceLayer` 负责通用 HTTP 请求上下文。不得在业务模块另建平行日志门面。
- 全局 Subscriber 只在组合根通过 `telemetry::init` 安装。Application/Domain 不创建 Subscriber，也不依赖具体输出目的地。
- `logging.filter` 使用 `EnvFilter` 表达式并在启动时校验；`logging.format` 仅支持 `pretty` 与 `json`，缺省为 `pretty`。未知值必须启动失败，配置变更暂不支持热更新。
- 本地开发使用人类可读的 `pretty`；机器采集使用每行一个事件的 `json`。进程统一写标准输出，文件轮转、采集、保留和访问控制由部署侧负责，应用内尚未实现文件 Appender。

#### HTTP 访问日志契约

- 每个请求只产生一条 `request completed` 完成事件；关闭默认请求开始事件及与 5xx 完成事件重复的默认失败事件。不得在 Handler、Service 和中间件对同一错误重复打印。
- 非 5xx 响应使用 `INFO`，5xx 响应使用 `ERROR`。业务授权失败不自动等同于服务内部错误；具体错误细节由所属适配器按安全规则记录。
- 完成事件必须包含 `status` 和整数毫秒字段 `latency_ms`；`http.request` Span 必须包含 `request_id`、`method` 和 `route`。JSON 中事件字段与 Span 上下文均应保留，不得只依赖不可检索的文本拼接。
- `route` 只能使用 Axum `MatchedPath` 路由模板；未匹配路由使用固定值 `unmatched`。不得回退记录原始 URL Path，避免把标识符或敏感路径段写入通用访问日志。
- `latency_ms` 只表示到响应产生为止的耗时。未来流式调用必须另行定义 TTFT、完整流持续时间、取消和结束事件，不得把首包耗时描述成完整流耗时。
- 请求 ID 可以进入日志和受控 Trace 上下文，但不得成为通用 Metrics 标签。

#### 业务日志与级别

- `INFO` 用于生命周期、请求完成和关键业务状态变化；`WARN` 用于可恢复异常、降级和重试；`ERROR` 用于不可恢复的内部失败；`DEBUG/TRACE` 只放默认关闭的诊断信息。
- 业务事件使用受控字段名，例如 `operation`、`provider`、`error_code`。字段值必须遵循所在模块的数据边界，不得为了排障把完整 DTO、Domain 对象或上游响应交给 `Debug` 整体输出。
- Domain 规则优先返回具体结果和错误类型，不为打印日志引入 Adapter/基础设施依赖；Application 可记录用例结果，Outbound Adapter 只记录经过脱敏的技术上下文。
- 普通日志不是业务审计、执行流水或账务记录，不能作为其唯一副本。

#### 安全、测试与演进

- 默认不记录请求体、响应体、Prompt、模型回复、工具参数/输出、Authorization、API Key、Cookie、其他凭证或 URL 查询参数。确需内容采集时必须另做开关、脱敏、加密、权限、访问审计和保留设计。
- Metrics 标签使用受控低基数字段；用户 ID、会话 ID、请求 ID 等不得作为通用指标标签。
- 日志测试必须覆盖格式配置、JSON 可解析性、必需字段、请求 ID 关联、客户端/服务端错误级别、单请求单完成事件，以及敏感 Header、Body 和 Query 不输出。
- 遥测故障不得改变授权结果，也不得成为业务审计或账目的唯一副本。
- OTel 导出是尚未实现的独立集成；后续通过 `tracing-opentelemetry` 与 Collector 演进时，不得把现有 `tracing` 描述成已经完成 OTel。

## 7. 命名与代码组织

- 模块和文件：`snake_case`；类型/trait：`UpperCamelCase`；错误：`XxxError`；端口实现：`技术 + 角色`。
- Handler 使用 `get_overview`、`invoke_tool` 等协议动作；Application 使用 `GetOverview`、`InvokeTool` 或用例函数名。
- 请求/响应使用 `XxxRequest` / `XxxResponse`；应用输入输出使用 `XxxCommand` / `XxxQuery` / `XxxResult`；数据库记录使用 `XxxRow` / `XxxRecord`。
- ID 和版本优先使用有语义的新类型，不在各层反复传递含义不明的 `String` / `u64`。
- `mod.rs` 只做模块组织和受控 re-export，不堆放业务实现。
- 不在多个模块复制同一转换函数；转换归拥有该边界的一侧，例如 HTTP DTO ↔ Command 在 inbound，Row ↔ Domain 在 outbound。
- 注释解释业务原因、安全边界和非显然取舍，不复述代码。文档中的“当前/已实现”必须可由代码和测试证明。

## 8. 测试规范

### 8.1 测试金字塔与落位

| 测试类型 | 主要位置 | 必须验证 | 不应依赖 |
|---|---|---|---|
| Domain 单元测试 | 对应 `domain` 文件内 `#[cfg(test)]` | invariant、边界值、状态转换、默认拒绝规则 | Tokio、Axum、数据库、网络 |
| Application 用例测试 | 对应 `application` 文件内或同模块测试 | 调用顺序、fake port、事务/失败语义、错误映射前语义 | 真实 Provider、真实 SQL、HTTP JSON |
| Outbound 契约测试 | adapter 测试模块或 `tests/` | 请求映射、响应防腐、超时、连接和错误转换 | Handler |
| HTTP 路由集成测试 | `crates/tianqi-gateway/tests/` | 状态码、JSON、请求 ID、404、认证/授权契约 | 私有领域实现细节 |
| CLI 进程测试 | `crates/tianqi-cli/tests/` | 参数、stdout/stderr、退出码、占位失败 | 内部私有函数 |
| 前端契约/组件测试 | `web/src` 对应测试 | 类型消费、成功/错误展示、交互 | 假定未实现后端能力 |

测试名描述行为和预期，例如 `placeholder_commands_never_report_success`，不只写 `test_success`。每个 bug 修复至少增加一个能复现原问题的回归测试。

### 8.2 必测业务边界

功能触及相应区域时，不得只测 happy path：

- 身份：错误签名、签发方、受众、过期 Token、伪造用户/租户。
- 授权：无策略、明确拒绝、跨租户、Agent 越权、参数条件、发现后手工调用。
- MCP：未知工具、Schema 绕过、工具禁用、版本变化、调用时重新授权。
- 流式：背压、客户端断连、空闲超时、上游中断、禁止无界缓冲和拼接降级。
- 写操作：重复请求、审批参数变化、超时 `unknown`、对账和禁止盲目重试。
- 快照/存储：半份快照、通知丢失、缓存未失效、连接耗尽、快照陈旧与恢复。
- 遥测：敏感字段不输出、标签低基数、导出故障不改变业务结果。

Mock/fake 只替代外部边界，不得通过预设“授权永远允许”来证明授权链路正确。

## 9. AI 标准变更流程

### 9.1 第一步：分类与取证

先阅读现有代码、测试和配置，再给变更分类：

| 变更 | 必查位置 |
|---|---|
| 新增/修改 HTTP API | 根路由、业务 router、DTO、Handler、Application、错误映射、OpenAPI 聚合、生成契约、路由测试、前端调用方 |
| 新增 Provider/上游 | Application Port、Outbound Adapter、资产 registry、组合根、超时/重试/安全测试 |
| 新增领域规则 | Domain、调用它的 Application、单元与负向测试 |
| 新增 PostgreSQL/Redis | Port、对应 Outbound Adapter、事务/一致性策略、配置、迁移或脚本、故障测试 |
| 新增 CLI 能力 | `cli.rs`、commands、复用的 Application/Client 契约、进程测试、README |
| 修改配置 | `config.rs`、`config.example.toml`、README、启动测试 |
| 修改日志/遥测 | `telemetry.rs`、HTTP Trace、业务埋点、敏感字段与格式测试、README、本文第 6.4 节 |
| 修改流式行为 | Application、Provider/REST adapter、取消/背压/超时路径、专项测试 |
| 纯重构 | 原调用链和全部公开契约测试；不得夹带行为变化 |

如果需求未指定业务规则、协议或存储语义，AI 应列出具体假设并先确认；不得自行发明金额单位、Token 格式、授权模型或上游地址。

### 9.2 第二步：先写最小变更设计

编码前用简短文字给出：

```text
变更类型：
公开契约是否变化：是/否（若是，列出兼容性）
调用链：入口 → Application → Domain/Port → Outbound
新增或修改的模块：
领域 invariant：
事务/授权/幂等/流式影响：无/有（具体说明）
错误映射：
测试与验证命令：
明确不做的事：
```

简单 bug 修复可以压缩，但不能省略调用链和测试。若找不到合理的模块落位，应先提出架构问题，而不是把代码放进 `utils` 或 `AppState`。

### 9.3 第三步：实现最小垂直切片

推荐顺序：

1. 先写/调整公开契约和失败测试；
2. 实现 Domain 纯规则；
3. 实现 Application 用例和最小 Port；
4. 实现 Inbound/Outbound Adapter；
5. 在组合根注入并连接路由/CLI；
6. 同步 OpenAPI/TypeScript 生成契约、前端类型、README、示例配置和总体设计引用；
7. 运行分层测试和完整验证，检查最终 diff。

不得创建没有调用方的空 Domain、空 Service、空 Repository 来“提前符合架构”。也不得在实现新能力时顺手格式化、重命名或重写无关模块。

### 9.4 第四步：AI 交付报告

每次代码交付至少报告：

```text
完成内容：
最终调用链：
修改的公开契约：
安全/兼容性影响：
测试新增或更新：
实际运行的命令及结果：
未运行的检查及原因：
仍未实现或需要人工确认的事项：
```

“应该能过”“代码看起来正确”不能替代实际结果。测试失败时必须区分本次回归与既有问题，并提供证据。

## 10. 代码落位速查与反例

| 要写的内容 | 正确位置 | 常见错误 |
|---|---|---|
| Axum 路由/extractor/JSON | inbound HTTP adapter | 在 Domain 中返回 `Json<T>` |
| 授权、配额、路由、调用的用例顺序 | Application | 分散在 Handler 和多个中间件里 |
| 工具版本可发布/可执行规则 | Domain | 只在 SQL 或前端按钮中限制 |
| Provider HTTP 请求和 SSE 解码 | outbound provider adapter | 在 Handler 直接调用 reqwest |
| 数据库 Row 与 SQL | outbound postgres adapter | Application 拼接 SQL |
| Repository/Provider trait | 使用它的 Application/Domain | 定义在 postgres/provider 实现里 |
| 具体实现创建和注入 | `main.rs` / `app.rs` | Handler 每请求创建 Client |
| DTO ↔ Command 映射 | inbound adapter | 让 Domain 直接复用带 Serde 注解的 HTTP DTO |
| Row ↔ Domain 映射 | outbound adapter | Domain 依赖 SQLx |
| 就绪状态和快照句柄 | `state.rs` | 用 `AppState` 当全局 Service Locator |
| CLI 参数和 ExitCode | `tianqi-cli` adapter | Application 直接打印并退出 |
| 可复用 Rust API 契约 | 按需的 `tianqi-client` | 让外部调用方依赖整个 gateway |
| 通用但只使用一次的“工具函数” | 留在所属模块 | 新建 `common/utils.rs` |

额外反例：

- **伪分层**：Handler → Service → Repository 都只是单行转发，却没有任何用例或边界价值。应合并无意义层次，而不是增加调用深度。
- **贫血模型 + 规则外溢**：所有 struct 都是 public fields，授权、状态转换和引用校验散落在适配器。应让拥有 invariant 的模块提供构造和转换方法。
- **接口泛滥**：每个 struct 都有同名 trait 和 `Impl`，没有第二个实现、外部边界或测试需要。应删除抽象。
- **查询穿透**：为了 CQRS“允许绕 Domain”，Handler 直接查询数据库。正确做法是通过 Application Query Port。
- **技术异常即业务结果**：把 reqwest 超时直接当成上游未执行。写操作必须保留未知结果语义。
- **占位成功**：空实现返回 200、空列表或 exit 0。必须显式未实现或拒绝。

## 11. 提交前检查清单

### 11.1 架构检查

- [ ] 我能画出从入口到 Domain/Port/Outbound 的最终调用链。
- [ ] 内部层没有依赖具体 Web、DB、Provider、KMS 类型。
- [ ] DTO、Command/Query、Domain、Row/Record 没有混用。
- [ ] Port 由消费方定义，具体实现只在组合根装配。
- [ ] 没有无意义的新 crate、trait、空目录或全局工具模块。
- [ ] `AppState` 没有演变为无边界容器，没有锁跨 `.await`。
- [ ] 现有公开路由、错误信封、CLI 退出码和配置行为保持兼容，或已明确完成迁移。

### 11.2 业务与安全检查

- [ ] 默认拒绝，认证与授权没有合并成一个模糊的“鉴权通过”。
- [ ] 工具发现没有替代调用授权，调用方不能覆盖上游目标或凭证。
- [ ] 写操作已处理幂等、超时未知、对账和重试边界。
- [ ] 流式路径已处理背压、取消、超时和资源上限。
- [ ] 日志、指标、错误响应不包含凭证或敏感内容。
- [ ] 未把 Redis 当权威存储，未把 OTel 当审计或账本。
- [ ] 未实现能力没有返回成功或被写成当前能力。

### 11.3 测试与文档检查

- [ ] 新 Domain 规则有纯单元测试，新 Application 用例有 fake port 测试。
- [ ] API/CLI 变更有公开契约测试，含失败路径。
- [ ] 前端类型、请求和组件测试已同步（若涉及管理 API）；OpenAPI/TypeScript 生成物已由命令更新且通过 `api-check`，没有手改生成文件。
- [ ] README、`config.example.toml` 和本文相关事实已同步（若涉及）。
- [ ] 已运行对应验证命令，最终结果与交付报告一致。

## 12. 验证命令

Rust 或 workspace 配置变更后，在仓库根目录运行：

```bash
make verify
```

它等价于依次执行：

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --locked
```

HTTP API 契约发生有意变更时，先重新生成并审查生成物：

```bash
make api-generate
make api-check
```

涉及 `web/`、OpenAPI 或管理 API 契约时，在依赖已安装的前提下运行：

```bash
make verify-all
```

`verify-all` 先执行 `api-check`，再执行 Rust `verify`、前端 `web-check` 和 `web-build`。只需前端检查时使用 `make web-check`，生产构建使用 `make web-build`。若环境缺少依赖或某项检查未运行，必须明确披露，不得将部分检查写成“全部通过”。

## 13. 文档维护与冲突处理

- 本文是编码落位和依赖边界的规范；总体设计负责产品、安全和部署语义；README 描述当前可运行能力。
- 修改架构、公开契约或安全流程时，应在同一变更中更新相关文档和测试，避免文档长期追赶代码。
- 当前代码与目标结构不一致时，先按本文第 2.3 节判断是否需要小范围迁移，不得静默进行全仓重构。
- 如果简化实现与总体设计的安全要求冲突，安全要求优先；不能用“COLA 允许”“Rust 能编译”或“测试已通过”作为绕过理由。
- 引入新依赖、协议或存储前，应重新验证实际版本兼容性，不把总体设计中的候选技术当作已经完成的选型验收。

## 14. 参考资料

1. [Alibaba COLA 官方仓库与 v5 说明](https://github.com/alibaba/COLA)
2. [天启 AI 网关与 AI 资产平台总体设计](../rust-ai-gateway-design.md)
3. [天启 AI 网关可行性与工程基线评估](feasibility-assessment.md)
4. [当前工程说明](../README.md)
