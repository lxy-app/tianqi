# 天启 AI 网关

天启 AI 网关是统一模型 Provider 与企业 REST 能力接入的中间件项目。本仓库依据[总体设计](rust-ai-gateway-design.md)建设，当前已具备 Dex OIDC 管理面认证、用户管理、Anthropic Messages 协议兼容的数据面最小闭环，以及受控的 MCP 只读 MVP（Streamable HTTP、固定 GET REST 映射、默认拒绝的组级服务和工具版本授权、运行时快照与执行记录）。这不代表写工具审批、上游凭证注入、Casbin 业务授权或完整生产安全能力已经完成。

架构分层、依赖方向、代码落位和变更检查清单见[架构与 AI 编码规范](docs/architecture.md)；AI Agent 从仓库根目录的 [AGENTS.md](AGENTS.md) 进入并遵循对应约束。Dex 配置、PostgreSQL、首管理员初始化、生产构建、Nginx/systemd 部署和上线验收见[部署与 Dex 配置指南](docs/deployment.md)。

## 当前范围

- Cargo workspace 包含 `tianqi-gateway` 服务与 `tianqi-cli` 命令行工具。
- 网关使用 Rust 2024 + Tokio + Axum，基于 `config-rs` 加载 TOML 配置并记录结构化 `tracing` 日志，支持 `pretty` 与 `json` 输出。
- CLI 编译产物名为 `tq`，当前仅提供命令解析与未实现占位分发。
- 服务信息、存活探针和就绪探针。
- 请求 ID、基础 HTTP Trace、panic 隔离和优雅停机。
- React 19 + antd 6 + Vite 管理后台与用户控制台，提供服务概览、登录恢复、用户管理、访问治理、审计查询，以及模型、Provider、渠道、路由资产和快照状态页面；渠道详情提供多渠道凭证管理，普通用户可查看已授权模型、自助管理访问密钥并查询 CNY/USD 余额、Token 汇总、UTC+8 小时/自然日趋势和按模型分布；用户控制台提供 Token/费用双柱图联动与默认 30 秒准实时刷新，页面后台暂停；管理端 `/admin/usage` 提供按用户/模型的用量榜单，用户详情支持按需加载用量明细。
- Dex OIDC Authorization Code + S256 PKCE、RS256 ID Token 校验、PostgreSQL 18+ 服务端会话和管理面默认拒绝。
- 用户分页/搜索/状态/租户筛选、详情、固定管理角色分配、启禁用、最后平台管理员保护及 PostgreSQL 审计事件。平台托管型多租户支持租户创建、编辑、启停、OIDC 身份预绑定、逐租户 API Key 策略和按租户隔离的资产/MCP 快照；禁用租户同事务撤销会话，数据面同时阻断 OIDC 与 API Key，详见[租户管理与隔离契约](docs/tenants.md)。
- `/admin/groups` 提供本地/IdP 分组管理：本地组创建、改名、空组删除和成员全量维护，IdP 组及成员只读；组详情可维护模型授权和按模型配置的渠道路由，OIDC 同步不覆盖本地成员。
- 模型、Provider、渠道（Channel）与路由资产的关系化存储，每个资产保存一份当前定义，创建/编辑直接保存生效、禁用与审计；模型 ID 可在编辑时修改并带可选模型名称和必填定价（币种与四档每百万 Token 单价），Provider 保存唯一协议、固定 Base URL、显示名称和供应商模型目录，渠道保存 Provider 引用、账号/套餐标签与渠道模型映射；每个逻辑模型支持一条默认路由和多条用户组路由，组路由以显式优先级消歧，候选绑定渠道和渠道模型；每个渠道可保存多条由服务端主密钥加密的上游凭证。
- PostgreSQL 一致快照加载、完整校验后原子替换的本地资产快照、进程内通知加速和周期全量校准；陈旧超限失败关闭。
- `GET /v1/models` 的 Anthropic 兼容数据面模型目录，以及 `POST /v1/messages` 的 Anthropic Messages 文本、用户 base64 图片、工具调用和 Anthropic Extended Thinking 非流式/SSE 转发（支持 text、image、tool_use、tool_result、thinking、redacted_thinking 和 `tools`）；外部应用使用 Anthropic 协议调用网关，再按 ProviderModel 输入模态路由到已配置的 Anthropic Messages 或 OpenAI Compatible 渠道（后者由出站适配器转换为 OpenAI Chat Completions 请求并映射回 Anthropic 响应与 SSE 事件，不支持 thinking 请求或历史块），不绑定任何单一上游服务。支持 OIDC UserInfo 与受控自助 API Key 双认证、用户组逐模型授权、按授权组选择默认/组路由、API Key 可选绑定单个路由组、按模型定价币种（CNY/USD）扣减的货币余额和 PostgreSQL 调用/用量流水；模型目录只返回当前身份已授权且启用的逻辑模型。组路由选中后不跨组降级。
- MCP 只读 MVP：管理 REST API/固定 GET Operation、工具与不可变版本、服务与不可变 Release，发布完整组级策略 Release；`POST /mcp/{service}` 通过 `rmcp 3.16.0` 提供 Streamable HTTP 的 `initialize`、`tools/list`、`tools/call`。每条请求重新认证，每次调用重新授权，默认拒绝，显式拒绝优先；工具版本授权不自动继承新版本。当前只支持无凭证的上游 GET Operation、JSON Schema 安全子集和固定映射，不提供任意 URL/Method/Header/Body 转发。管理后台 `/admin/mcp` 提供 REST API、工具、服务与授权策略页签，管理角色可只读访问，写操作仅 `platform_admin`；契约见[MCP 只读 MVP](docs/mcp.md)。
- 基于 utoipa 的 OpenAPI 3.1 契约、可配置 Swagger UI 和前端 TypeScript 类型生成。
- Rust 单元测试、路由级集成测试和 React 组件测试。

