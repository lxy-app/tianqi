# 天衢 AI 网关

天衢 AI 网关是统一模型 Provider 与企业 REST 能力接入的中间件项目。本仓库依据[总体设计](rust-ai-gateway-design.md)建设，当前已具备 Dex OIDC 管理面认证与用户管理基线，但不代表模型代理、REST 转 MCP、Casbin 业务授权或完整生产安全能力已经完成。

架构分层、依赖方向、代码落位和变更检查清单见[架构与 AI 编码规范](docs/architecture.md)；AI Agent 从仓库根目录的 [AGENTS.md](AGENTS.md) 进入并遵循对应约束。Dex 配置、PostgreSQL、首管理员初始化、生产构建、Nginx/systemd 部署和上线验收见[部署与 Dex 配置指南](docs/deployment.md)。

## 当前范围

- Cargo workspace 包含 `tianqu-gateway` 服务与 `tianqu-cli` 命令行工具。
- 网关使用 Rust 2024 + Tokio + Axum，基于 `config-rs` 加载 TOML 配置并记录结构化 `tracing` 日志，支持 `pretty` 与 `json` 输出。
- CLI 编译产物名为 `tq`，当前仅提供命令解析与未实现占位分发。
- 服务信息、存活探针和就绪探针。
- 请求 ID、基础 HTTP Trace、panic 隔离和优雅停机。
- React 19 + antd 6 + Vite 管理后台，提供服务概览、登录恢复、用户管理和审计查询页面。
- Dex OIDC Authorization Code + S256 PKCE、RS256 ID Token 校验、PostgreSQL 18+ 服务端会话和管理面默认拒绝。
- 用户分页/搜索/状态筛选、详情、固定管理角色分配、启禁用、最后平台管理员保护及 PostgreSQL 审计事件。
- 基于 utoipa 的 OpenAPI 3.1 契约、可配置 Swagger UI 和前端 TypeScript 类型生成。
- Rust 单元测试、路由级集成测试和 React 组件测试。

当前明确不包含真实 Provider 转发、MCP 协议、Casbin、Redis、KMS/Vault、OpenTelemetry 导出、SCIM 或数据面 Token 校验。多租户管理、IdP 定期对账、批量撤权和可配置角色集也尚未实现；本期按单租户和 `platform_admin` / `auditor` / `viewer` 固定管理角色运行。

## 环境要求

仓库通过 `rust-toolchain.toml` 使用 Rust 1.95.0，并需要 `rustfmt` 与 `clippy` 组件。管理前端需要 Node.js 22.12+ 与 pnpm 10+。权威业务存储使用 PostgreSQL 18 及以上（依赖内置 `uuidv7()` 生成主键 ID）。

## 启动

```bash
cp config.example.toml config.toml
cargo run
```

workspace 默认成员为 `tianqu-gateway`，因此根目录的 `cargo run` 仍启动网关，也可显式执行 `cargo run -p tianqu-gateway`。

示例配置监听 `127.0.0.1:9090`，并假设本地 PostgreSQL 与 Dex 分别监听 `127.0.0.1:5432`、`127.0.0.1:5556`。启动前必须创建示例数据库、注册 Dex 机密客户端，并把 `auth.bootstrap_subject` 替换为首个管理员的真实 Dex `sub`；示例 secret 仅用于本机开发。服务启动时自动执行 `crates/tianqu-gateway/migrations/`，数据库连接、迁移或 Dex Discovery 失败会阻止启动，不会退回匿名模式。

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
| `GET /readyz` | 服务就绪检查；停机开始后返回 503 |
| `GET /auth/login` | 创建一次性 OIDC 登录事务并跳转 Dex；`return_to` 只允许站内管理路径 |
| `GET /auth/callback` | 校验 state/nonce/PKCE 与 ID Token，创建轮换后的服务端会话 |
| `GET /auth/session` | 返回当前用户与会话过期时间；匿名返回 401 |
| `POST /auth/logout` | 撤销服务端会话并清 Cookie；要求已验证的同源 Origin |
| `GET /api/admin/v1/overview` | 管理后台只读概览，要求任一管理角色 |
| `GET /api/admin/v1/users` | 用户分页、搜索和状态筛选；要求 `platform_admin` |
| `GET /api/admin/v1/users/{id}` | 用户详情及最近审计；要求 `platform_admin` |
| `PUT /api/admin/v1/users/{id}/status` | 启禁用用户；禁用同事务撤销会话 |
| `PUT /api/admin/v1/users/{id}/roles` | 分配/回收固定管理角色，保护最后平台管理员 |
| `GET /api/admin/v1/audit-events` | 按用户、操作者、时间查询审计；要求 `platform_admin` 或 `auditor` |
| `GET /docs` | `docs.enabled=true` 且有管理会话时重定向到 `/docs/` |
| `GET /docs/` | `docs.enabled=true` 且有管理会话时提供 Swagger UI |
| `GET /api-docs/openapi.json` | `docs.enabled=true` 且有管理会话时返回服务自身的 OpenAPI 3.1 文档 |

