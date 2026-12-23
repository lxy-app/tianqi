# 前端体验优化与 Token 数据统计方案

> 文档状态：部分实施（P0–P2 已落地，P3 未实施）
> 日期：2026-12-22
> 适用范围：管理后台 `/admin` 与用户控制台 `/console`
> 约定：本文严格区分**现状**（已在代码中核实，附文件与行号）与**规划**（本文提出、尚未实现）。规划内容不得当作现有能力对外描述。

## 实施记录（2026-12-23）

- 已实现用户端 `/console/usage` 的余额解释、汇总卡、Token/扣费趋势、按模型分布、模型下钻、明细筛选和请求详情抽屉。
- 已实现 `GET /api/me/v1/usage/summary`、用量明细筛选，以及管理端 `/admin/usage`、用户/模型榜单和用户详情按需加载的统计区块。
- 已实现 `GET /api/admin/v1/usage/summary`、`GET /api/admin/v1/usage/breakdown`，权限保持 `platform_admin`/`auditor`；统计固定 Asia/Shanghai，实时 SQL 聚合并新增索引。
- 用户详情统计采用按需加载，避免打开详情就执行大范围聚合；统计请求使用应用层 5 秒超时，未新增数据库 `statement_timeout` 配置。
- 用户端模型分布不返回内部资产 UUID；管理端榜单保留 `logical_model_id` 用于筛选和下钻。
- P3 仍未实施：渠道/凭证、用户组/路由维度、按 API Key 分布、余额流水、告警/对账、CSV 导出、预聚合和上游成本对账。

## 0. 结论与建议

1. **最大的缺口是数据不可见，不是视觉。** 管理端今天没有任何 Token/用量页面；用户端只有余额卡片和一张不可筛选的明细表。`message_calls` 已记录的四档 Token、冻结单价、预留/扣费/依据、状态、错误码、TTFT/耗时，以及渠道、路由、用户组、API Key 归因基本没有出口；`money_ledger` 的余额变动流水没有任何接口暴露。
2. **已有接口先接上，再谈新增。** `GET /api/admin/v1/users/{id}/usage` 已存在，`platform_admin`/`auditor` 可读，返回比用户端更丰富的归因字段，但前端从未调用。P0 只改前端即可让管理员看到 Token 明细。
3. **统计口径必须先定死。** 四条底线：`NULL` 用量不等于 0；`pending`/`unknown` 不进成功率分母但单列"占用中预留"；CNY 与 USD 永不合并；按预留扣费的金额单列，不与按用量扣费混成一个"成本"。
4. **建议四期推进**：P0 零后端改动的一致性与已有接口接入；P1 用户视角汇总、趋势、按模型分布；P2 管理视角用量分析（用户 + 模型）；P3 渠道/凭证、用户组/路由、流水、导出等扩展。
5. **本期范围已确认**：时区固定 Asia/Shanghai；管理维度只做用户 + 模型；用户侧只做汇总、趋势、按模型分布；实时 SQL 聚合加索引，不做预聚合；管理端用量仅 `platform_admin`/`auditor` 可见；不做导出。
6. **导航与一致性问题与统计功能解耦，建议在 P0 一并处理**：四个侧边栏入口指向同一页面的双重导航、页面标题硬编码在布局、重复标题、金额与枚举展示不统一。

## 1. 背景、目标与范围

### 1.1 背景

网关已经具备完整的调用记账能力（`docs/messages.md` §4、`docs/currency-billing-design.md`），但前端只把它以"逐行明细"的形式露出来。用户和管理员都无法回答"用了多少 Token、花了多少钱、花在哪里、为什么这笔这么贵"。

### 1.2 目标

| 视角 | 目标 | 可度量结果 |
|---|---|---|
| 用户 | 一屏内回答"还剩多少、本期用了多少、花在哪" | 进入页面即见余额、汇总、趋势；3 次点击内下钻到某模型的明细 |
| 管理员 | 回答"谁用了多少、哪个模型最贵、有没有异常" | 用量分析页按用户、按模型两个维度定位；用户详情页可看该用户 Token 明细 |
| 平台 | 统计数字可对账、可解释 | 汇总 = 明细求和 = 账本结算净额（按币种），口径写入本文并有测试 |

### 1.3 目标用户与场景

| 角色 | 典型问题 | 今天的回答方式 | 目标体验 |
|---|---|---|---|
| 平台管理员 | 谁在消耗 Token？哪个模型最贵？有没有异常扣费？ | 无法回答，无页面 | 用量分析页：汇总 → 按用户/按模型 → 下钻 |
| 审计员 | 某用户某时间段的调用与扣费是否合理 | 无法回答，无页面 | 用户详情页用量区块 + 明细筛选 |
| 普通用户 | 我还剩多少钱？本月用了多少？花在哪个模型？ | 逐页翻明细表，心算 | 余额 + 汇总卡 + 趋势 + 模型分布 |
| 普通用户 | 这笔为什么这么贵？ | 只看到一个金额 | 详情抽屉展示冻结单价、扣费依据与计算算式 |

### 1.4 本期范围

**做**：

- 前端一致性、导航与信息架构整理（P0）
- 管理端接入已有用户用量接口（P0）
- 用户视角：汇总、趋势、按模型分布、明细筛选（P1）
- 管理视角：用量分析页，按用户 + 按模型，汇总与趋势（P2）

**不做（后续候选）**：

- 渠道/凭证、用户组/路由维度（数据已记录，接口未暴露）
- 按 API Key 分布（数据已记录，用户端接口未返回）
- 余额变动流水（`money_ledger` 无接口）
- 低余额/负余额主动告警、阈值配置、对账工具
- CSV 导出
- 日级预聚合与定时任务
- 上游账单对账与毛利分析（系统内没有上游账单数据）
- 跨用户的全局调用明细列表

### 1.5 成功标准

见 §7。核心三条：数字对得上、任务走得通、每个状态都有设计。

## 2. 现状核查（事实）

### 2.1 数据与接口