当前 MCP 只读 MVP 不包括写工具、上游凭证引用/注入、OpenAPI 自动导入、参数级/行级/字段级权限、用户 `human/digital` 类型管理、AgentRef 来源、配额/限流/并发隔离、执行记录查询 API、远程 MCP 聚合、跨节点会话恢复、Casbin、Redis、KMS/Vault 托管密钥、OpenTelemetry 导出或 SCIM；也明确不包含多凭证运行时调度与冷却、自动跨渠道降级和可配置角色集。Provider 的供应商模型目录与渠道模型支持手动登记；模型发现由已保存渠道发起，且仅由 `platform_admin` 触发：Provider 统一保存协议和 Base URL，渠道保存加密凭证，发现时通过当前启用渠道及其 Provider 解析连接，并按 Origin 解密和校验启用凭证，再通过固定 OpenAI/Anthropic Models List operation 获取并清洗模型及可选元数据；新发现项可随渠道保存在同一事务中追加到 Provider 目录，元数据不足时可由管理员在发现弹窗中补填，未补齐的项不会加入；`api_key` 只写且不回显、不进入浏览器存储、日志或审计。旧的 `POST /api/admin/v1/providers/{id}/model-discovery` 已移除，发现审计事件为 `channel.model_discovery`。Messages 的数据面身份、授权、配额、SSE 和账务边界见[Messages 数据面契约](docs/messages.md)，MCP 的只读边界见[MCP 只读 MVP 契约](docs/mcp.md)；尚未验证真实公网 Provider 和真实 MCP Client SDK 一致性。IdP 定期对账、批量撤权、跨租户共享资产和同一身份加入多个租户亦尚未实现；本期按平台托管型多租户和 `platform_admin` / `auditor` / `viewer` 固定平台角色运行，不提供 `tenant_admin`。

## 环境要求

仓库通过 `rust-toolchain.toml` 使用 Rust 1.95.0，并需要 `rustfmt` 与 `clippy` 组件。管理前端需要 Node.js 22.12+ 与 pnpm 10+。权威业务存储使用 PostgreSQL 18 及以上（依赖内置 `uuidv7()` 生成主键 ID）。

## 启动

```bash
cp config.example.toml config.toml
# 如需保存或使用渠道（Channel）上游凭证，生成一次全局主密钥并在 config.toml 中配置
# [credentials]
# master_key_file = "target/dev-secrets/tianqi-provider-master-key"
mkdir -p target/dev-secrets
openssl rand -base64 32 > target/dev-secrets/tianqi-provider-master-key
chmod 600 target/dev-secrets/tianqi-provider-master-key
cargo run
```

workspace 默认成员为 `tianqi-gateway`，因此根目录的 `cargo run` 仍启动网关，也可显式执行 `cargo run -p tianqi-gateway`。

示例配置监听 `127.0.0.1:9090`，并假设本地 PostgreSQL 与 Dex 分别监听 `127.0.0.1:5432`、`127.0.0.1:5556`。启动前必须创建示例数据库、注册 Dex 机密客户端，并把 `auth.bootstrap_subject` 替换为首个管理员的真实 Dex `sub`；示例 secret 仅用于本机开发。服务启动时自动执行 `crates/tianqi-gateway/migrations/`，数据库连接、迁移或 Dex Discovery 失败会阻止启动，不会退回匿名模式。

Dex 客户端的精确回调地址为 `<auth.public_origin>/auth/callback`，本地示例即 `http://127.0.0.1:5173/auth/callback`，需要 scopes `openid profile email groups`。建议 Dex 2.46+ 强制 PKCE 且只允许 S256；网关固定只接受 RS256 ID Token。

探针验证：

```bash
curl http://127.0.0.1:9090/
curl http://127.0.0.1:9090/healthz
curl http://127.0.0.1:9090/readyz
```