示例配置会开启文档，可访问 `http://127.0.0.1:9090/docs/`。`docs.enabled` 缺省为 `false`，关闭时上述文档路径均返回 404。当前文档覆盖认证与管理 API，不包含探针和服务信息路径。

未注册路径统一返回 404，当前不存在任意 URL 或隐式模型转发入口。`/api/admin/v1/**` 和启用后的文档路由先统一认证，匿名返回带 `error.code=unauthenticated` 的 JSON 401；已认证但没有管理角色返回 403，已授权但未注册的管理路由返回 JSON 404。`/healthz`、`/readyz` 保持匿名。

## CLI

`tianqu-cli` 是为 Harness 操作准备的独立 CLI crate，编译后的二进制名为 `tq`：

```bash
cargo run -p tianqu-cli -- --help
cargo build -p tianqu-cli
./target/debug/tq --version
```

当前预留的命令形态：

```bash
tq quota show --user-id <USER_ID>
tq admin recharge --user-id <USER_ID> --amount <AMOUNT>
```

本轮只实现命令树、参数解析、帮助信息和占位分发，不调用额度或充值接口，也不处理凭证。两个业务子命令当前都会输出“尚未实现”并以非零状态退出，金额单位与校验规则等待后续 API 契约确定。

## 管理后台

先启动 Rust 服务，再在另一个终端启动 Vite：

```bash
cargo run
```

```bash
pnpm --dir web install
pnpm --dir web dev
```

访问 `http://127.0.0.1:5173/admin/overview`，未登录会整页跳转 `/auth/login` 并在成功后回到原管理路径。Vite 将 `/api` 与 `/auth` 代理到 `http://127.0.0.1:9090`，前端不读取 `.env`，也不需要额外配置 API 地址。会话 Cookie 为 `HttpOnly`，Token、OIDC 授权码和会话信息不写入 LocalStorage。

生产构建：

```bash
pnpm --dir web build
```

产物位于 `web/dist/`。当前只提供独立前端构建，不把静态文件嵌入 Rust 二进制；生产部署需由同源静态托管/反向代理同时提供 SPA 与网关 API，不能把 SPA 放到未配置跨域安全边界的独立站点。管理后台已包含登录恢复、用户和审计页面，但仍不包含资产 CRUD 或 Casbin 策略编辑。

## 配置

服务仅从启动时当前工作目录的 `config.toml` 加载配置，不读取 `.env` 或 `TIANQU_*` 环境变量。仓库提供的 `config.example.toml` 是可直接复制的本地开发示例，不应写入真实凭证。

| TOML 配置项 | 示例值 | 说明 |
|---|---|---|
| `server.listen_addr` | `"127.0.0.1:9090"` | HTTP 监听地址；生产暴露需另行配置安全边界 |
| `logging.filter` | `"tianqu_gateway=info,tower_http=info"` | `tracing` EnvFilter 表达式 |
| `logging.format` | `"pretty"` | 日志输出格式：`pretty` 或 `json`；缺省为 `pretty` |
| `docs.enabled` | `true` | 是否挂载受管理会话保护的 Swagger UI 与 OpenAPI JSON；缺省为 `false` |
| `database.url` / `database.url_file` | 本地内联 URL / 生产 secret 文件 | PostgreSQL 权威身份存储；两者恰选其一，非回环部署必须用文件，Debug 输出会脱敏 |
| `database.max_connections` | `10` | 单实例共享连接池上限，缺省为 10 |
| `auth.issuer` | `"http://127.0.0.1:5556/dex"` | 审核后的固定 Dex issuer，与 Discovery 返回值必须完全一致 |
| `auth.client_id` | `"tianqu-local"` | Dex 机密客户端 ID |
| `auth.client_secret` / `auth.client_secret_file` | 本地内联 secret / 生产 secret 文件 | Dex client secret；两者恰选其一，非回环部署必须用文件，Debug 输出会脱敏 |
| `auth.public_origin` | `"http://127.0.0.1:5173"` | SPA/API 同源外部入口；回调地址由此派生，写请求 Origin 必须与其一致 |
| `auth.trusted_proxies` | `[]` | 仅这些代理 IP 可提供 `X-Forwarded-For`；代理必须覆盖客户端伪造的同名头 |
| `auth.bootstrap_subject` | `"local-admin-sub"` | 系统没有平台管理员时，首个匹配 `(issuer, sub)` 用户获得 `platform_admin` |
| `auth.session_idle_minutes` | `30` | 会话空闲超时，缺省 30 分钟 |
| `auth.session_absolute_hours` | `8` | 会话绝对超时，缺省 8 小时 |
| `auth.cookie_secure` | `false` | 缺省 `true`；仅回环开发可显式设为 `false` |

`server`、`logging`、`database` 与 `auth` 是实际启动所需配置，`docs` 可省略。缺少身份配置时 `app::run` 会在监听前失败，不存在匿名管理面回退。TOML 语法错误、未知字段、非法监听地址、空日志过滤器、非法日志过滤器、未知日志格式、非法身份 URL/超时或数据库配置都会导致启动失败。非回环部署的 issuer/public origin 必须 HTTPS，并通过权限受控的 secret 文件注入数据库 URL 与 Dex secret（建议仅服务账户可读）；文件只去除末尾换行。既有配置省略 `logging.format` 时仍按 `pretty` 加载。配置仅在启动时加载，修改文件后需要重启服务，当前不支持热更新。