| 能力 | 现状 | 证据 |
|---|---|---|
| 调用记账 | `message_calls` 记录主体、认证方式、API Key、逻辑模型、路由/快照/渠道/渠道模型/凭证、命中组、路由选择、状态、错误码、四档 Token、`usage_source`、币种与四档冻结单价、预留/扣费/依据、创建/首字节/结束时间、TTFT、耗时 | `crates/tianqi-gateway/migrations/20261217000008_messages.sql:48-88`、`20261219000011_currency_billing.sql:44-77` |
| 余额与流水 | `money_accounts`（余额/预留）、`balance_adjustments`（人工调额，含 `operation_id`、`actor_user_id`）、`money_ledger`（预留/结算/释放/调整及事后余额） | `20261219000011_currency_billing.sql:18-96` |
| 用户端用量 | `GET /api/me/v1/usage` 仅支持 `page`/`page_size`；响应含 19 个字段，含冻结定价、`usage_source`、`auth_method`、首字节/结束时间 | `crates/tianqi-gateway/src/adapter/inbound/http/account/dto.rs:199-313` |
| 管理端用量 | `GET /api/admin/v1/users/{id}/usage` 已存在，额外返回 `api_key_id`、`channel_id`、`route_id`、命中组、路由选择与优先级；`platform_admin`/`auditor` 可读 | `adapter/inbound/http/control/governance.rs:200-217`、`application/llm/governance.rs:176-204` |
| 汇总/趋势/分布 | **不存在**。没有聚合接口、统计表或定时任务 | Port 只有 `usage(user_id, page, page_size)`（`application/llm/port.rs:174`）；查询实现见 `adapter/outbound/postgres/governance.rs:782-817` |
| 余额流水接口 | **不存在** | `money_ledger` 无读取路径 |
| 索引 | `(user_id, created_at DESC, id DESC)`、`(request_id)`、`(credential_id, created_at DESC) WHERE credential_id IS NOT NULL` | `20261217000008_messages.sql:83-88` |
| 对账 | 无自动对账任务；`unknown` 调用一直持有预留 | `docs/messages.md` §4、`docs/currency-billing-design.md` §8 |

### 2.2 前端

| 页面 | 现状 | 证据 |
|---|---|---|
| `/console/usage` | 余额卡片（CNY/USD 并列）+ 11 列明细表（横向滚动 1250px），无汇总、无趋势、无筛选、无排序；Request ID 需点"查看"在弹窗中才可见 | `web/src/features/account/UsagePage.tsx:43-182` |
| `/console/models` | 每个模型一张卡片，卡片内嵌大段 curl 与四档定价 | `web/src/features/account/ModelsPage.tsx:9-91` |
| `/admin/overview` | 只有服务状态、当前阶段、服务信息与一段说明文字，无任何运行指标 | `web/src/features/overview/OverviewPage.tsx:41-115` |
| `/admin/users/:id` | 身份、角色、API Key 策略、余额调整、最近审计；**没有用量** | `web/src/features/users/UserDetailPage.tsx:529-669`；`features/users/api.ts` 无 usage 调用 |
| 导航 | 侧边栏 9 项 4 组，其中"模型/模型供应商/渠道/路由策略"四项都跳到 `/admin/assets?tab=…`，页面内又有 4 个 Tabs | `web/src/app/layouts/AdminLayout.tsx:85-154`、`features/assets/AssetsPage.tsx:296-312` |
| 页面标题 | 硬编码在布局的嵌套三元表达式中；资产详情统一显示"资产详情"；无面包屑 | `web/src/app/layouts/AdminLayout.tsx:289-305` |
| 展示口径 | 金额去尾零、无千分位；状态/依据/认证方式直接显示英文原值；时间用浏览器本地时区且不标注 | `web/src/shared/money.ts:12-43`、`features/account/UsagePage.tsx:31-35`、`shared/components/DateTimeText.tsx:15` |
| 依赖 | React 19 + antd 6 + TanStack Query 5；**无图表库、无导出能力** | `web/package.json` |

### 2.3 核查方式与局限

本次为代码级核查（路由、页面、DTO、迁移、SQL、文档）。未做真实浏览器走查：桌面浏览器访问授权超时，因此视觉层级、响应式与动效结论来自代码而非截图。评审时建议补一次真机走查（桌面 + 移动端 + 深色模式）。

## 3. 体验评审：问题清单

严重程度：**高** = 阻断核心任务或关键数据不可见；**中** = 明显影响效率、信任或一致性；**低** = 打磨项。

### 3.1 高

| 编号 | 问题 | 影响 | 证据 | 建议 |
|---|---|---|---|---|
| H1 | 管理端没有任何 Token/用量页面，已有接口未接入 | 管理员与审计员无法回答任何用量、成本问题 | `features/users/api.ts` 无 usage；`UserDetailPage.tsx` 无用量区块 | P0 在用户详情接入明细；P2 新增 `/admin/usage` |
| H2 | 用户用量页无汇总、趋势、分布 | 用户不知道本期用了多少、花在哪，只能心算 | `UsagePage.tsx:121-182` | P1 汇总卡 + 趋势 + 按模型分布 |
| H3 | 用户明细不可筛选（接口只有分页） | 无法定位某时间段、某模型、异常或按预留扣费的调用 | `account/dto.rs:199-215` | P1 增加 `from`/`to`/`logical_model`/`status`/`charge_basis` |
| H4 | 余额语义不清：可用、余额、预留并列且无解释；双币种不换汇未说明；负余额（会阻断后续调用）无任何提示 | 用户遇到余额不足被拒时无处可查原因，信任度低 | `UsagePage.tsx:123-150`；`docs/messages.md` §4 末次透支口径 | P0 补文案与状态；负余额在卡片上显示状态（仅状态展示，不含告警） |
| H5 | 运行概览没有任何运行指标 | 管理员首屏得不到运营信息 | `OverviewPage.tsx:41-115` | P2 在概览加"今日关键指标"并链接到用量分析 |

### 3.2 中

