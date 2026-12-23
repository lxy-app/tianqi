# 本地分组管理设计

> 状态：已实现
> 日期：2026-12-23

## 1. 目标与边界

现有用户组路由已经支持默认/组 Route 和 API Key 绑组，但组及成员只由 OIDC 同步且只读，渠道路由也只能从资产页维护。本次补齐管理后台的分组管理入口：

- 支持本地组创建、改名、空组删除。
- 支持本地组用户成员查询、搜索与全量替换。
- 支持在组详情维护模型授权和按模型配置的渠道路由。
- IdP 组及成员保持只读；OIDC 登录同步不能覆盖本地组成员。
- 不引入第二套路由或渠道资产。组内渠道仍通过现有 Route 的 Channel/ChannelModel 候选维护，因为渠道与逻辑模型的映射是模型相关的。

## 2. 来源隔离

`groups` 增加：

- `source = 'idp' | 'local'`，存量组迁移为 `idp`。
- `updated_at`，用于管理展示。

组唯一键由 `(tenant_id, name)` 调整为 `(tenant_id, source, name)`，允许本地组与 IdP 组同名但 UUID 不同，避免未来 IdP 新组名与本地组冲突导致登录失败。路由、授权、API Key 与 MCP 均按 UUID 引用，不按名称匹配。

`user_group_memberships` 不增加来源列，来源由所属组决定：

- OIDC 登录只删除并重建 `source='idp'` 组的成员关系。
- 本地组成员关系只能由管理 API 全量替换，OIDC 同步保留。
- 同一组不能同时作为本地手工组与 IdP 同步组。

## 3. 管理 API

所有接口仅 `platform_admin`。写请求继续要求管理会话和精确同源 Origin。

### 3.1 组列表与创建

`GET /api/admin/v1/groups` 保持全量不分页（MCP 策略页也消费该列表），可通过 `tenant_id` 选择租户，省略时保持 `default` 兼容。每组返回：

```text
id, name, source, member_count, model_ids, created_at, updated_at
```

`POST /api/admin/v1/groups`：

```json
{"name":"研发一组"}
```

仅创建 `source='local'` 的组。创建 body 可携带 `tenant_id`，省略时为 `default`，目标租户必须存在且为 `active`。名称 trim 后非空、最长 100 字节、无控制字符；同来源同租户重名返回 409。

### 3.2 改名与删除

`PUT /api/admin/v1/groups/{id}` 接收 `{name}`，仅本地组可改名。

`POST /api/admin/v1/groups/{id}/delete` 仅删除本地空组，成功 204。以下任一引用存在时返回 409，必须先显式解除：

- 用户成员；
- 模型授权；
- Route；
- API Key；
- MCP 策略；
- 历史 Messages 调用归因。

IdP 组的改名、删除、成员写操作返回 409，不能因管理角色而绕过来源边界。

### 3.3 成员

`GET /api/admin/v1/groups/{id}/members?page=1&page_size=20&query=` 返回：

```text
items[{id, display_name, email, status}], page, page_size, total
```

IdP 与本地组均可读。

`PUT /api/admin/v1/groups/{id}/members`：

```json
{"user_ids":["uuid-1","uuid-2"]}
```

仅本地组可写，全量替换成员，空数组表示清空。用户 ID 去重、拒绝 nil、最多 1000 个，必须全部存在于该组所属租户。保存与 before/after 审计同事务提交。

## 4. 管理后台

新增 `/admin/groups` 与 `/admin/groups/{id}`：

### 分组列表

- 名称、来源、成员数、授权模型数、更新时间。
- 本地组创建、改名、空组删除。
- IdP 组明确标记“IdP 只读”，不展示写按钮。

### 组详情：成员

- 当前成员分页、搜索、状态。
- 本地组使用用户多选进行全量维护，保留未保存草稿。
- IdP 组只读并说明同步来源。

### 组详情：模型与渠道

- 复用现有模型授权全量替换。
- 列出该组 Route 的模型、优先级、状态。
- 创建/编辑 Route 时复用现有 Route 表单，并预选当前组；候选仍按 Provider → Channel → ChannelModel 配置。
- 展示路由覆盖状态，明确“渠道按模型路由维护，同一渠道可服务多个组和模型”。

## 5. 安全、兼容与测试

- 默认拒绝；管理写操作仅 `platform_admin`，IdP 组写操作额外失败关闭。
- 本地组删除采用引用检查而非级联删除，避免成员、授权、路由或审计历史被静默抹除。
- OIDC 同步只影响 IdP 成员；同名本地/IdP 组不冲突。
- 既有 `group_model_grants`、组 Route、API Key 绑组、MCP 策略与模型目录行为不变。
- 迁移使用新的独立 SQL 文件，不改写历史迁移。

必须覆盖：

1. 本地组创建、重名、改名、空组删除、引用删除冲突。
2. 成员全量替换、清空、未知用户、IdP 组只读。
3. OIDC 重同步后本地成员保留，IdP 成员更新；同名组来源隔离。
4. 组路由与模型授权使用本地组可正常选路。
5. 管理页面创建/改名/删除、成员编辑、Route 当前组预选、权限与失败草稿。
6. `make api-generate`、`make verify-all` 及隔离 PostgreSQL 18 `make test-postgres`。

## 6. 实施与验证结果

已于 2026-12-23 完成本地/IdP 来源隔离、分组管理 API、分组列表与详情、成员全量维护，以及组内模型授权和渠道路由维护。组详情创建 Route 会预选当前组，IdP 组写操作失败关闭，成员分页加载不完整时禁止全量保存。

最终验证：

- `make api-generate` 与 `make api-check`：通过。
- `make verify-all`：通过；Rust workspace 测试、Clippy、构建、前端 lint/typecheck、53 个测试文件共 345 项测试和生产构建全部通过。
- 隔离 PostgreSQL 18 `make test-postgres`：34 项全部通过，覆盖本地组生命周期、6 类删除引用冲突、OIDC 重同步保留本地成员及既有存储回归。
- `git diff --check`：通过。

未进行浏览器连接真实后端的联调。物理删除仍只允许无引用的本地空组；历史 Messages、MCP 不可变策略等引用会持续阻止删组，不做级联清理。