| 路径 | 用途 |
|---|---|
| `GET /` | 服务名称、版本与工程状态 |
| `GET /healthz` | 进程存活检查 |
| `GET /readyz` | 服务就绪检查；停机、无可用资产快照或快照超过陈旧阈值时返回 503 |
| `GET /v1/models` | Anthropic 兼容数据面模型目录；要求 OIDC Access Token 或受控网关 API Key，只返回当前身份已授权的逻辑模型，支持 `limit`、`before_id`、`after_id` |
| `POST /v1/messages` | Anthropic Messages 文本、用户 base64 图片与工具调用非流式/SSE 数据面（支持 Anthropic Messages 与 OpenAI Compatible 上游）；要求 OIDC Access Token 或受控网关 API Key、组模型授权和模型计价币种（CNY/USD）的可用余额 |
| `POST /mcp/{service}` | MCP Streamable HTTP 只读数据面；要求 OIDC Access Token 或受控网关 API Key、当前用户组的服务与工具版本级策略，提供 `initialize`、`tools/list`、`tools/call` |
| `GET /auth/login` | 创建一次性 OIDC 登录事务并跳转 Dex；`return_to` 只允许 `/`、站内管理路径和用户控制台路径 |
| `GET /auth/callback` | 校验 state/nonce/PKCE 与 ID Token，创建轮换后的服务端会话 |
| `GET /auth/session` | 返回当前用户与会话过期时间；匿名返回 401 |
| `POST /auth/logout` | 撤销服务端会话并清 Cookie；要求已验证的同源 Origin |
| `GET/POST /api/me/v1/api-keys`、`GET /api/me/v1/api-key-route-groups` 与 `POST /api/me/v1/api-keys/{id}/revoke` | 当前登录用户自助 API Key 列表、可选单组绑定创建、本人路由组目录与撤销；完整秘密只在创建时返回一次，绑定不产生额外权限 |
| `GET /api/me/v1/models` 与 `GET /api/me/v1/api-key-policy` | 当前用户已授权逻辑模型、有效自助 API Key 策略；不要求管理角色 |
| `GET /api/me/v1/quota`、`GET /api/me/v1/usage` 与 `GET /api/me/v1/usage/summary` | 当前用户 CNY/USD 余额、分页/筛选用量和 Token 汇总/趋势/按模型分布；不要求管理角色；金额为 micro 整数（10⁻⁶ 主单位），汇总按 Asia/Shanghai 聚合 |
| `GET /api/admin/v1/overview` | 管理后台只读概览，要求任一管理角色 |
| `GET /api/admin/v1/users` | 用户分页、搜索和状态筛选；要求 `platform_admin` |
| `GET /api/admin/v1/users/{id}` | 用户详情及最近审计；要求 `platform_admin` |
| `PUT /api/admin/v1/users/{id}/status` | 启禁用用户；禁用同事务撤销会话 |
| `PUT /api/admin/v1/users/{id}/roles` | 分配/回收固定管理角色，保护最后平台管理员 |
| `GET/POST /api/admin/v1/tenants`、`GET/PUT /api/admin/v1/tenants/{id}` 与 `POST /{id}/disable|enable` | 租户分页/搜索、创建、详情、编辑和启停；仅 `platform_admin` |
| `GET/POST /api/admin/v1/tenants/{id}/identity-bindings` 与 `DELETE /.../{binding_id}` | 新 OIDC 身份的受控预绑定与解绑；不改变既有用户归属 |
| `GET/PUT /api/admin/v1/tenant/api-key-policy` 与 `GET/PUT /api/admin/v1/users/{id}/api-key-policy` | 租户/用户自助 API Key 开关；默认关闭，任一开启才允许自助创建 |
| `GET/POST /api/admin/v1/groups`、`PUT /api/admin/v1/groups/{id}`、`POST /{id}/delete`、`GET/PUT /{id}/members` 与 `PUT /{id}/model-grants` | 本地组创建/改名/引用保护删除、成员全量维护及逐模型授权；IdP 组写操作拒绝，默认无授权拒绝 |
| `GET /api/admin/v1/users/{id}/quota`、`POST /api/admin/v1/users/{id}/quota-adjustments` 与 `GET /api/admin/v1/users/{id}/usage` | 用户 CNY/USD 余额、`currency + delta_micros` 幂等余额调整与调用流水查询 |
| `GET /api/admin/v1/usage/summary` 与 `GET /api/admin/v1/usage/breakdown` | 管理端用量汇总、UTC+8 时间桶和按用户/模型分页榜单；要求 `platform_admin` 或 `auditor`；榜单按扣费排序时必须指定币种 |
| `GET /api/admin/v1/audit-events` | 按用户、操作者、时间查询审计；要求 `platform_admin` 或 `auditor` |
| `GET/POST /api/admin/v1/models` | 模型资产分页/搜索/状态筛选与创建；读操作允许管理角色，写操作仅 `platform_admin` |
| `GET/PUT /api/admin/v1/models/{id}` 与 `POST /{id}/disable` | 模型详情、直接编辑保存和禁用；不再提供版本、差异、发布或审核端点 |
| `GET/POST /api/admin/v1/providers` 及 `/{id}/...` | Provider 的协议、固定 Base URL、显示名称与供应商模型目录操作；原 Provider 模型发现路径已移除 |
| `GET/POST /api/admin/v1/channels` 及 `/{id}/...` | 渠道的 Provider 引用、账号/套餐标签与渠道模型操作；`POST /{id}/model-discovery` 执行受控模型发现 |
| `GET/POST /api/admin/v1/channels/{id}/credentials` 及 `/{credential_id}/...` | 渠道凭证列表/创建、轮换与禁用；`api_key` 只写，凭证列表不回显秘密 |
| `GET/POST /api/admin/v1/routes` 及 `/{id}/...` | 默认/用户组路由策略的同类操作；候选绑定渠道与渠道模型，保存时校验组引用、作用域/优先级冲突、同域引用、启用状态和权重 |
| `GET/POST /api/admin/v1/mcp/rest-apis`、`/{id}/operations` 与 `/{id}/disable`、`/{id}/enable` | MCP REST API 与固定 GET Operation 的登记、列表、禁用和显式重新启用 |
| `GET/POST /api/admin/v1/mcp/tools`、`/{id}/versions`、`/{id}/versions/{version}/publish` 与 `/{id}/disable`、`/{id}/enable` | MCP 工具、不可变版本发布、全局禁用和显式重新启用 |
| `GET/POST /api/admin/v1/mcp/services`、`/{id}/versions`、`/{id}/versions/{version}/publish` 与 `/{id}/disable`、`/{id}/enable` | MCP 服务、工具暴露、不可变 Release、当前 Release 切换、禁用和显式重新启用 |
| `GET/PUT /api/admin/v1/mcp/policies/current` | 当前完整组级策略 Release 查询和原子发布 |
| `GET /api/admin/v1/asset-snapshot` | 当前进程快照修订号、最近成功全量对账时间、陈旧阈值与健康状态 |
| `GET /docs` | `docs.enabled=true` 且有管理会话时重定向到 `/docs/` |
| `GET /docs/` | `docs.enabled=true` 且有管理会话时提供 Swagger UI |
| `GET /api-docs/openapi.json` | `docs.enabled=true` 且有管理会话时返回服务自身的 OpenAPI 3.1 文档 |