| 编号 | 问题 | 影响 | 证据 | 建议 |
|---|---|---|---|---|
| M1 | 资产导航双重：四个侧边栏入口指向同一页面的四个 Tabs | 当前位置依赖 query 判断，认知负担与维护成本高 | `AdminLayout.tsx:85-131` + `AssetsPage.tsx:296-312` | 侧边栏合并为"模型接入"可展开子菜单，或只保留一个入口 |
| M2 | 页面标题硬编码在布局；资产详情统一显示"资产详情"；无面包屑 | 新增页面必须改布局；详情页定位困难 | `AdminLayout.tsx:289-305` | 导航配置化 + 页面内统一 `PageHeader`（标题、面包屑、操作区） |
| M3 | 标题重复：访问治理页自绘 H3，与布局头部标题重复 | 视觉冗余 | `AccessGovernancePage.tsx:114` | 统一由 `PageHeader` 渲染 |
| M4 | 列表页首屏整页 loading，筛选器在加载期间消失 | 首屏闪烁与布局跳动 | `UsersPage.tsx:80-96`、`AuditEventsPage.tsx:78-91` | 骨架屏保留筛选器与表头 |
| M5 | 详情弹窗未展示接口已返回的字段：冻结单价四档、`usage_source`、`auth_method`、首字节/结束时间 | 用户无法核对扣费计算，管理员无法判断用量数据质量 | `UsagePage.tsx:184-274` 对比 `account/dto.rs:227-247` | P0 详情改为抽屉并补齐字段与扣费算式 |
| M6 | "按预留扣费"与 `unknown` 状态没有解释 | 按预留扣费金额通常是实际成本的数倍，用户只看到一个偏高的数字；`unknown` 长期占用预留 | `docs/currency-billing-design.md` §8；`UsagePage.tsx:31-35,246-255` | P0 状态与依据中文化 + 一句话解释；P1 明细支持只看这类调用 |
| M7 | 审计与用户列表展示裸 UUID、审计详情是裸 JSON | 不可读、不可复制、无法定位到人 | `AuditEventsPage.tsx:20-55,150-159`、`UserDetailPage.tsx:63-79` | 用户显示为"姓名 + 邮箱 + 可复制 ID"，详情 JSON 结构化 |
| M8 | 状态、扣费依据、认证方式、审计结果直接显示英文原值 | 与中文界面不一致 | `UsagePage.tsx:53`、`AuditEventsPage.tsx:39-41` | 统一枚举映射（附录 A） |
| M9 | 时间用浏览器本地时区且不标注 | 跨团队对账易误读；统计口径无法与明细对齐 | `DateTimeText.tsx:15` | 统一格式并显式标注 UTC+8 |
| M10 | 无图表能力 | 趋势与分布无法实现 | `web/package.json` | 见 §4.6.2 选型 |
| M11 | 控制台布局使用大量内联样式，与管理后台的 CSS 变量体系不一致 | 维护成本与视觉漂移 | `ConsoleLayout.tsx:60-131` | 迁入 `global.css` 的同一套 token |
| M12 | 我的模型页每张卡片内嵌大段 curl | 模型多时首屏冗长，定价信息被挤到下方 | `ModelsPage.tsx:9-91` | 定价表优先，curl 折叠为"接入示例" |

### 3.3 低

| 编号 | 问题 | 证据 | 建议 |
|---|---|---|---|
| L1 | 金额格式不统一：去尾零、无千分位（`¥12.5`、`¥0.000123`） | `shared/money.ts:12-19` | 统一格式化规则（§4.6.3） |
| L2 | Token 无紧凑格式，大数难读 | `UsagePage.tsx:23-25` | 卡片用"万/亿"，表格用千分位 |
| L3 | 明细表无排序、无固定列、无密度档 | `UsagePage.tsx:160-180` | 固定首列、右对齐数字、小号密度 |
| L4 | 无"数据截至时间"标注 | — | 汇总响应带 `generated_at`，页面显示 |
| L5 | 移动端仅靠 flex wrap，无专门适配 | `ConsoleLayout.tsx`、`global.css:519-601` | 卡片栅格与表格横向滚动策略统一 |

## 4. Token 数据统计方案

### 4.1 指标口径（指标字典）

所有指标基于 `message_calls`，时间范围为左闭右开 `[from, to)`。

#### 4.1.1 时间与分桶

- 存储为 UTC；**统计时区固定 Asia/Shanghai（UTC+8）**，服务端不接受客户端时区参数，避免同一账号在不同设备看到不同自然日。
- 自然日按 UTC+8 切分；小时桶按整点切分。
- 默认范围：近 30 天（避免月初出现空图）；预设：今日、近 7 天、近 30 天、本月、自定义。
- 上限：按天 ≤ 90 天；按小时 ≤ 7 天。超限返回 400，前端禁用更早的日期并提示。
- 趋势桶必须补零，保证 X 轴连续。

#### 4.1.2 请求

| 指标 | 定义 |
|---|---|
| `calls_total` | `COUNT(*)` |
| `calls_succeeded` / `failed` / `incomplete` / `unknown` / `pending` | `COUNT(*) FILTER (WHERE status = …)` |
| `success_rate` | `calls_succeeded / (calls_succeeded + calls_failed + calls_incomplete)`；分母为 0 时为 `null`，显示"—" |
| `calls_missing_usage` | `COUNT(*) FILTER (WHERE usage_source = 'missing')` |
| `calls_partial_usage` | `COUNT(*) FILTER (WHERE usage_source = 'partial')` |

口径说明：`pending` 与 `unknown` 不是终态，不进成功率分母，单独展示；`incomplete` 计入失败侧。

#### 4.1.3 Token（已确认 Token）

| 指标 | 定义 |
|---|---|
| `tokens_input` / `output` / `cache_creation_input` / `cache_read_input` | `SUM(对应列)`；`SUM` 忽略 `NULL` |
| `tokens_total` | 四档之和 |
| `calls_with_usage` | `COUNT(*) FILTER (WHERE usage_source <> 'missing')` |
| `cache_hit_rate` | `SUM(cache_read_input_tokens) / SUM(input_tokens + cache_creation_input_tokens + cache_read_input_tokens)`，仅统计三档均非 `NULL` 的调用；分母为 0 时为 `null` |
| `avg_tokens_per_call` | `tokens_total / calls_with_usage`；分母为 0 时为 `null` |

口径说明：

- **`NULL` 不等于 0。** 用量缺失的调用不贡献 Token，只计入 `calls_missing_usage`；页面统一标注"已确认 Token"。
- 四档都参与计价，因此 `tokens_total` 即计费 Token，但按预留扣费的调用没有 Token，不在此列。

#### 4.1.4 金额（按币种，永不跨币种求和）

| 指标 | 定义 |
|---|---|
| `charged_micros` | `SUM(charged_micros)` |
| `charged_by_usage_micros` | `SUM(charged_micros) FILTER (WHERE charge_basis = 'usage')` |
| `charged_by_reservation_micros` | `SUM(charged_micros) FILTER (WHERE charge_basis = 'reservation')` |
| `calls_charged_none` | `COUNT(*) FILTER (WHERE charge_basis = 'none')` |
| `calls_unsettled` | `COUNT(*) FILTER (WHERE charged_micros IS NULL)` |
| `reserved_outstanding_micros` | `SUM(reserved_micros) FILTER (WHERE status IN ('pending','unknown'))` |
| `avg_charged_per_call` | `charged_micros / COUNT(charged_micros IS NOT NULL)` |
| `reservation_charge_ratio` | `charged_by_reservation_micros / charged_micros` |

口径说明：

- 按预留扣费的金额是"输入字节数 + 输出上限"的上界，通常是实际成本的数倍（`docs/currency-billing-design.md` §8）。**必须单列，不能与按用量扣费合并成一个"成本"数字。**
- `reserved_outstanding_micros` 是被 `pending`/`unknown` 调用冻结的金额；当前没有自动对账，会一直占用，必须让管理员看见。
- 金额一律 micro 整数，字段带 `_micros` 后缀；前端负责格式化。