会话 Cookie 使用 `HttpOnly`、`SameSite=Lax`，HTTPS/生产配置必须启用 `Secure`。登录另有 10 分钟有效的预登录 Cookie，回调必须同时匹配其哈希与 `state`，避免 Login CSRF/会话交换；浏览器只持有高熵随机 ID，PostgreSQL 仅保存 SHA-256 哈希。每次管理请求同时检查会话和用户状态，禁用或角色变化立即撤销全部旧会话。Cookie 认证的写操作要求精确同源 `Origin`，存在 `Sec-Fetch-Site` 时也只接受 `same-origin`，认证与管理响应均为 `Cache-Control: no-store`。应用按客户端地址限制登录/回调频率并限制跟踪表大小，生产还应在边缘代理配置按 IP 的全局限流；多实例不能只依赖进程内限流。

当前明确采用仅本地登出：撤销网关会话并清 Cookie，不把原始 ID Token 以 `id_token_hint` 放入登出 URL；Dex/上游企业 IdP 会话由其自身管理，不能用 IdP 登出替代本地撤销。存储故障导致撤销失败时返回 503 并保留 Cookie，允许安全重试。

审计记录包含主体、操作者、结果、`request_id`、结构化变更前后值和首管理员/失败变更事件。当前不采集 IP 或 User-Agent，来源信息需另行确定脱敏策略；审计分区、归档和保留任务也需在生产启用前配置，过期登录事务仅由后续登录操作触发清理。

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

该命令通过 `export-openapi` example 离线导出契约，不启动服务，也不要求存在 `config.toml`，随后重新生成 TypeScript 类型。`make api-check` 分别检查两个生成文件是否最新；`make verify-all` 已包含此检查。这里的契约生成不等于总体设计中尚未实现的第三方 OpenAPI 资产导入或 REST 转 MCP 能力。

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

## 模块边界

以下为**当前工程结构**；COLA × Rust 的依赖规则、按需拆 crate 门槛和后续扩展方式以[架构与 AI 编码规范](docs/architecture.md)为准，不为套用目录而创建空模块。

```text
crates/
├── tianqu-gateway/
│   ├── src/
│   │   ├── main.rs                 # 网关进程入口
│   │   ├── app.rs                  # 监听、HTTP 装配与优雅停机
│   │   ├── config.rs               # TOML 配置加载及校验
│   │   ├── state.rs                # 就绪状态与部署侧服务元数据
│   │   ├── telemetry.rs            # tracing 初始化；OTel 后续独立接入
│   │   ├── lib.rs                  # 公开 facade；内部分层模块不直接暴露
│   │   ├── domain/identity.rs      # 主体、用户状态、管理角色与最后管理员 invariant
│   │   ├── application/
│   │   │   ├── control/            # 只读概览查询
│   │   │   └── identity/           # 登录/会话/用户用例与消费方 Port
│   │   └── adapter/
│   │       ├── inbound/http/
│   │       │   ├── router.rs       # 根路由与通用中间件
│   │       │   ├── system.rs       # 服务信息与探针 Handler/DTO
│   │       │   ├── openapi.rs      # 网关自身 OpenAPI 契约聚合
│   │       │   ├── auth/           # OIDC 回调、会话、认证与同源校验
│   │       │   └── control/        # 用户/角色/审计 DTO、Handler 和子路由
│   │       └── outbound/
│   │           ├── oidc.rs         # Dex Discovery、PKCE 与 ID Token 验证
│   │           └── postgres/       # SQL、Row 映射、事务与迁移执行
│   ├── migrations/                 # 用户/组/角色/会话/登录事务/审计表
│   ├── examples/
│   │   └── export-openapi.rs       # 离线导出 OpenAPI JSON
│   └── tests/                      # 网关路由、文档与生成契约集成测试
└── tianqu-cli/
    ├── src/
    │   ├── main.rs       # tq 二进制入口与退出码
    │   ├── cli.rs        # Clap 顶层参数与命令树
    │   └── commands/     # 用户额度与管理命令骨架
    └── tests/            # CLI 进程级测试

web/
├── openapi.json          # 由 Rust 契约导出的 OpenAPI 3.1 文档
├── src/app/              # Provider、路由与管理布局
├── src/features/         # 按业务功能内聚页面、请求和类型
├── src/shared/           # 跨功能复用的请求层、生成类型与组件
└── src/test/             # Vitest 初始化与测试渲染工具
```

后续领域、应用与适配器模块的划分以[架构与 AI 编码规范](docs/architecture.md)为准，并按真实能力按需创建。认证与授权必须分开，REST 转 MCP 必须采用审核后的固定映射，模型与凭证配置不得由调用方任意覆盖。

## 许可证

本项目采用 [MIT License](LICENSE)，版权署名见许可证原文。
