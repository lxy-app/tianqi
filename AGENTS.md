# AGENTS.md

本文件适用于整个仓库，是 AI 编码代理的入口约束。完整规范以 [docs/architecture.md](docs/architecture.md) 为准；开始修改前必须阅读该文第 0、2、3、9 节，并阅读 `README.md` 与拟修改代码/测试。涉及认证、授权、MCP、流式转发、存储或写操作时，还必须阅读 `rust-ai-gateway-design.md` 对应章节。

## 1. 先区分现状与规划

当前只有两个显式 workspace 成员：

- `tianqi-gateway`：库 + 默认服务二进制，Rust 路径为 `tianqi_gateway`。
- `tianqi-cli`：独立的 `tq` 二进制，当前不调用 gateway。

当前已具备工程基线、探针、请求 ID、基础 Trace、优雅停机、只读 overview API，以及由 `utoipa` 生成、经 `docs.enabled` 控制展示的 OpenAPI/Swagger UI。`web/openapi.json` 与 `web/src/shared/api/generated.ts` 是生成契约。当前还具备 Dex OIDC、PostgreSQL 服务端会话、管理面认证、用户/固定管理角色/状态管理和审计查询；模型、Provider、Channel、路由资产每个只有一份当前定义，支持创建、编辑直接保存生效、禁用和本地完整快照，不再提供资产版本、版本差异、发布/人工审核状态、遗留草稿或全局 release。管理后台 `/admin/assets` 已提供对应列表、详情、编辑、禁用和当前实例快照状态。Provider 保存唯一协议、固定 Base URL 和供应商模型目录；Channel 保存 Provider 引用、账号/套餐标签与渠道模型映射，并可保存多条由服务端全局主密钥加密的 API Key（label、Origin 绑定和启禁用状态）；路由候选绑定具体 Channel 与 ChannelModel，快照校验唯一执行目标。模型发现按当前 Channel 及其 Provider 连接/Origin 解析存储凭证并使用受控 OpenAI/Anthropic 上游调用。`POST /v1/messages` 已实现 Anthropic Messages 与 OpenAI Compatible（Chat Completions 转换）Channel 的文本、用户 base64 图片与工具调用非流式/SSE 转发，并按 ProviderModel 输入模态过滤路由候选、OIDC UserInfo 与受控自助 API Key 双认证、用户组逐模型授权、按模型定价币种（CNY/USD）扣减的货币余额和 PostgreSQL 用量流水，详见 `docs/messages.md`。MCP 只读 MVP 已实现：REST API/固定 GET Operation、工具不可变版本、服务不可变 Release、完整组级策略 Release 的管理 API 与管理后台 `/admin/mcp` 控制面页面（写操作仅 `platform_admin`），以及 `POST /mcp/{service}` 的 Streamable HTTP `initialize`/`tools/list`/`tools/call`、逐请求认证、服务使用与工具版本级调用授权、固定只读 REST 映射、运行时快照、执行记录和管理审计，详见 `docs/mcp.md`。多 Key 调度/冷却、KMS/Vault 托管密钥、MCP 写工具/审批/幂等/对账、上游凭证注入、OpenAPI 自动导入、用户 human/digital 类型、AgentRef、ABAC、MCP 配额/限流/并发隔离、Casbin、Redis、OTel 导出仍未实现，不得把设计文档中的候选能力写成现状。

`/v1/chat/completions` 等未注册路径返回 404 是刻意行为，不是遗漏；`/v1/messages` 与 `/mcp/{service}` 已分别按 `docs/messages.md`、`docs/mcp.md` 注册。`readyz` 同时反映停机状态和资产快照是否存在且未陈旧，不检查 Provider 上游；管理 API 与启用后的文档默认要求管理会话，探针保持匿名；登出仅撤销网关本地会话，不把 ID Token 放入 URL。CLI 的 quota/recharge 是必须失败退出的占位命令；后端余额单位为 micro（10⁻⁶ 主单位），调额契约为 `currency + delta_micros`，CLI 尚未接入。

## 2. 强制架构边界

采用轻量 COLA：**模块优先，crate 后置**。

```text
start → inbound adapter → application → domain
                              ↓
                            port
                              ↑ 实现
                      outbound adapter
                              ↑ 装配
                            start
```