#### 4.1.5 性能

仅统计 `status = 'succeeded'` 且字段非空的调用。

| 指标 | 定义 |
|---|---|
| `ttft_p50_ms` / `ttft_p95_ms` | `percentile_cont(0.5 / 0.95) WITHIN GROUP (ORDER BY ttft_ms)` |
| `duration_p50_ms` / `duration_p95_ms` | 同上，`duration_ms` |

样本不足（< 20 条）时只展示 p50，并在提示中说明样本量。

#### 4.1.6 维度

本期两个维度：

- **模型**：按 `logical_model_id` 聚合（稳定标识），同时返回调用时冻结的 `logical_model` 文本与当前显示名。模型 ID 可在编辑时修改，按文本聚合会把同一模型的历史调用拆成两行。
- **用户**（仅管理端）：按 `user_id` 聚合，返回显示名与邮箱。

#### 4.1.7 明确不做

- 不做跨币种换算或合计。
- 不把 `pending`/`unknown` 的预留金额算作已消费。
- 不对缺失用量做估算或补零。
- 不按 Prompt、请求体或响应内容做任何统计（系统也不存储这些内容）。

### 4.2 用户视角

#### 4.2.1 页面结构

页面：`/console/usage`，标题"额度与用量"。

```text
┌────────────────────────────────────────────────────────────────────────────┐
│ 额度与用量                              时区 UTC+8 · 数据截至 12-22 14:40   │
│ [今日] [近 7 天] [近 30 天] [本月] [自定义 ≤ 90 天]                         │
├────────────────────────────────────────────────────────────────────────────┤
│ 余额（按计价币种，不换汇）                                                 │
│ ┌────────────────────────────────┐ ┌────────────────────────────────┐     │
│ │ CNY 可用余额        ¥1,234.56  │ │ USD 可用余额            $0.00  │     │
│ │ 余额 ¥1,300.00 · 预留中 ¥65.44 │ │ 余额 $0.00 · 预留中 $0.00     │     │
│ │ ⓘ 预留中：进行中或结果未知的调用 │ │                                │     │
│ │   冻结的金额，结算后自动释放      │ │                                │     │
│ └────────────────────────────────┘ └────────────────────────────────┘     │
├────────────────────────────────────────────────────────────────────────────┤
│ 汇总                                                                       │
│ ┌───────────┐┌───────────┐┌───────────┐┌───────────┐┌───────────┐          │
│ │ 请求数     ││ Token 总量 ││ 扣费      ││ 缓存命中率 ││ 平均/次    │          │
│ │ 1,234     ││ 123.0 万   ││ ¥45.67    ││ 10.8%     ││ 1,001      │          │
│ │ 成功率 98% ││ 入 81万 出 30万 ││ 按预留 ¥3.20 ││        ││ Token      │          │
│ │ 4 未结算   ││ 缓存 12万  ││ (7.0%)    ││           ││            │          │
│ └───────────┘└───────────┘└───────────┘└───────────┘└───────────┘          │
├────────────────────────────────────────────────────────────────────────────┤
│ 趋势   [Token | 扣费 CNY | 扣费 USD]                                       │
│ 堆叠柱：输入 / 输出 / 缓存读取 / 缓存写入（按 UTC+8 自然日）                 │
├────────────────────────────────────────────────────────────────────────────┤
│ 按模型分布                                                                 │
│ 模型          请求数  Token 总量  占比          扣费     平均/次   缓存命中  │
│ 默认对话       800    81.0 万   ████████░░░  ¥30.12   1,012    12.1%      │
│ 长文本摘要     434    42.0 万   ████░░░░░░░  ¥15.55     968     6.3%      │
│ （点击行 → 明细按该模型筛选）                                               │
├────────────────────────────────────────────────────────────────────────────┤
│ 调用明细   [模型 ▾] [状态 ▾] [扣费依据 ▾]              [刷新]              │
│ 时间 | 模型 | 状态 | 扣费 | 输入 | 输出 | 缓存 | TTFT | 耗时 | 详情         │
└────────────────────────────────────────────────────────────────────────────┘
```

#### 4.2.2 关键交互

- **范围切换**：预设按钮 + 自定义日期；范围写入 URL 查询串，便于分享与前进后退。切换时保留上一份数据（`keepPreviousData`），只让趋势与表格进入加载态。
- **准实时双趋势**：Token 堆叠柱与费用柱上下联动；费用在 CNY / USD 间切换，不同币种不做双轴叠加或换汇。默认今日按小时，支持近 24 小时滚动窗口。
- **下钻**：点击模型行 → 明细表按该模型过滤并滚动到明细区，筛选条件显示为可清除的标签。
- **详情抽屉**：点击明细行 → 右侧抽屉展示 Request ID（可复制）、模型、状态、认证方式、时间（创建/首字节/结束）、TTFT/耗时、四档 Token 与 `usage_source`、币种与四档冻结单价、预留金额、扣费金额、扣费依据及计算算式、错误码中文说明。
  - 算式示例：`ceil((1,000 × ¥2.00 + 500 × ¥8.00 + 200 × ¥0.20) / 1,000,000) = ¥0.00604`（单价为每百万 Token）。
  - 按预留扣费时显示："上游未返回用量，按预留金额扣费。预留按输出上限与输入上界估算，可能高于实际成本。"
  - `unknown` 时显示："请求已发出但结果未知，系统保留预留金额，等待对账后结算或释放。"
- **余额卡片**：负可用余额时卡片显示红色状态与"余额不足，后续调用会被拒绝"；预留中金额带问号提示。两币种并列并注明"按模型计价币种扣费，不换汇"。
- **刷新**：默认 30 秒自动刷新，可切换 1 分钟、5 分钟或关闭；页面转入后台暂停，恢复焦点补刷。保留手动刷新，并区分客户端"最后刷新"与服务端"数据截至"时间；刷新失败保留上一版数据。

#### 4.2.3 状态设计

| 状态 | 触发 | 表现 | 文案 |
|---|---|---|---|
| 首次加载 | 页面首次请求 | 余额与汇总卡片骨架屏，趋势与表格骨架；范围选择器可用 | — |
| 范围切换加载 | 已有数据时切换范围 | 保留旧数据并降低不透明度，趋势/表格显示加载指示 | — |
| 空数据（账号无调用） | 范围内无任何调用 | 趋势与分布区显示空态 + 引导 | "暂无调用记录。创建访问密钥并按已授权模型发起调用后，这里会显示用量。" |
| 空结果（筛选无匹配） | 有数据但筛选后为空 | 明细表空态，保留筛选条件 | "当前筛选条件下没有调用记录" + [清除筛选] |
| 部分失败 | 汇总成功但明细失败 | 失败面板单独显示错误与重试，其余面板正常 | "无法加载调用明细" + [重试] |
| 范围超限 | 自定义范围超过 90 天 | 禁用确认并提示 | "单次最多查询 90 天，请缩短时间范围" |
| 负余额 | `available_micros < 0` | 余额卡片红色状态 | "余额不足，后续调用会被拒绝。请联系管理员调整额度。" |
| 会话失效 | 401 | 沿用现有登录跳转 | 沿用现有文案 |
| 图表无障碍 | 始终 | 图表旁提供"查看数据表"切换，图表带 `aria-label` 摘要 | — |