示例配置会开启文档，可访问 `http://127.0.0.1:9090/docs/`。`docs.enabled` 缺省为 `false`，关闭时上述文档路径均返回 404。当前文档覆盖认证、管理、自助账户、数据面模型目录与 Messages API，以及 MCP 管理 API；不包含探针、服务信息和 MCP 协议端点。

资产定义、直接保存语义、目标安全、禁用路由规则和快照故障策略见[资产与快照契约](docs/assets.md)；默认/用户组路由、API Key 可选绑组与禁止跨组降级设计见[用户组模型路由与 API Key 绑组设计](docs/group-routing.md)。当前通知只加速单进程刷新，跨实例依靠周期全量校准；快照状态 API 不是多节点集中注册表。

`/v1/chat/completions` 等未登记路径统一返回 404，当前不存在任意 URL 或隐式模型转发入口；`/mcp/{service}` 只执行登记资产中的固定 GET Operation，不接受调用方覆盖目标、方法、Header 或 Body。`/api/admin/v1/**` 和启用后的文档路由先统一认证，匿名返回带 `error.code=unauthenticated` 的 JSON 401；已认证但没有管理角色返回 403，已授权但未注册的管理路由返回 JSON 404。`/api/me/v1/**` 要求 active 用户会话但不要求管理角色；数据面模型目录与 Messages 使用独立数据面凭证与 Anthropic 错误协议，MCP 使用独立数据面凭证与 MCP 协议错误。`/healthz`、`/readyz` 保持匿名。

## CLI

`tianqi-cli` 是为 Harness 操作准备的独立 CLI crate，编译后的二进制名为 `tq`：

```bash
cargo run -p tianqi-cli -- --help
cargo build -p tianqi-cli
./target/debug/tq --version
```

当前预留的命令形态：

```bash
tq quota show --user-id <USER_ID>
tq admin recharge --user-id <USER_ID> --amount <AMOUNT>
```

CLI 只实现命令树、参数解析、帮助信息和占位分发，不调用额度或充值接口，也不处理凭证。两个业务子命令当前都会输出“尚未实现”并以非零状态退出；后端余额单位为 micro（10⁻⁶ 主单位），调额契约是 `currency + delta_micros`，CLI 尚未接入。

## 管理后台

先启动 Rust 服务，再在另一个终端启动 Vite：

```bash
cargo run
```

```bash
pnpm --dir web install
pnpm --dir web dev
```

