# 天衢 AI 网关

天衢 AI 网关是统一模型 Provider 与企业 REST 能力接入的中间件项目。本仓库依据[总体设计](rust-ai-gateway-design.md)建设，当前处于**工程基线**阶段，不代表模型代理、REST 转 MCP、授权或生产安全能力已经完成。

架构分层、依赖方向、代码落位和变更检查清单见[架构与 AI 编码规范](docs/architecture.md)；AI Agent 从仓库根目录的 [AGENTS.md](AGENTS.md) 进入并遵循对应约束。

## 当前范围

- Cargo workspace 包含 `tianqu-gateway` 服务与 `tianqu-cli` 命令行工具。
- 网关使用 Rust 2024 + Tokio + Axum，基于 `config-rs` 加载 TOML 配置并记录结构化 `tracing` 日志，支持 `pretty` 与 `json` 输出。
- CLI 编译产物名为 `tq`，当前仅提供命令解析与未实现占位分发。
- 服务信息、存活探针和就绪探针。
- 请求 ID、基础 HTTP Trace、panic 隔离和优雅停机。
- React 19 + antd 6 + Vite 管理后台，以及只读服务概览 API。
- 基于 utoipa 的 OpenAPI 3.1 契约、可配置 Swagger UI 和前端 TypeScript 类型生成。
- Rust 单元测试、路由级集成测试和 React 组件测试。

当前明确不包含真实 Provider 转发、MCP 协议、OIDC、Casbin、PostgreSQL、Redis、KMS/Vault 或 OpenTelemetry 导出。这些能力按[可行性评估](docs/feasibility-assessment.md)中的验证顺序接入。

## 环境要求

仓库通过 `rust-toolchain.toml` 使用 Rust 1.95.0，并需要 `rustfmt` 与 `clippy` 组件。管理前端需要 Node.js 22.12+ 与 pnpm 10+。

## 启动

```bash
cp config.example.toml config.toml
cargo run
```

workspace 默认成员为 `tianqu-gateway`，因此根目录的 `cargo run` 仍启动网关，也可显式执行 `cargo run -p tianqu-gateway`。

示例配置监听 `127.0.0.1:8080`。验证：

```bash
curl http://127.0.0.1:8080/
curl http://127.0.0.1:8080/healthz
curl http://127.0.0.1:8080/readyz
```

| 路径 | 用途 |
|---|---|
| `GET /` | 服务名称、版本与工程状态 |
| `GET /healthz` | 进程存活检查 |
| `GET /readyz` | 服务就绪检查；停机开始后返回 503 |
| `GET /api/admin/v1/overview` | 管理后台只读概览，返回真实服务版本与就绪状态 |
| `GET /docs` | `docs.enabled=true` 时重定向到 `/docs/` |
| `GET /docs/` | `docs.enabled=true` 时提供 Swagger UI |
| `GET /api-docs/openapi.json` | `docs.enabled=true` 时返回服务自身的 OpenAPI 3.1 文档 |

示例配置会开启文档，可访问 `http://127.0.0.1:8080/docs/`。`docs.enabled` 缺省为 `false`，关闭时上述文档路径均返回 404。当前文档只覆盖管理 API，不包含探针和服务信息路径。

未注册路径统一返回 404，当前不存在任意 URL 或隐式模型转发入口。未注册的管理 API 返回带 `error.code` 和 `error.message` 的 JSON 404。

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

访问 `http://127.0.0.1:5173/admin/overview`。Vite 将 `/api` 代理到 `http://127.0.0.1:8080`，前端不读取 `.env`，也不需要额外配置 API 地址。

生产构建：

```bash
pnpm --dir web build
```

产物位于 `web/dist/`。当前只提供独立前端构建，不把静态文件嵌入 Rust 二进制，也不包含登录、资产 CRUD、策略编辑或审计页面。

## 配置

服务仅从启动时当前工作目录的 `config.toml` 加载配置，不读取 `.env` 或 `TIANQU_*` 环境变量。仓库提供的 `config.example.toml` 是可直接复制的本地开发示例，不应写入真实凭证。

| TOML 配置项 | 示例值 | 说明 |
|---|---|---|
| `server.listen_addr` | `"127.0.0.1:8080"` | HTTP 监听地址；生产暴露需另行配置安全边界 |
| `logging.filter` | `"tianqu_gateway=info,tower_http=info"` | `tracing` EnvFilter 表达式 |
| `logging.format` | `"pretty"` | 日志输出格式：`pretty` 或 `json`；缺省为 `pretty` |
| `docs.enabled` | `true` | 是否挂载 Swagger UI 与 OpenAPI JSON；配置节或字段缺省为 `false` |

`server` 与 `logging` 配置节必须存在，`docs` 可省略。TOML 语法错误、未知字段、非法监听地址、空日志过滤器、非法日志过滤器或未知日志格式都会导致启动失败。既有配置省略 `logging.format` 时仍按 `pretty` 加载。配置仅在启动时加载，修改文件后需要重启服务，当前不支持热更新。

当前 Swagger UI 和 OpenAPI JSON 没有独立认证。示例配置仅用于回环地址上的本地开发；在不可信网络或生产环境应保持 `docs.enabled=false`，直到接入管理端认证边界。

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
│   │   ├── application/
│   │   │   └── control/
│   │   │       ├── mod.rs          # 管理用例入口
│   │   │       └── overview.rs     # 纯应用查询与 OverviewView
│   │   └── adapter/inbound/http/
│   │       ├── router.rs           # 根路由与通用中间件
│   │       ├── system.rs           # 服务信息与探针 Handler/DTO
│   │       ├── openapi.rs          # 网关自身 OpenAPI 契约聚合
│   │       └── control/            # 管理面 DTO、Handler、错误和子路由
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