### 4.3 管理视角

#### 4.3.1 信息架构

侧边栏"运行观测"组新增"用量分析"：

```text
运行观测
├─ 运行概览      /admin/overview
└─ 用量分析      /admin/usage        （新增，platform_admin + auditor 可见）
```

`viewer` 不显示该入口；直接访问时后端返回 403，前端显示无权限页（沿用 `ApiErrorState` 的 403 处理）。

#### 4.3.2 页面结构

页面：`/admin/usage`，标题"用量分析"。

```text
┌────────────────────────────────────────────────────────────────────────────┐
│ 用量分析                              时区 UTC+8 · 数据截至 12-22 14:40    │
│ [今日] [近 7 天] [近 30 天] [本月] [自定义 ≤ 90 天]                         │
│ 用户 [搜索姓名/邮箱 ▾]   模型 [▾]                         [刷新]           │
├────────────────────────────────────────────────────────────────────────────┤
│ 汇总                                                                       │
│ 请求数 1,234（成功率 98%） | Token 总量 123.0 万（入 81万 / 出 30万 / 缓存 12万）│
│ 扣费 CNY ¥45.67（按用量 ¥42.47 · 按预留 ¥3.20） | 扣费 USD $0.00            │
│ 占用中预留 CNY ¥65.44（4 笔未结算） | 用量缺失 5 笔 | 未完成 10 笔            │
├────────────────────────────────────────────────────────────────────────────┤
│ 趋势   [Token | 扣费 CNY | 扣费 USD]                                       │
├────────────────────────────────────────────────────────────────────────────┤
│ 按用户（Top 10）                              [查看全部 →]                 │
│ 用户 | 请求数 | 成功率 | Token 总量 | 扣费 | 平均/次                        │
├────────────────────────────────────────────────────────────────────────────┤
│ 按模型                                                                   │
│ 模型 | 请求数 | Token 总量 | 扣费 | 缓存命中率 | P95 TTFT | P95 耗时        │
├────────────────────────────────────────────────────────────────────────────┤
│ （后续）全局调用明细                                                       │
└────────────────────────────────────────────────────────────────────────────┘
```

- 汇总区把四类"需要关注"的数字放在同一行：按预留扣费金额与占比、占用中预留、未结算笔数、用量缺失笔数。这些是当前系统没有对账任务时最容易被忽略的风险。
- 按用户表格默认按 Token 总量倒序；点击用户进入用户详情页。
- 按模型表格默认按 Token 总量倒序；支持按请求数、扣费排序（扣费排序需指定币种）。
- "查看全部"打开分页的完整榜单（同一页面内的表格分页，不新开页面）。

#### 4.3.3 用户详情页嵌入

`/admin/users/:id` 新增"用量"区块：

- P0：直接接入 `GET /api/admin/v1/users/{id}/usage`，展示明细表（比用户端多出渠道、路由、命中组、路由选择、API Key ID 列）与详情抽屉。零后端改动。
- P2：升级为"汇总卡 + 趋势 + 明细筛选"，复用 `/admin/usage` 的组件与接口（带 `user_id` 过滤）。

#### 4.3.4 权限

| 能力 | platform_admin | auditor | viewer | 普通用户 |
|---|---|---|---|---|
| `/admin/usage` 汇总与榜单 | 读 | 读 | 不可见、接口 403 | 不可见 |
| 用户用量明细 | 读 | 读 | 403 | 仅本人（`/api/me/*`） |
| 用户余额查询 | 读 | 读 | 403 | 仅本人 |
| 余额调整 | 可写 | 403 | 403 | 不可见 |

与现有 `require_reader` / `require_admin` 口径一致（`application/llm/governance.rs:131-204`），本期不放宽。

#### 4.3.5 状态设计

在 §4.2.3 的基础上补充：

| 状态 | 表现 |
|---|---|
| 用户筛选无结果 | "没有匹配的用户"，保留筛选条件 |
| 榜单为空 | "所选范围内没有调用记录" |
| 某用户已禁用 | 榜单中显示"已禁用"标签，仍可查看历史用量 |
| 模型已禁用/改名 | 显示当前名称，历史名称以"原名：…"标注 |

### 4.4 接口契约建议（规划）

以下均为**规划**，尚未实现。遵循仓库既有约定：金额字段带 `_micros` 后缀、请求体 `deny_unknown_fields`、OpenAPI 注解只写在 Inbound DTO、生成契约不得手改。

#### 4.4.1 通用约定

- 时间参数 `from`/`to` 为 RFC3339，左闭右开；两者必填。
- `granularity`：`day`（默认，范围 ≤ 90 天）或 `hour`（范围 ≤ 7 天）。
- 时区固定 Asia/Shanghai，响应 `range.timezone` 显式返回；桶起点带 `+08:00` 偏移。
- 分页 `page` ≥ 1，`page_size` 1–100，默认 20。
- 超范围、超分页上限返回 400 与明确文案。
- 变更流程：DTO → `make api-generate` → 审查差异 → `make api-check` → `make verify-all`。

#### 4.4.2 用户端

**`GET /api/me/v1/usage/summary`**（新增）

