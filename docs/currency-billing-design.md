# 货币计费与双币种余额设计

> 文档状态：已实施（当前行为以 [messages.md](messages.md) 与代码为准）
> 日期：2026-12-18

本文记录把"累计 Token 余额"改为"按货币计价、CNY/USD 双余额"的设计决策。调用链、公开契约和计费口径以本文为准；实施完成后，当前实现说明同步更新到 [messages.md](messages.md)、[README.md](../README.md) 和 [architecture.md](architecture.md)。

## 1. 已确认决策

| # | 决策 | 结论 |
|---|---|---|
| 1 | 金额单位 | micro（10⁻⁶ 主单位），`i64`/`bigint`；API 字段带 `_micros` 后缀 |
| 2 | 定价位置 | 逻辑模型资产（`ModelDefinition.pricing`），随快照下发 |
| 3 | 预留口径 | R2：输出上限 + 输入上界 |
| 4 | 存量数据 | Token 余额清零、不考虑兼容；单个新迁移直接替换旧 Token 表 |
| 5 | usage 缺失 | 按预留金额扣费（口径见 §4） |
| 6 | 调额 API | 原地替换 `delta_tokens` 为 `currency + delta_micros`，幂等键不变 |
| 7 | 免费模型 | 不需要；单价 ≥ 0 且输出单价 > 0，预留恒 > 0 |
| 8 | 定价必填 | 模型创建/编辑必须给出币种与四档单价，不存在"未定价"状态 |

## 2. 领域模型

新增 `domain/pricing.rs`：

```rust
pub(crate) enum Currency { Cny, Usd }          // "CNY" | "USD"，封闭集合

pub(crate) struct ModelPricing {               // 单价：micro / 每百万 Token
    pub(crate) currency: Currency,
    pub(crate) input: i64,
    pub(crate) output: i64,                    // 必须 > 0
    pub(crate) cache_creation_input: i64,
    pub(crate) cache_read_input: i64,
}
```

规则（纯函数，无 I/O）：

- `validate`：四档单价 ≥ 0、输出单价 > 0、单价不超过 `1_000_000_000_000` micro / 百万 Token。
- `reservation(max_output_tokens, max_context_tokens, request_bytes)`：
  `input_bound = min(request_bytes, max_context_tokens − max_output_tokens)`；
  `input_price = max(input, cache_creation_input, cache_read_input)`；
  `reserve = ceil((max_output_tokens × output + input_bound × input_price) / 1_000_000)`。
- `charge(usage)`：只累加已确认字段，`ceil(Σ tokens × 单价 / 1_000_000)`；四档全缺失返回 `None`；负数或溢出返回错误。
- `settle(usage, reserved_micros, allow_reservation_charge)`：有已确认 usage → 按 usage 扣；无已确认 usage 且允许 → 按预留扣；否则 0。结果带 `basis`：`usage` / `reservation` / `none`。
- 币种只由定价携带，**不换汇、不跨币种兜底**。

`domain/quota.rs` 的 `TokenAccount` 更名为 `MoneyAccount`，`can_reserve` 与 `available` 规则不变；`TokenUsage` 保留。

`ModelDefinition.pricing` 为必填，`validate()` 透传定价校验。`ModelTarget` 携带定价；快照校验失败即整体失败关闭，与现有资产定义校验一致。

## 3. 预留与结算

```text
POST /v1/messages
 → 认证 → 快照 model_target → validate_command
 → reserve = pricing.reservation(max_tokens, model.max_context_tokens, request_bytes)
 → begin_message（授权 + 账户行锁 + 预留 + 调用行 + 账本，同事务）
 → 选路 → 凭证 → 上游
 → finish_message（按调用行冻结单价结算；status=unknown 时保留预留）
```

- 调用行冻结币种与四档单价，模型改价只影响后续调用。
- 预留是账户冻结，不是扣款；余额可因末次透支为负，负余额阻断后续预留。
- 不同币种账户互不阻塞；锁顺序与现状一致。

### 3.1 usage 缺失口径

"usage 缺失"指四档用量全部为 `NULL`。

| 终态 | 用量 | 扣款 | `charge_basis` |
|---|---|---|---|
| `failed`（未发送 / 被拒） | — | 0，释放 | `none` |
| `unknown`（发出后超时） | — | 不结算，保留预留 | `NULL` |
| `succeeded` | 已确认 | 按实际 | `usage` |
| `succeeded` | 全缺失 | 按预留 | `reservation` |
| `incomplete` | 部分已确认 | 按已确认部分 | `usage` |
| `incomplete` | 全缺失，已交付输出（首字节非空） | 按预留 | `reservation` |
| `incomplete` | 全缺失，未交付输出 | 0，释放 | `none` |

- 规则落在 `FinishMessage::charge_reserved_when_usage_missing()`（应用层）和 `ModelPricing::settle`（领域）。
- `charge_basis=reservation` 便于筛选与事后退款；"按调用退款"的调额工具本期不做。
- 部分缺失（如流中断只有输入已知）仍只扣已确认部分；不做"缺哪档补哪档"。

## 4. 存储设计

迁移 `20261219000011_currency_billing.sql`（不改已有迁移文件，直接删除旧 Token 表）：