访问 `http://127.0.0.1:5173/admin/overview`，未登录会整页跳转 `/auth/login` 并在成功后回到原管理路径。Vite 将 `/api` 与 `/auth` 代理到 `http://127.0.0.1:9090`，前端不读取 `.env`，也不需要额外配置 API 地址。会话 Cookie 为 `HttpOnly`，Token、OIDC 授权码和会话信息不写入 LocalStorage。管理后台与用户控制台默认跟随系统浅色/暗黑偏好，可在页头切换；主题偏好只把 `light`/`dark` 写入 LocalStorage 的 `tianqi.theme`，侧栏/页头 Logo 与 favicon 随主题切换。更名前的 `tianqu.*` 浏览器偏好会迁移到新键。

无管理角色的 active 用户会进入 `/console/models` 用户控制台，可查看本人已获组授权的逻辑模型、创建/撤销访问密钥并查看 CNY/USD 余额、Token 汇总、趋势和按模型分布；创建秘密仅在一次性弹窗中显示，不写入浏览器持久化存储。`/admin/usage` 提供管理端用量分析；`/admin/access` 提供租户 API Key 策略和用户组模型全量授权；用户详情提供用户级及其真实所属租户的策略、CNY/USD 余额、幂等调额和按需加载的用量统计。`/admin/tenants` 提供租户列表、创建编辑、启停、身份预绑定和逐租户 API Key 策略；资产、MCP 与访问治理页面通过 URL 中的 `tenant_id` 管理对应租户，查询缓存按租户隔离。Vite 同时代理 `/v1`，因此控制台复制的 Messages curl 示例可使用当前页面同源地址。

生产构建：

```bash
pnpm --dir web build
```

产物位于 `web/dist/`。当前只提供独立前端构建，不把静态文件嵌入 Rust 二进制；生产部署需由同源静态托管/反向代理同时提供 SPA 与网关 API，不能把 SPA 放到未配置跨域安全边界的独立站点。管理后台已包含登录恢复、用户和审计页面；`/admin/assets` 以模型、Provider、渠道、路由标签页提供列表、详情、创建/编辑直接保存、禁用和当前实例快照状态，渠道详情提供凭证管理。禁用有影响确认，失败保留输入。Provider 页面维护协议、固定 Base URL、显示名称和供应商模型目录；渠道页面维护所属 Provider、账号/套餐标签和渠道模型，并可在已保存且启用的渠道上执行模型发现，新模型随渠道保存与 Provider 目录追加同事务生效，上游未返回完整元数据时可在发现弹窗中补填；凭证卡片支持新增、轮换和禁用，API Key 只写且不回显，列表只显示标签、状态、绑定 Origin 和更新时间，写操作仅 `platform_admin` 可用。渠道编辑允许切换 Provider，并在保留 `channel_model_id` 的同时重绑新 Provider 的模型；同一 Provider 内的既有模型绑定仍不可修改。路由候选按 Provider → 渠道 → 渠道模型级联选择并保存稳定 ID。模型上下文及 Provider 模型上下文/输出支持 `1M`、`128K` 等输入，按 `K = 1024`、`M = 1024²` 转换后保存为整数。写按钮按角色展示但服务端授权仍是最终边界；页面不包含 Casbin 策略编辑或任意模型试调。管理后台 `/admin/mcp` 提供 REST API、工具、服务与授权策略页签，管理角色可只读访问，写操作仅 `platform_admin`。

### Docker 镜像

根目录 `Dockerfile` 提供两个运行目标，默认目标为 `gateway`，不会把配置或 secret 烘焙进镜像：

```bash
docker build --target gateway -t tianqi-gateway:local .
docker build --target web -t tianqi-web:local .
```