```json
{
  "range": {
    "from": "2026-11-23T00:00:00+08:00",
    "to": "2026-12-23T00:00:00+08:00",
    "granularity": "day",
    "timezone": "Asia/Shanghai",
    "generated_at": "2026-12-22T14:40:00+08:00"
  },
  "totals": {
    "calls": {
      "total": 1234, "succeeded": 1200, "failed": 20, "incomplete": 10,
      "unknown": 3, "pending": 1, "missing_usage": 5, "partial_usage": 8
    },
    "tokens": {
      "input": 810000, "output": 300000,
      "cache_creation_input": 20000, "cache_read_input": 100000,
      "total": 1230000, "calls_with_usage": 1229
    },
    "amounts": [
      {
        "currency": "CNY",
        "charged_micros": 45670000,
        "charged_by_usage_micros": 42470000,
        "charged_by_reservation_micros": 3200000,
        "calls_charged_none": 12,
        "calls_unsettled": 4,
        "reserved_outstanding_micros": 65440000
      }
    ],
    "performance": {
      "ttft_p50_ms": 820, "ttft_p95_ms": 2400,
      "duration_p50_ms": 3100, "duration_p95_ms": 9200
    },
    "cache_hit_rate": 0.1075
  },
  "series": [
    {
      "bucket_start": "2026-11-23T00:00:00+08:00",
      "calls": 40,
      "tokens": { "input": 0, "output": 0, "cache_creation_input": 0, "cache_read_input": 0, "total": 0 },
      "amounts": [ { "currency": "CNY", "charged_micros": 0 } ]
    }
  ],
  "by_model": [
    {
      "logical_model_id": "0195…",
      "logical_model": "chat-default",
      "model_display_name": "默认对话",
      "calls": 800,
      "tokens": { "input": 0, "output": 0, "cache_creation_input": 0, "cache_read_input": 0, "total": 0 },
      "amounts": [ { "currency": "CNY", "charged_micros": 30120000 } ],
      "performance": { "ttft_p95_ms": 2100, "duration_p95_ms": 8000 }
    }
  ]
}
```

约定：`totals.amounts` 与 `series[].amounts` 的币种集合一致（范围内出现过的币种），桶内补零；`by_model` 默认按 `tokens.total` 倒序返回全部模型（模型数量通常有限，超过 100 个时再分页）。

**`GET /api/me/v1/usage`**（增量）：新增可选参数 `from`、`to`、`logical_model`、`status`、`charge_basis`；现有响应字段不变。

#### 4.4.3 管理端

**`GET /api/admin/v1/usage/summary`**（新增）：查询参数在 §4.4.1 基础上增加可选 `user_id`、`logical_model_id`；响应结构与 §4.4.2 的 `range`/`totals`/`series` 相同（不返回 `by_model`）。

**`GET /api/admin/v1/usage/breakdown`**（新增）

| 参数 | 说明 |
|---|---|
| `dimension` | `user` 或 `model`，必填 |
| `from` / `to` / `granularity` | 同上 |
| `user_id` / `logical_model_id` | 可选过滤（`dimension=user` 时忽略 `user_id`） |
| `order_by` | `tokens_total`（默认）、`calls`、`charged` |
| `currency` | `order_by=charged` 时必填 |
| `page` / `page_size` | 分页 |

```json
{
  "dimension": "user",
  "items": [
    {
      "user_id": "0195…",
      "display_name": "张三",
      "email": "zhangsan@example.com",
      "status": "active",
      "calls": 800,
      "calls_succeeded": 790,
      "tokens": { "input": 0, "output": 0, "cache_creation_input": 0, "cache_read_input": 0, "total": 0 },
      "amounts": [ { "currency": "CNY", "charged_micros": 30120000 } ]
    }
  ],
  "page": 1,
  "page_size": 20,
  "total": 57
}
```

**`GET /api/admin/v1/users/{id}/usage`**（增量）：新增可选 `from`、`to`、`logical_model`、`status`、`charge_basis`；响应字段不变。

**权限**：以上管理端接口统一 `require_reader`（`platform_admin` + `auditor`）。

### 4.5 数据工程与性能

#### 4.5.1 索引（新增迁移）

现状只有 `(user_id, created_at DESC, id DESC)`、`(request_id)`、`(credential_id, created_at DESC)` 三个索引，全局时间范围聚合会全表扫描。建议新增：

```sql
CREATE INDEX message_calls_created_idx
    ON message_calls (created_at DESC, id DESC);
CREATE INDEX message_calls_model_created_idx
    ON message_calls (logical_model_id, created_at DESC);
CREATE INDEX message_calls_unsettled_idx
    ON message_calls (created_at DESC)
    WHERE status IN ('pending', 'unknown');
```

说明：

- 第一个索引支撑全局范围扫描与分页；第二个支撑按模型过滤；第三个是部分索引，未结算调用很少，体积小，用于"占用中预留"快速统计。
- 是否使用 `CREATE INDEX CONCURRENTLY` 取决于迁移执行器是否支持非事务迁移（当前迁移在服务启动时执行）。若不支持，需要在维护窗口内执行普通建索引并评估锁表时间。
- 落地前先用 `EXPLAIN (ANALYZE, BUFFERS)` 在真实数据量上验证。

#### 4.5.2 查询形态

- 汇总 + 趋势：一次范围扫描，`GROUPING SETS ((bucket), ())` 同时产出趋势与合计；`date_trunc('day', created_at, 'Asia/Shanghai')` 分桶。
- 维度榜单：独立 `GROUP BY` 查询，按范围 + 可选过滤条件；不做 N+1。
- 百分位：`percentile_cont(0.95) WITHIN GROUP (ORDER BY ttft_ms) FILTER (WHERE status = 'succeeded' AND ttft_ms IS NOT NULL)`。
- 聚合列只取需要的字段，不 `SELECT *`；不返回任何请求内容（系统也不存储）。

#### 4.5.3 保护措施

- 范围上限（90 天 / 7 天）与分页上限（100）。
- 统计查询设置独立 `statement_timeout`（建议 3–5 秒），超时返回明确错误而不是拖垮数据面。
- 应用与数据面共用连接池，统计查询必须足够轻；出现争用时为统计接口配置独立的只读连接池。
- 用户控制台默认 30 秒轮询汇总、余额与明细，页面后台暂停；相同小时范围内的缓存新鲜度不超过 30 秒。出现生产负载问题时优先增加间隔或按可见性降级，不把预估值混入已确认用量。

#### 4.5.4 演进路径

- 触发条件：生产数据量下 90 天汇总 p95 > 2 秒。
- 方案：日级预聚合表（按日期、用户、模型、币种计数）+ 定时刷新；"今日"仍走实时查询叠加。
- 注意：`unknown` 后续对账为终态会改变历史数据，预聚合需要滚动重算最近 7 天。
- 代价：当前仓库没有调度器与定时任务，属于新增基础设施，因此本期不做。

### 4.6 前端实现建议

#### 4.6.1 模块划分

```text
web/src/features/usage/
├─ api.ts / queries.ts / types.ts      # 类型全部来自 generated.ts
├─ labels.ts                            # 枚举中文映射（附录 A）
├─ format.ts                            # Token / 金额 / 百分比 / 时长 / 时间
├─ range.ts                             # 预设范围、URL 同步、90 天上限
└─ components/
   ├─ UsageRangePicker.tsx
   ├─ UsageSummaryCards.tsx
   ├─ UsageTrendChart.tsx
   ├─ UsageBreakdownTable.tsx
   ├─ UsageDetailDrawer.tsx
   ├─ UsageStatusTag.tsx
   ├─ TokenText.tsx / MoneyText.tsx
   └─ UsageEmptyState.tsx
```