- `model_assets` 增加 `pricing_currency`、`price_input_micros`、`price_output_micros`、`price_cache_creation_input_micros`、`price_cache_read_input_micros`（均 `NOT NULL`，含 CHECK）。
- 新建 `money_accounts(user_id, currency)` 复合主键、`balance_micros`、`reserved_micros ≥ 0`；为已有用户补两行。
- 新建 `balance_adjustments`：`currency`、`operation_id`、`delta_micros ≠ 0`，`UNIQUE (user_id, operation_id)`。
- 新建 `money_ledger`：带 `currency`，`message_call_id` / `balance_adjustment_id` 二选一，预留/结算/释放/调整流水。
- `message_calls`：`reserved_tokens` 更名 `max_tokens`；新增 `currency`、四档冻结单价、`reserved_micros > 0`、`charged_micros`、`charge_basis`（`usage` / `reservation` / `none`，未结算为 `NULL`）。
- 删除 `token_accounts`、`token_ledger`、`quota_adjustments`。
- 新用户创建时写入 CNY、USD 两行账户。

代价：已有本地/测试库需要重建（旧表删除、`NOT NULL` 列在非空表上无法追加）。不保留迁移守卫、归档表或可空存量列。

## 5. 公开契约

额度查询（`GET /api/me/v1/quota`、`GET /api/admin/v1/users/{id}/quota`）：

```json
{ "accounts": [
  { "currency": "CNY", "balance_micros": 12345678, "reserved_micros": 500000, "available_micros": 11845678 },
  { "currency": "USD", "balance_micros": 0, "reserved_micros": 0, "available_micros": 0 }
] }
```

调额（`POST /api/admin/v1/users/{id}/quota-adjustments`）：

```json
{ "operation_id": "…", "currency": "CNY", "delta_micros": 100000000 }
```

- `delta_micros ≠ 0`；同 `(user_id, operation_id)` 同币种同金额重放幂等，币种或金额不同返回 409。
- 响应返回两个账户。

用量列表：`reserved_tokens` 更名为 `max_tokens`，新增 `currency`、`pricing`（四档冻结单价）、`reserved_micros`、`charged_micros`（未结算为 `null`）、`charge_basis`。

模型资产创建/编辑/详情：必填 `pricing` 对象：

```json
{ "pricing": {
    "currency": "CNY",
    "input_micros_per_million_tokens": 2000000,
    "output_micros_per_million_tokens": 8000000,
    "cache_creation_input_micros_per_million_tokens": 2500000,
    "cache_read_input_micros_per_million_tokens": 200000
} }
```

- 模型资产审计记录 `pricing`（更新时含 `previous_pricing`）。
- `/api/me/v1/models` 返回定价；`/v1/models` 保持 Anthropic 兼容契约不变。
- `quota_exceeded` 保持 429，文案改为"the model pricing currency balance is insufficient"；`quota.adjust` 审计事件更名为 `balance.adjust`。

## 6. 代码落位

| 层 | 位置 |
|---|---|
| Domain | `domain/pricing.rs`（新）、`domain/quota.rs`、`domain/asset.rs`、`domain/snapshot.rs` |
| Application | `application/llm/model.rs`、`port.rs`、`messages.rs`、`governance.rs` |
| Outbound | `adapter/outbound/postgres/asset.rs`、`llm_messages.rs`、`governance.rs`、`mod.rs` |
| Inbound | `account/dto.rs`、`control/dto.rs`、`control/governance.rs`、`control/governance_dto.rs`、`control/assets/dto.rs`、`http/llm/error.rs`、`http/control/error.rs`、`openapi.rs` |
| Web | `features/account/UsagePage.tsx`、`features/users/UserDetailPage.tsx`、模型定价表单、`shared/api/generated.ts`（生成） |
| CLI | `tqu quota show` / `admin recharge` 保持失败占位 |

## 7. 测试

- Domain：定价校验；预留上界与进位；部分 usage 只计已确认；全缺失返回 `None`；结算 `basis` 三态；溢出与负数报错；币种解析。
- Application（fake port）：预留金额与币种来自模型定价；begin 失败不选路、不取凭证、不调上游；`charge_reserved_when_usage_missing` 的真值表。
- PostgreSQL（`TIANQI_TEST_DATABASE_URL`，ignored）：同币种并发预留一胜一败；CNY 调用不影响 USD 账户；结算幂等；`unknown` 保留预留；缺 usage 按预留扣；调额重放/冲突（含改币种）。
- HTTP 契约：额度/调额/用量新形状与失败路径；模型定价校验。
- 前端：`UsagePage.test.tsx`、`UserDetailPage.test.tsx` 及模型表单测试。
- 命令：`make api-generate` → 审查差异 → `make api-check` → `make verify-all`。

## 8. 风险与后续

- 缺 usage 且按预留扣的金额是"输入字节数 + 输出上限"的上界，通常是实际成本的数倍；靠 `charge_basis=reservation` 标记与人工退款兜底。
- 当前无自动对账与按调用退款工具；`unknown` 仍持有预留。
- 存量 Token 余额直接丢弃，不做折算（未上线）。