`gateway` 包含网关二进制并以非 root 用户运行；`web` 包含前端产物和以非 root 用户运行的 Nginx 同源入口。两者的启动依赖、配置挂载、网络别名和安全边界见[部署指南的 Docker 镜像章节](docs/deployment.md#31-docker-镜像)。

## 配置

服务仅从启动时当前工作目录的 `config.toml` 加载配置，不读取 `.env` 或 `TIANQI_*` 环境变量。仓库提供的 `config.example.toml` 是可直接复制的本地开发示例，不应写入真实凭证。

| TOML 配置项 | 示例值 | 说明 |
|---|---|---|
| `server.listen_addr` | `"127.0.0.1:9090"` | HTTP 监听地址；生产暴露需另行配置安全边界 |
| `logging.filter` | `"tianqi_gateway=info,tower_http=info"` | `tracing` EnvFilter 表达式 |
| `logging.format` | `"pretty"` | 日志输出格式：`pretty` 或 `json`；缺省为 `pretty` |
| `docs.enabled` | `true` | 是否挂载受管理会话保护的 Swagger UI 与 OpenAPI JSON；缺省为 `false` |
| `database.url` / `database.url_file` | 本地内联 URL / 生产 secret 文件 | PostgreSQL 权威身份存储；两者恰选其一，非回环部署必须用文件，Debug 输出会脱敏 |
| `database.max_connections` | `10` | 单实例共享连接池上限，缺省为 10 |
| `assets.refresh_interval_seconds` | `30` | 完整资产快照周期校准间隔，缺省 30 秒且不能超过陈旧阈值 |
| `assets.max_staleness_seconds` | `120` | 最近成功全量对账后允许使用上一良好快照的最长时间，缺省 120 秒、最长 24 小时 |
| `credentials.master_key_file` | `/run/secrets/tianqi-provider-master-key` | 可选全局主密钥（32 字节 Base64 文本），用于加解密数据库中的渠道（Channel）凭证；新凭证使用 `tianqi` v2 AEAD 绑定渠道名、凭证标签与 Origin，更名前的 `tianqu` v1/v2 密文继续兼容；未配置时禁止创建、轮换或解密凭证 |
| `auth.issuer` | `"http://127.0.0.1:5556/dex"` | 审核后的固定 Dex issuer，与 Discovery 返回值必须完全一致 |
| `auth.client_id` | `"tianqi-local"` | Dex 机密客户端 ID |
| `auth.client_secret` / `auth.client_secret_file` | 本地内联 secret / 生产 secret 文件 | Dex client secret；两者恰选其一，非回环部署必须用文件，Debug 输出会脱敏 |
| `auth.public_origin` | `"http://127.0.0.1:5173"` | SPA/API 同源外部入口；回调地址由此派生，写请求 Origin 必须与其一致；MCP 端点也据此校验允许的 Host 与浏览器 Origin |
| `auth.trusted_proxies` | `[]` | 仅这些代理 IP 可提供 `X-Forwarded-For`；代理必须覆盖客户端伪造的同名头 |
| `auth.bootstrap_subject` | `"local-admin-sub"` | 系统没有平台管理员时，首个匹配 `(issuer, sub)` 用户获得 `platform_admin` |
| `auth.session_idle_minutes` | `30` | 会话空闲超时，缺省 30 分钟 |
| `auth.session_absolute_hours` | `8` | 会话绝对超时，缺省 8 小时 |
| `auth.cookie_secure` | `false` | 缺省 `true`；仅回环开发可显式设为 `false` |

`server`、`logging`、`database` 与 `auth` 是实际启动所需配置，`docs` 可省略。缺少身份配置时 `app::run` 会在监听前失败，不存在匿名管理面回退。TOML 语法错误、未知字段、非法监听地址、空日志过滤器、非法日志过滤器、未知日志格式、非法身份 URL/超时或数据库配置都会导致启动失败。非回环部署的 issuer/public origin 必须 HTTPS，并通过权限受控的 secret 文件注入数据库 URL 与 Dex secret（建议仅服务账户可读）；文件只去除末尾换行。既有配置省略 `logging.format` 时仍按 `pretty` 加载。配置仅在启动时加载，修改文件后需要重启服务，当前不支持热更新。

旧版的 `[provider_credentials."..."]` 文件映射配置已移除，继续保留会导致启动失败；请删除该段并改为 `[credentials].master_key` 或 `[credentials].master_key_file`。资产迁移只保留每个资产当前生效的定义，没有当前版本的遗留草稿资产会被删除，历史版本、差异和 release 历史不再保留。`20261217000007_channels.sql` 会为每个存量 Provider 创建一个同名默认渠道，复制现有模型目录与路由绑定，并把 `provider_credentials` 中的密文原样复制为该渠道下 `label='default'`、`aad_version=1` 的凭证；迁移不执行离线解密重绑，旧密文继续按 Provider 名与 Origin 的 legacy 绑定解密。随后 `20261217000009_provider_connections.sql` 将连接配置统一归并到 Provider；若同一 Provider 的既有渠道具有不同协议/Base URL，或 Provider 没有渠道可用于确定连接，迁移会失败并要求先人工对齐，不会选择任意连接或修改凭证密文。

服务启动会执行全部迁移并加载第一个完整资产快照，失败时阻止监听。运行期 PostgreSQL 故障不会立即清除上一良好快照，但管理认证、写入和需要读取凭证的模型发现会按现有存储边界失败；快照超过 `assets.max_staleness_seconds` 后，快照解析和 `readyz` 失败关闭。无快照时不会退回逐请求加载全部资产。

会话 Cookie 使用 `HttpOnly`、`SameSite=Lax`，HTTPS/生产配置必须启用 `Secure`。当前会话和预登录 Cookie 分别为 `tianqi_session`、`tianqi_login`，更名前的 `tianqu_session`、`tianqu_login` 仍可读取；登出会同时清除新旧会话 Cookie。登录另有 10 分钟有效的预登录 Cookie，回调必须同时匹配其哈希与 `state`，避免 Login CSRF/会话交换；浏览器只持有高熵随机 ID，PostgreSQL 仅保存 SHA-256 哈希。每次管理请求同时检查会话和用户状态，禁用或角色变化立即撤销全部旧会话。Cookie 认证的写操作要求精确同源 `Origin`，存在 `Sec-Fetch-Site` 时也只接受 `same-origin`，认证与管理响应均为 `Cache-Control: no-store`。应用按客户端地址限制登录/回调频率并限制跟踪表大小，生产还应在边缘代理配置按 IP 的全局限流；多实例不能只依赖进程内限流。

当前明确采用仅本地登出：撤销网关会话并清 Cookie，不把原始 ID Token 以 `id_token_hint` 放入登出 URL；Dex/上游企业 IdP 会话由其自身管理，不能用 IdP 登出替代本地撤销。存储故障导致撤销失败时返回 503 并保留 Cookie，允许安全重试。

审计记录包含主体、操作者、结果、`request_id`、结构化变更前后值和首管理员/失败变更事件；`details` 是 JSON 值地图，旧字符串值仍兼容。资产创建、编辑和禁用还记录资产 ID、类型、名称和是否变更；渠道模型发现记录 `channel.model_discovery`、渠道 ID、协议、结果、数量、截断与耗时；凭证创建、轮换和禁用记录 `channel.credential.create`、`channel.credential.rotate`、`channel.credential.disable`，只包含渠道 ID、凭证 ID、标签、Origin 与操作信息，不记录 API Key 明文或密文。当前不采集 IP 或 User-Agent，来源信息需另行确定脱敏策略；审计分区、归档和保留任务也需在生产启用前配置，过期登录事务仅由后续登录操作触发清理。

Swagger UI 和 OpenAPI JSON 复用管理会话与角色边界，不再匿名开放。生产仍可保持 `docs.enabled=false` 以缩小暴露面。

## 日志

所有进程日志统一写入标准输出。本地开发使用 `logging.format = "pretty"`；需要机器解析时配置为 `"json"`，每行输出一个 JSON 事件。应用当前不直接切分或保留日志文件，采集、轮转和保留策略由容器平台、日志 Agent 或其他标准输出采集设施负责。

每个 HTTP 请求只输出一条 `request completed` 完成事件：

- 非 5xx 响应使用 `INFO`，5xx 响应使用 `ERROR`，关闭框架默认的请求开始和重复失败事件。
- 事件字段包含 `status` 与 `latency_ms`；`http.request` Span 上下文包含 `request_id`、`method` 和 `route`。
- `route` 使用 Axum 匹配到的路由模板，未匹配路由记录为 `unmatched`；不记录原始 URL Path 或 Query。
- 响应头 `x-request-id` 与 Span 中的 `request_id` 可用于关联同一次请求。
- `latency_ms` 表示从接收请求到产生响应的耗时，不代表未来流式响应的完整流持续时间；TTFT 和流结束事件需在对应业务能力中单独设计。

默认不记录请求体、响应体、Prompt、模型回复、工具参数或输出、Authorization、API Key、Cookie、其他凭证及 URL 查询参数。OpenTelemetry 导出仍未实现，不能以现有 `tracing` 日志代替链路导出、业务审计或账务流水。

## API 契约与前端类型

后端 DTO 和 Handler 上的 utoipa 注解是服务自身 API 契约的来源。以下两个文件均为生成产物，不应手工编辑：

- `web/openapi.json`：OpenAPI 3.1 文档。
- `web/src/shared/api/generated.ts`：由 `openapi-typescript` 生成的前端类型。

修改 DTO、路径、参数或响应后，运行：

```bash
make api-generate
```

该命令通过 `export-openapi` example 离线导出契约，不启动服务，也不要求存在 `config.toml`，随后重新生成 TypeScript 类型。`make api-check` 分别检查两个生成文件是否最新；`make verify-all` 已包含此检查。这里的契约生成不等于总体设计中尚未实现的第三方 OpenAPI 资产导入能力。

## 验证

首次安装前端依赖后，可一次运行前后端完整检查：

```bash
make web-install
make verify-all
```

`make verify` 检查整个 Rust workspace；`make api-check` 校验 OpenAPI 与前端类型生成产物；`make web-check` 执行前端 lint、类型检查和组件测试，`make web-build` 生成生产构建。也可分别执行底层命令：

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --locked
pnpm --dir web lint
pnpm --dir web typecheck
pnpm --dir web test
pnpm --dir web build
```

真实 PostgreSQL 迁移、事务和并发更新测试使用独立环境变量并显式运行，默认 `make verify` 中显示为 ignored，不会在缺少数据库时假报通过：

```bash
TIANQI_TEST_DATABASE_URL=postgres://<test-user>:<test-password>@127.0.0.1:55432/<test-db> make test-postgres
```

该数据库必须是可创建独立 schema 的 PostgreSQL 18 测试实例，不能指向开发或生产数据库。

## 模块边界

以下为**当前工程结构**；COLA × Rust 的依赖规则、按需拆 crate 门槛和后续扩展方式以[架构与 AI 编码规范](docs/architecture.md)为准，不为套用目录而创建空模块。

```text
crates/
├── tianqi-gateway/
│   ├── src/
│   │   ├── main.rs                 # 网关进程入口
│   │   ├── app.rs                  # 监听、HTTP 装配与优雅停机
│   │   ├── config.rs               # TOML 配置加载及校验
│   │   ├── state.rs                # 就绪状态与部署侧服务元数据
│   │   ├── telemetry.rs            # tracing 初始化；OTel 后续独立接入
│   │   ├── lib.rs                  # 公开 facade；内部分层模块不直接暴露
│   │   ├── domain/identity.rs      # 主体、用户状态、管理角色与最后管理员 invariant
│   │   ├── domain/tenant.rs        # 租户定义、状态与输入 invariant
│   │   ├── domain/pricing.rs       # 币种、模型单价与预留/结算纯规则
│   │   ├── domain/quota.rs         # 货币账户预留规则与 Token 用量归集
│   │   ├── domain/asset.rs         # 模型（含必填定价）、Provider、渠道与路由定义、引用 invariant
│   │   ├── domain/mcp.rs           # REST Operation、工具版本、Schema 子集、固定映射与不可变规则
│   │   ├── domain/policy.rs        # MCP 组级策略、默认拒绝与工具版本级授权
│   │   ├── domain/execution.rs     # MCP 只读执行状态
│   │   ├── domain/snapshot.rs      # 完整快照构建、渠道模型权重路由选择与 MCP 运行时视图
│   │   ├── application/
│   │   │   ├── asset/              # 资产/凭证工作流、渠道模型发现、通知 Port 和快照刷新
│   │   │   ├── control/            # 只读概览查询
│   │   │   ├── identity/           # 登录/会话/用户用例与消费方 Port
│   │   │   ├── llm/                # 数据面模型目录、Messages、双认证、API Key、组授权与货币余额用例
│   │   │   └── mcp/                # MCP 控制面发布、策略发布、发现/调用用例与执行/REST Port
│   │   └── adapter/
│   │       ├── inbound/http/
│   │       │   ├── router.rs       # 根路由与通用中间件
│   │       │   ├── system.rs       # 服务信息与探针 Handler/DTO
│   │       │   ├── openapi.rs      # 网关自身 OpenAPI 契约聚合
│   │       │   ├── auth/           # OIDC 回调、会话、认证与同源校验
│   │       │   ├── account/        # 当前用户 API Key、CNY/USD 余额与用量自助接口
│   │       │   ├── llm/            # Anthropic Models/Messages DTO、HTTP/SSE 与错误协议
│   │       │   ├── mcp/            # Streamable HTTP 端点、数据面认证中间件与 MCP 协议适配
│   │       │   └── control/        # 用户/审计、assets/ 与 mcp/ 管理 DTO、Handler 和子路由
│   │       └── outbound/
│   │           ├── oidc.rs         # Dex Discovery、PKCE 与 ID Token 验证
│   │           ├── provider_target.rs # Provider 保存/渠道引用/校准时的 DNS/IP 目标校验
│   │           ├── credential.rs   # 渠道凭证 v2 AEAD 与数据库解析，兼容 v1
│   │           ├── provider/       # 固定协议模型发现、Anthropic Messages 转发与 OpenAI Chat Completions 转换
│   │           ├── rest/           # 固定只读 REST 执行器（受控 DNS、禁用重定向/代理、有界响应）
│   │           └── postgres/       # SQL、Row 映射、事务与迁移执行
│   ├── migrations/                 # 身份、审计、资产、渠道凭证、API Key、货币账户、MCP 与调用流水表
│   ├── examples/
│   │   └── export-openapi.rs       # 离线导出 OpenAPI JSON
│   └── tests/                      # 网关路由、文档与生成契约集成测试
└── tianqi-cli/
    ├── src/
    │   ├── main.rs       # tq 二进制入口与退出码
    │   ├── cli.rs        # Clap 顶层参数与命令树
    │   └── commands/     # 用户额度与管理命令骨架
    └── tests/            # CLI 进程级测试

web/
├── openapi.json          # 由 Rust 契约导出的 OpenAPI 3.1 文档
├── src/app/              # 管理布局与页面路由
├── src/features/         # 按业务功能内聚页面、请求和类型
├── src/shared/           # 跨功能复用的请求层、生成类型与组件
└── src/test/             # Vitest 初始化与测试渲染工具
```

左侧导航按“运行观测 / 模型接入 / MCP 接入 / 系统管理”分组，提供模型、模型供应商、渠道、路由策略和 MCP 网关入口；桌面折叠宽度为 64px，移动端 Drawer 保持 224px。

后续领域、应用与适配器模块的划分以[架构与 AI 编码规范](docs/architecture.md)为准，并按真实能力按需创建。认证与授权必须分开，REST 转 MCP 必须采用审核后的固定映射，模型与凭证配置不得由调用方任意覆盖。

## 许可证

本项目采用 [MIT License](LICENSE)，版权署名见许可证原文。