- 用户页 `features/account/UsagePage.tsx` 与管理页 `features/usage/AdminUsagePage.tsx` 组合同一批组件。
- React Query key 包含 `{from, to, granularity, filters}`；`placeholderData: keepPreviousData`；汇总 `staleTime` 60 秒。
- 范围与筛选同步到 URL 查询串。

#### 4.6.2 图表选型

| 方案 | 优点 | 代价 | 结论 |
|---|---|---|---|
| 轻量自绘 SVG（堆叠柱 + 折线 + 占比条 + 迷你趋势） | 零依赖、包体小、React 19 与 antd 6 无兼容风险、可完全适配深色模式 | 需要自己实现 tooltip、响应式与无障碍 | **推荐（本期）** |
| ECharts（按需引入 + 自写 hook） | 交互与图表类型丰富 | 包体大，需要自己封装以适配 React 19 | 备选，后续需要复杂交互时引入 |
| `@ant-design/plots` | 与 antd 风格一致、API 简洁 | 依赖 G2 体系，需验证 React 19 与 antd 6 兼容性 | 需先验证再决定 |

本期只需要三类图表（堆叠柱、折线、占比条），建议自绘；所有图表都提供"查看数据表"切换以满足无障碍与核对需求。

#### 4.6.3 格式化与文案

| 类型 | 规则 |
|---|---|
| Token（卡片/图表轴） | ≥ 1 万显示"x.x 万"，≥ 1 亿显示"x.x 亿"；悬浮显示千分位精确值 |
| Token（表格） | 千分位整数，右对齐，等宽数字 |
| 金额 | 千分位；绝对值 ≥ 0.01 时固定 2 位小数；< 0.01 时最多 6 位小数并去尾零；负数红色；币种符号前置 |
| 百分比 | 1 位小数；分母为 0 显示"—" |
| 时长 | < 1000 ms 显示"820 ms"，否则"1.24 s" |
| 时间 | 统一 `YYYY-MM-DD HH:mm:ss`（UTC+8），悬浮提示时区 |
| 枚举 | 全部中文化，未知值回退显示原值并标灰 |

文案原则：先说结论再说原因；不使用"异常""错误"等模糊词，改为具体描述（"上游未返回用量，按预留金额扣费"）。

## 5. 前端整体优化方案

### 5.1 信息架构与导航

| 问题 | 方案 | 取舍 |
|---|---|---|
| 四个资产入口指向同一页面 | 侧边栏收敛为"模型接入"可展开子菜单（模型 / 模型供应商 / 渠道 / 路由策略），URL 仍用 `?tab=` | 保留一键直达；代价是需要子菜单样式与展开状态 |
| 页面标题硬编码在布局 | 新增 `app/navigation.ts` 作为菜单、标题、面包屑、可见角色的唯一来源，布局只读配置 | 需一次性迁移现有 9 个入口 |
| 资产详情标题泛化 | 页面内渲染统一 `PageHeader`（标题、面包屑、操作区），布局头部只保留品牌与账号 | 每个页面都要接入 `PageHeader` |
| 标题重复 | 同上，`PageHeader` 落地后自然消除 | — |
| 用户控制台导航 | 保持顶部导航（3 个入口），但样式迁入统一的 CSS token | 入口增多后再考虑侧边栏 |

### 5.2 页面骨架与加载

- 统一"筛选器 + 表格"骨架：加载时保留筛选器与表头，只让数据区进入骨架态。
- 面板级错误：任一数据面板失败只在该面板显示错误与重试，不清空整页。
- 列表页统一：搜索框（回车或点击搜索触发）、筛选项、重置、总数、分页、每页条数。

### 5.3 一致性

- 枚举映射集中到一处（附录 A），所有页面引用同一映射；后端新增枚举时前端有兜底显示。
- 时间统一格式并标注时区；日期范围选择器统一预设。
- 金额、Token、百分比、时长统一走 `shared` 格式化函数，页面不再自行拼接。

### 5.4 表格与明细

- 明细表：固定首列（时间或模型），数字右对齐，密度小号，默认按时间倒序。
- 详情统一用抽屉，不用弹窗；Request ID 可复制。
- 审计与用户列表：用户显示为"姓名 + 邮箱"，ID 可复制；审计详情从裸 JSON 改为结构化键值展示，未知键回退 JSON。

### 5.5 控制台

- 布局内联样式迁入 `global.css`，与管理后台共用同一套颜色与间距 token。
- 我的模型页：定价表优先，curl 收入"接入示例"折叠区；保留一键复制。
- 移动端：余额与汇总卡片单列堆叠，表格横向滚动并固定首列。

## 6. 分期路线图

| 阶段 | 目标 | 内容 | 依赖 | 产出 |
|---|---|---|---|---|
| **P0** 一致性与已有接口接入 | 不改后端即可让管理员看到 Token 明细，并统一展示口径 | H1 用户详情接入用量明细；H4 余额语义与状态；M3/M4/M5/M6/M8/M9；L1/L2/L3；§5.1 导航与 `PageHeader` | 无（仅前端） | 用户详情用量区块、详情抽屉、枚举与格式化统一、导航整理 |
| **P1** 用户视角统计 | 用户一屏看清用量与花费 | 用户端 summary 接口与明细筛选参数；索引迁移；汇总卡、趋势、按模型分布、下钻；图表实现 | 后端 1 个新接口 + 1 个增量接口 + 1 个迁移 | `/console/usage` 升级 |
| **P2** 管理视角统计 | 管理员按用户、按模型分析用量 | 管理端 summary + breakdown 接口；`/admin/usage` 页面；用户详情用量升级为汇总 + 明细；概览页"今日关键指标"（可选） | P1 的组件与索引 | 用量分析页、用户详情升级 |
| **P3** 后续候选 | 扩展维度与运营能力 | 渠道/凭证、用户组/路由维度；按 API Key 分布；余额变动流水；告警与对账工具；CSV 导出；预聚合；上游成本对账；全局明细列表 | 视具体项 | — |

依赖关系：P1 的索引与组件是 P2 的前提；P0 可独立先行。

## 7. 验收标准

### 7.1 数据正确性（必须全部通过）

1. **汇总 = 明细**：任意范围内，`totals` 的请求数、Token、扣费与明细列表求和完全一致（抽样 20 个范围，含跨月、跨年、单日、空范围）。
2. **汇总 = 账本**：按币种，`charged_micros` 等于该范围内 `money_ledger` 中 `kind = 'settlement'` 记录的扣减金额之和。
3. **时区**：`23:59:59+08:00` 与 `00:00:00+08:00` 的调用分别归入相邻两个自然日；趋势桶数量等于范围天数，桶起点为 `00:00:00+08:00`。
4. **口径**：`usage_source = 'missing'` 的调用不贡献 Token 且计入 `calls_missing_usage`；`pending`/`unknown` 不进成功率分母；CNY 与 USD 从不合并；按预留扣费金额单列。
5. **部分用量**：只累加已确认档位，不补零。