- Domain 不依赖 Application/Adapter，也不依赖 Axum、Tokio、SQLx、reqwest 或具体 SDK。
- Application 编排用例、事务和授权/配额顺序，只通过内部 Port 访问外部资源。
- Inbound Adapter 负责 DTO、协议校验、HTTP/MCP/CLI 映射，不直接访问数据库或上游。
- Outbound Adapter 实现 Port，负责 SQL、Provider、REST、Redis、KMS 等技术细节。
- Port trait 定义在消费它的 Application/Domain 模块，不定义在具体实现侧。
- 具体资源只在 `main.rs` / `app.rs` 创建和注入；`AppState` 不是全局 Service Locator。
- DTO、Command/Query、Domain、Row/Record 分离并显式转换。
- OpenAPI 注解只归 Inbound DTO/Handler/契约聚合模块；不得手改 `web/openapi.json` 或 `web/src/shared/api/generated.ts`。
- 不创建空分层、无收益 trait、`common/utils` 堆放区或一套平行的重复路由。

Gateway 基线已迁移到 `adapter::inbound::http` 与 `application::control`，后续修复直接使用新路径；crate 根的 `router`、`openapi`、`control::router` 仅是 `lib.rs` facade re-export，不得在那里添加实现或重建旧目录。新增 `llm`、`mcp` 等完整能力继续使用目标结构。

## 3. Rust 与安全红线

- 保持 Rust 2024 / Rust 1.95.0 和 workspace `unsafe_code = "forbid"`。
- 不为绕过借用检查而机械 clone、加锁、全局化或删除 `Send` 约束。
- 不持锁跨 `.await`，不无界 `tokio::spawn`，不每请求创建连接池，不无界缓冲流。
- 流式调用必须考虑背压、取消、首字节/空闲/总超时；已开始输出后不得默认拼接降级。
- 默认拒绝，认证与授权分离；`tools/list` 过滤不能代替每次 `tools/call` 授权。
- 禁止任意 URL/method/body 转发；上游目标和凭证只能来自已登记并启用的资产。
- PostgreSQL 才是权威业务存储；Redis 只存可重建或短时数据。
- 非幂等写调用超时后记录 `unknown` 并先对账，不盲目重试。
- 不记录 Prompt、请求体、Authorization、API Key、凭证或 URL 查询参数；Metrics 不使用高基数身份标签。
- 请求路径的可失败输入不用 `unwrap/expect`；Domain/Application 使用具体错误类型，HTTP 映射只留在适配层。
- 占位功能不得返回成功；未运行的验证不得声称通过。

## 4. 标准变更流程

1. 阅读现有调用链和测试，区分 bug、契约变更、新用例、新适配器或纯重构。
2. 编码前简述：`入口 → Application → Domain/Port → Outbound`、公开契约、安全/事务影响和测试。
3. 实现最小垂直切片，不顺手重构无关代码。
4. 新 Domain 规则写纯单元测试；Application 用 fake port；API/CLI 写公开契约和失败路径测试。
5. 同步 OpenAPI/TypeScript 生成契约、前端类型、README、示例配置和架构文档（若涉及）。
6. 检查最终 diff，并报告实际运行的命令、结果和未运行项。

需求缺少 Token 格式、金额单位、授权规则、上游地址等关键事实时，先询问或明确阻塞，不自行发明。

## 5. 新增 crate 的额外要求

当前不是按层拆 crate。确有复用或强制边界需求时，必须：

- 把新 crate 加入根 `Cargo.toml` 的显式 `members`，按需处理 `default-members`。
- 显式继承 package 字段和 `[lints] workspace = true`。
- 保持 Application/Domain 不依赖 Infrastructure。
- 注意 `CARGO_PKG_NAME` / `CARGO_PKG_VERSION` 会随 crate 改变；服务元数据应由组合根注入。
- 检查 `include_str!` 相对路径和 `CARGO_BIN_EXE_tq` 等测试耦合。

## 6. 验证

Rust 或 workspace 配置变更后，在根目录运行：

```bash
make verify
```

涉及管理 API、OpenAPI 或 `web/` 时运行：

```bash
make verify-all
```

有意修改 HTTP 契约时，先执行 `make api-generate` 并审查生成差异，再执行 `make api-check`；不得手工编辑生成文件。`make verify` 覆盖整个 Rust workspace 的格式、check、test、clippy 和 build，`make verify-all` 还覆盖 API 契约和前端。不要把无参数 `cargo test` 当作 workspace 全量验证。因环境无法执行时，在交付中明确列出未运行项。

## 7. 交付说明

至少包含：完成内容、最终调用链、公开契约变化、安全/兼容影响、测试变化、实际验证结果、未运行检查和仍需人工确认的事项。完整检查清单见 [docs/architecture.md](docs/architecture.md) 第 11 节。