### 7.2 功能与权限

1. `/api/me/*` 只返回本人数据；管理端接口对 `viewer` 返回 403；前端对 `viewer` 隐藏入口，直链显示无权限页。
2. 超过 90 天（按天）或 7 天（按小时）返回 400，前端提示并禁止提交。
3. 范围与筛选写入 URL，刷新页面后状态保持。
4. 明细筛选与分页组合正确，重置筛选回到第 1 页。

### 7.3 体验

1. 用户进入页面即见余额、汇总、趋势；3 次点击内下钻到某模型的明细。
2. 每个面板都有空态（区分"无数据"与"筛选无结果"）、加载态、错误态（可单独重试）、无权限态。
3. 页面显式标注时区与"数据截至"时间。
4. 金额、Token、百分比、时长、枚举展示全站一致；未知枚举有兜底。
5. 键盘可达：筛选器、表格行、抽屉、图表的数据表切换均可操作；深色模式下图表可读。

### 7.4 性能基线

- 在 100 万行 `message_calls` 的测试数据下，90 天汇总接口 p95 < 2 秒；明细列表 p95 < 500 ms。
- 统计接口超时不拖垮数据面（`statement_timeout` 生效）。
- 前端首屏（管理后台）在 2 秒内可交互（本地基线）。

## 8. 风险与应对

| 风险 | 影响 | 应对 |
|---|---|---|
| 口径分歧（`NULL`、未结算、按预留扣费） | 数字对不上，信任受损 | 指标字典先行；接口测试覆盖 §7.1；页面提供口径说明入口 |
| 统计查询与数据面争用连接池 | 影响线上调用 | 范围上限、索引、`statement_timeout`；必要时独立只读池；监控查询耗时 |
| 模型改名导致按模型聚合拆行 | 历史数据被误读为两个模型 | 按 `logical_model_id` 聚合，展示当前名 + 历史名 |
| 按预留扣费金额虚高 | 成本分析失真 | 单列并标注"上界估算"，不与按用量扣费合并 |
| `unknown` 长期占用预留且无对账 | 用户资金被冻结、管理员看不见 | 管理端汇总显式展示占用中预留与未结算笔数；对账工具列入 P3 |
| 图表自绘工作量与无障碍 | 延期或不可用 | 只做三类图表；先实现数据表视图，图表作为增强 |
| 迁移执行器不支持并发建索引 | 建索引锁表 | 维护窗口执行；先在测试库验证 |
| 前端改动范围大（导航、`PageHeader`） | 回归风险 | P0 拆成两个提交：展示口径与导航分开；补组件测试 |

## 9. 待确认事项

1. 按模型聚合按 `logical_model_id`（推荐）还是按调用时冻结的 `logical_model` 文本？
2. ~~默认时间范围用"近 30 天"还是"本月"？~~ 已确认用户控制台默认"今日"。
3. 成功率分母是否排除 `incomplete`（推荐计入失败侧）？
4. ~~是否需要小时粒度（近 7 天）？~~ 已确认默认按小时，支持近 24 小时与近 7 天。
5. 管理端是否需要跨用户的全局明细列表（本期只做汇总 + 下钻到用户详情）？
6. 余额卡片是否显示负余额状态（属于状态展示，不含告警能力）？
7. 索引迁移在生产库的执行方式与窗口。
8. 调额是否需要"原因"字段（涉及 `balance_adjustments` 结构变更，列入 P3）。
9. 是否需要在评审前补一次真机走查（桌面 + 移动 + 深色模式）。

## 附录 A 枚举中文映射

| 字段 | 原值 | 中文 |
|---|---|---|
| `status` | `pending` | 进行中 |
| | `unknown` | 结果未知 |
| | `succeeded` | 成功 |
| | `failed` | 失败 |
| | `incomplete` | 未完成（部分输出） |
| `charge_basis` | `usage` | 按实际用量扣费 |
| | `reservation` | 按预留金额扣费 |
| | `none` | 未扣费 |
| `usage_source` | `provider` | 上游返回完整用量 |
| | `partial` | 上游返回部分用量 |
| | `missing` | 上游未返回用量 |
| `auth_method` | `oidc` | 登录令牌 |
| | `api_key` | 访问密钥 |
| `route_selection` | `api_key_group` | 密钥绑定组 |
| | `group_priority` | 组路由优先级 |
| | `default` | 默认路由 |
| `error_code` | `authentication_error` | 凭证无效 |
| | `permission_error` | 无权访问 |
| | `not_found_error` | 资源不存在 |
| | `invalid_request_error` | 请求参数无效 |
| | `request_body_too_large` | 请求体超过模型大小限制 |
| | `unsupported_input_modality` | 没有路由支持该输入模态 |
| | `api_key_creation_disabled` | 自助 API Key 已关闭 |
| | `quota_exceeded` | 余额不足 |
| | `rate_limit_error` | 并发调用过多 |
| | `snapshot_unavailable` | 资产快照不可用或已陈旧 |
| | `route_unavailable` | 模型没有可用路由 |
| | `credential_unavailable` | 渠道凭证不可用 |
| | `upstream_unauthorized` | 上游拒绝凭证 |
| | `upstream_rate_limited` | 上游限流 |
| | `upstream_rejected` | 上游拒绝请求 |
| | `upstream_timeout` | 上游超时 |
| | `upstream_unavailable` | 上游不可用 |
| | `invalid_upstream_response` | 上游返回无效响应 |
| | `conflict` | 状态冲突 |
| | `store_unavailable` | 存储不可用 |

错误码来源：`crates/tianqi-gateway/src/application/llm/error.rs:45-69`。未知值回退显示原值并标灰。

## 附录 B 术语表

| 术语 | 含义 |
|---|---|
| 已确认 Token | 上游返回且非 `NULL` 的四档 Token 之和；缺失不补零 |
| 预留 | 调用开始时按输出上限与输入上界冻结的金额，结算后释放 |
| 占用中预留 | `pending`/`unknown` 调用尚未释放的预留金额 |
| 按预留扣费 | 上游未返回用量时按预留金额扣费，是上界估算 |
| micro | 10⁻⁶ 主单位；金额与单价均为 micro 整数 |
| 冻结单价 | 调用开始时写入调用行的四档单价，模型改价只影响后续调用 |
| 自然日 | 按 Asia/Shanghai 切分的日期 |
