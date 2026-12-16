# 模型供应商目录与左侧导航设计

> 文档状态：Phase 0/1/2 已实施（静态服务端密钥文件 + 受控模型发现）；Phase 3 真实转发尚未实现
> 日期：2026-12-12
> 范围：模型供应商登记/编辑、按协议发现上游模型、上游模型目录配置、路由绑定、左侧导航分组
> 基线：[资产与快照契约](assets.md)、[架构与 AI 编码规范](architecture.md)

## 1. 结论

1. 模型供应商页面改为“连接配置 + 上游模型目录”两段式。交互参考自定义模型 API 表单，以及“获取可用模型 → 搜索/勾选 → 展开配置”的弹窗，但不照搬其“目录外 ID 仍可直接发送”的语义；天衢对未加入目录的模型默认拒绝。
2. 上游模型目录属于 Provider 版本，不是逻辑模型资产。勾选模型只更新当前表单，不自动创建 `ModelAsset`，也不自动创建/修改 `RoutePolicy`；逻辑模型、Provider 和路由均由管理员保存后直接发布。
3. 每个路由候选增加明确的“Provider 上游模型”绑定。没有绑定上游模型的路由只能作为历史兼容数据保留，不能用于真实转发。
4. 发现请求不接受浏览器传入的 Base URL、API Key、任意 Header 或路径。它只引用服务端已保存的 Provider 连接及 `credential_ref`，由协议适配器使用固定 operation 发起，并执行目标校验、超时、响应大小和分页上限。
5. 左侧导航按“运行观测 / 模型接入 / 系统管理”分组，桌面折叠宽度从 80px 收窄到 64px；移动端 Drawer 保持 224px，不牺牲可读性。

## 2. 现状与设计约束

### 2.1 当前代码事实

- Provider 版本当前只有 `protocol`、`base_url`、`credential_ref`，没有显示名称、上游模型 ID 或上游模型参数。[asset.rs](../crates/tianqu-gateway/src/domain/asset.rs) 与 [provider DTO](../crates/tianqu-gateway/src/adapter/inbound/http/control/assets/dto.rs)。
- 路由候选当前只引用 Provider，没有指定该 Provider 上的哪个上游模型。[assets.sql](../crates/tianqu-gateway/migrations/20261212000002_assets.sql)
- 已发布版本、版本明细和路由候选由数据库触发器保护，发布后不可原地修改；内容变化必须产生新版本。[assets.md](assets.md)
- Provider 只保存不透明 `credential_ref`；静态密钥文件解析和发现连接时 SSRF 防护已实现，真实 Provider 聊天转发与 KMS/Vault 尚未实现。[README.md](../README.md)
- 当前协议闭集只有 `openai_compatible` 与 `anthropic_messages`；Gemini 协议尚未落地，不能因为参考图提到就默认为已支持。
- 管理面写操作仅 `platform_admin`；现有左侧菜单为四个平铺项，桌面展开 224px、折叠 80px。[AdminLayout.tsx](../web/src/app/layouts/AdminLayout.tsx)

### 2.2 不可破坏的边界

- 上传目标、凭证和请求方法必须来自受控资产，不能由调用方任意覆盖。
- 发现失败不能返回空数组冒充成功；超时、401/403、协议不兼容和响应损坏必须区分。
- 已发布内容不可变；发现结果只进入本地表单，点击“保存并生效”后才生成新发布版本。
- 不记录 API Key、Authorization、完整上游响应或带查询参数的 URL。
- 前端校验不能替代 Domain/Application 校验；未实现能力不得展示为可用成功路径。

## 3. 核心产品决策

### 3.1 逻辑模型与上游模型分离

| 概念 | 所属 | 回答的问题 | 示例 |
|---|---|---|---|
| 逻辑模型 `ModelAsset` | 全局模型资产 | 网关对外提供什么稳定模型名，治理上限是什么 | `k3.1-pro`，上下文上限 1,048,576 |
| 上游模型 `ProviderModel` | Provider 版本的模型目录 | 这个 Provider 实际暴露哪个模型 ID，如何调用 | `k3.1-pro` / `k3.1-pro-highspeed` |
| 路由候选 `RouteCandidate` | 路由资产 | 某个逻辑模型可以选择哪个 Provider 的哪个上游模型 | `k3.1-pro → acme/k3.1-pro`，权重 100 |

因此：

- 同一逻辑模型可以绑定多个 Provider 上的不同上游模型。
- 上游模型显示名只是 Provider 目录内的别名，不改变对外模型名。
- 供应商目录不自动生成 `ModelAsset`，避免发现列表污染对外模型目录。

### 3.2 参数归属

| 参数 | 归属 | 原因 |
|---|---|---|
| `max_context_tokens` | 逻辑模型 + 上游模型各有一份 | 逻辑模型是治理上限，上游模型是实际能力，运行时取两者较小值 |
| `max_request_bytes` | 逻辑模型 | 属于网关请求体保护，不随上游模型重复 |
| `max_output_tokens` | 上游模型 | 上游输出能力和协议参数不同 |
| `input_modalities` | 上游模型 | 同时支持文本/图片是 Provider 模型能力 |
| 推理档位与 API 参数值 | 上游模型 | 各协议和模型的参数值不同，且必须由协议适配器翻译 |
| `credential_ref` | Provider 连接 | 同一 Provider 的模型共享凭证引用 |

有效限制建议明确写成：

```text
上下文上限 = min(逻辑模型.max_context_tokens, 上游模型.max_context_tokens)
输出上限 = min(上游模型.max_output_tokens, 逻辑模型.max_context_tokens)
输入类型 = 逻辑模型允许能力 ∩ 上游模型.input_modalities
```

P0 中逻辑模型仍只有 `text_chat` 能力；图片输入的上游配置可以先保存，但在逻辑模型能力未扩展前，不得宣称数据面已支持图片路由。

### 3.3 发现只更新表单，不直接发布

点击“获取可用模型”后：

1. 只读取当前已发布 Provider 连接；
2. 返回上游模型列表到弹窗；
3. 用户勾选后点击“更新目录”，只更新前端表单和本地选择；
4. 点击“保存并生效”才在一个事务中持久化并发布新版本。

“更新目录”不是后端发布动作，也不是独立写入接口。这样避免一次发现绕过版本、差异和发布校验。

### 3.4 安全前置：发现使用已发布的连接

参考图允许在新建表单里直接填 API Key 并发现。天衢不能把任意表单 URL 和明文 Key 直接发到上游，因此推荐：

- **发现按钮只对存在已发布连接版本的 Provider 可用**；
- 若当前表单修改了 `protocol`、`base_url` 或 `credential_ref` 且尚未发布，按钮禁用并提示“连接信息变更需先保存生效，之后才能发现模型”；
- 新 Provider 的标准路径是：保存并发布连接 → 打开编辑表单 → 发现并配置模型 → 再次保存并发布。

这比参考图多一次发布，但维持了“上游目标和凭证来自已审核资产”的安全语义。若业务坚持新表单内直接发现，需要单独完成安全评审，并明确允许对未发布目标发起受审计的出站请求；本文不默认放宽。

### 3.5 不采用的做法

- 不在浏览器拼接 `/models` 地址或携带 API Key。
- 不把“勾选模型”直接转换成已发布逻辑模型/路由。
- 不允许未加入供应商目录的 `upstream_model` 直接透传。
- 不为 Gemini 协议预留假选项；当前只做两个已存在协议。
- 不把发现列表缓存成新的权威模型目录；已发布 Provider 版本才是权威。

## 4. 信息架构与页面结构

### 4.1 左侧导航

```text
┌──────────────────────────┐
│ [天] 天衢 AI 网关         │
│      管理控制面           │
│                          │
│ 运行观测                  │  ← 分组标题，不可点击
│  ◉ 运行概览               │
│                          │
│ 模型接入                  │
│  ◇ 模型                   │
│  ◇ 模型供应商             │
│  ◇ 路由策略               │
│                          │
│ 系统管理                  │
│  ◇ 用户管理               │
│  ◇ 审计查询               │
└──────────────────────────┘
```

设计规则：

- 分组标题使用 12px、弱色、全大写式小标题（中文保持正常大小写），仅作分组，不进入 Tab 顺序。
- 六个导航项均为一级可点击项，不把“模型供应商”藏进二级弹出菜单。
- 模型、模型供应商、路由策略分别深链到资产页对应标签，使用 URL 作为当前标签的单一来源，例如 `?tab=provider`；详情页按资产种类选中对应项。
- 桌面展开仍为 224px；折叠宽度改为 **64px**。
- 折叠后隐藏分组标题和文字，保留 20px 图标和 Tooltip；菜单项 40×40，水平居中。品牌标志缩为 32×32，折叠时水平居中，不再保留 80px 时代的 22px 左右内边距。
- 折叠开关仍骑在右边框上，位置垂直居中，键盘可聚焦，`aria-expanded`/`aria-controls` 含义不变。
- 移动端 Drawer 继续 224px，显示完整分组和文字；不提供 64px 折叠态。
- 选中态使用浅蓝底 + 蓝色图标/文字，键盘 focus ring 不能被裁切。

建议验收尺寸：

| 状态 | 宽度 | 品牌块 | 菜单项 | 文字 |
|---|---:|---:|---:|---|
| 展开桌面 | 224px | 36px | 40px 高 | 显示 |
| 折叠桌面 | 64px | 32px | 40×40 | 隐藏，Tooltip |
| 移动 Drawer | 224px | 36px | 40px 高 | 显示 |

### 4.2 页面与路由

| 页面 | 路由 | 说明 |
|---|---|---|
| 模型列表 | `/admin/assets?tab=model` | 现有逻辑模型 |
| 模型供应商列表 | `/admin/assets?tab=provider` | 本期主要改造页 |
| 路由策略列表 | `/admin/assets?tab=route` | 增加上游模型绑定列 |
| Provider 详情 | `/admin/assets/provider/{id}` | 目录、版本、差异、直接发布与禁用 |
| Provider 编辑 | 列表/详情内的 960px 弹窗 | 保存后直接发布，保留版本与审计 |

供应商列表列建议：

| 列 | 内容 |
|---|---|
| 显示名称 / Provider ID | 主标题为显示名称，副标题为稳定 ID |
| 协议 | OpenAI Compatible / Anthropic Messages |
| Base URL | 单行省略，完整值用 Tooltip；不显示凭证 |
| 上游模型 | 当前发布版本的目录数量 |
| 状态 | 历史草稿/已发布/已禁用 |
| 更新时间 | 现有时间格式 |
| 操作 | 查看详情；有权限时“编辑草稿” |

## 5. 模型供应商编辑页

### 5.1 结构

使用 960px 宽弹窗（或同宽右侧 Drawer），单列滚动，底部操作栏吸底。

```text
┌─ 登记模型供应商 / 编辑模型供应商草稿 ────────────────── × ┐
│                                                             │
│ Provider ID *                                               │
│ [ acme-gateway                                          ]   │
│ 小写字母开头，发布后不可修改；用于唯一标识和派生凭证名。        │
│                                                             │
│ 显示名称                                                     │
│ [ ACME 网关                                             ]   │
│                                                             │
│ API 地址 *                                                   │
│ [ https://gateway.example/v1                            ]   │
│                                                             │
│ API 协议 *                                                   │
│ [ OpenAI Compatible                                  v ]   │
│                                                             │
│ 凭证引用 *                                                   │
│ [ providers/acme                                        ]   │
│ 此处只登记不透明引用；API Key 由服务端密钥文件映射提供。      │
│                                                             │
│ ─────────────────────────────────────────────────────────── │
│ 模型目录                              已选 4 个              │
│ [ + 添加模型 ]                         [ 获取可用模型 ]       │
│                                                             │
│ 尚未选择模型。可获取可用模型或手动添加；未加入目录的模型        │
│ 不会被路由使用。                                              │
│                                                             │
│ [取消]                                           [创建草稿]  │
└─────────────────────────────────────────────────────────────┘
```

### 5.2 字段与文案

| 字段 | 必填 | 规则 | 编辑态 |
|---|---|---|---|
| Provider ID | 是 | 复用资产 `name`；当前允许可见 ASCII，建议新值限制 `[a-z][a-z0-9._-]{0,63}`，已有值不追溯 | 不可改 |
| 显示名称 | 否 | 去首尾空格；为空时回退 Provider ID；长度上限与资产名称一致 | 可改，版本化 |
| API 地址 | 是 | 继续使用现有 Base URL 安全校验；仅 HTTP(S)，禁止用户信息、Query、Fragment | 可改 |
| API 协议 | 是 | 当前两个闭集；修改协议视为连接变化 | 可改 |
| 凭证引用 | 是 | 继续使用不透明 `credential_ref`，不做明文密钥输入 | 可改 |
| 模型目录 | 否 | 有序；最多 500 个；发布后不可原地修改 | 可增删改 |

页面不使用“API 密钥”字样，避免误导用户以为系统已经承担密文存储和轮换。若未来凭证管理上线，再提供凭证选择器，而不是直接录入明文。

### 5.3 模型目录行

收起态：

```text
⠿  k3.1-pro                             K3.1 Pro                ↑   ⌄   🗑
   upstream_model                       目录显示名              排序    展开 删除
```

展开态：

```text
上下文窗口 *                    最大输出 token *
[ 1048576                    ]  [ 128K                       ]
输入类型 *
[✓] 文本   [✓] 图片
推理等级                                          [开关]
档位         API 参数值
[off  v]     [关闭思考                                      ] 🗑
[low  v]     [low                                          ] 🗑
[high v]     [high                                         ] 🗑
[max  v]     [max                                          ] 🗑
[ + 添加档位 ]
```

规则：

- 排序只影响目录展示顺序；拖拽后立即更新本地顺序。
- 目录行主键是稳定 `provider_model_id`，`upstream_model` 才是发给上游的模型 ID；修改 ID 视为新模型。
- 新发现模型默认不填上下文和输出值，必须由用户确认；不猜测 `128K` 等默认值。
- `128K`、`1M` 仅作为输入辅助显示，保存为整数 token；失焦后回显换算值或原始整数。
- 输入类型至少选一项；当前标签只有“文本”“图片”。
- 推理开关关闭时保留档位草稿但不随请求发送；开启时至少一个档位，非 `off` 档必须有 API 参数值。
- `off` 行表示关闭思考；其 API 参数值可为空，由协议适配器按固定规则处理。
- 删除只从当前草稿目录移除，不删除历史版本。若该模型被已启用路由引用，前端提示影响，服务端发布时做最终拦截。
- 离开有未保存改动的目录时二次确认。

### 5.4 空态、加载与错误

| 场景 | 表现 |
|---|---|
| 尚无模型 | 虚线区域说明“未加入目录的模型不会被路由使用”，提供“获取可用模型”“添加模型” |
| 无已发布连接 | 发现按钮禁用，Tooltip：“请先保存并生效 Provider 连接” |
| 连接有未发布修改 | 发现按钮禁用，提示先发布连接 |
| 获取中 | 按钮 loading，防止重复提交；弹窗显示骨架/加载文案 |
| 发现为空 | “未发现可用模型”；可手动添加，不视为成功导入 |
| 凭证不可用 | “无法解析凭证引用，请检查凭证配置”；不显示上游原始错误体 |
| 401/403 | “上游拒绝访问，请检查凭证权限”；不展示 Key |
| 超时/网络失败 | 保留已有目录，提供重试；不自动重试 |
| 协议不支持/响应格式异常 | 提示改用“手动添加”；不解析半截数据 |
| 目录超过上限 | 阻止继续选择，提示最多 500 个 |
| 保存失败 | 保留表单和目录，展示稳定错误文案；超时结果未知时不自动重放 |

## 6. 获取可用模型弹窗

### 6.1 界面

弹窗宽 720–760px，二级弹窗，不与主表单共用滚动区。

```text
┌─ 选择可用模型 ─────────────────────────────── × ┐
│ 以下是当前 Provider 连接可发现的模型。勾选后       │
│ 只更新本次草稿，保存并发布后才会生效。             │
│                                                   │
│ [ 搜索模型                         ]   全选       │
│                                                   │
│ ☑ kimi-for-coding                                │
│ ☐ kimi-for-coding-highspeed                      │
│ ☑ k3                                             │
│ ☑ k3.1-pro                    已加入              │
│ ☑ k3.1-pro-highspeed          已加入              │
│                                                   │
│ ── 本次未发现但已在目录中（1） ─────────────────  │
│ ☑ legacy-model                保留原有配置        │
│                                                   │
│ 已选择 5 个           [取消]   [更新目录]         │
└───────────────────────────────────────────────────┘
```

### 6.2 交互规则

1. 打开时以“当前草稿目录”为选中基线，而不是以上一次发现结果为准。
2. 搜索结果只过滤当前可见列表；“全选”只作用于搜索结果集，按钮旁显示“已选 X / 当前结果 Y”。
3. 已加入目录的项显示“已加入”标签；重新勾选不覆盖已有配置。
4. 发现结果中缺少、但当前目录已有的模型放入“本次未发现但已在目录中”区并默认保留，防止分页截断或上游临时故障造成批量删除。
5. 新勾选的模型按 `upstream_model` 去重；用户点击“更新目录”后合并：
   - 新项追加到末尾，参数留空；
   - 已存在项保留原配置；
   - 明确取消勾选的已存在项从表单移除，但弹窗关闭前展示“将移除 1 个模型”的摘要。
6. “更新目录”只关闭弹窗并更新本地表单；主表单仍有“保存并生效”。不得把“更新目录”做成后端即时保存。
7. 用户取消弹窗时，不改动主表单。
8. 发现接口返回 `truncated=true` 时显示“结果已截断，仅展示前 500 个；不会自动移除未展示的已有模型”，仍允许搜索本地结果。

### 6.3 统计摘要

点击“更新目录”后，主表单顶部以轻量 Alert 显示：

```text
目录已更新：新增 2 个、保留 3 个、移除 1 个。尚未发布新版本。
```

关闭 Alert 不影响待保存状态。

## 7. 路由绑定设计

### 7.1 路由表单

当前“候选 Provider”一行改为：

```text
Provider *            上游模型 *              权重 *
[ acme-gateway  v ]   [ k3.1-pro          v ]  [ 100 ]
```

- 选择 Provider 后加载该 Provider **当前已发布版本**的上游模型目录。
- 上游模型选项显示 `upstream_model` 与显示名；保存的是稳定 `provider_model_id`。
- Provider 目录为空时不可新增候选，提示先完善 Provider 目录并发布。
- 切换 Provider 清空已选上游模型，避免跨 Provider 错配。
- 同一路由内仍禁止重复 Provider；是否允许同一 Provider 的多个上游模型作为不同候选，本期也禁止，保持权重语义简单。
- 已有历史候选若没有 `provider_model_id`，显示“历史未绑定，不可用于转发”，不能直接发布为可转发路由；需要用户补选。

### 7.2 发布影响

Provider 新版本发布时：

- 新增模型只扩展可选目录；
- 修改模型参数影响引用它的路由；
- 删除仍被已启用路由引用的模型必须拒绝发布，错误码 `provider_model_in_use`，并列出受影响路由（数量与可识别名称，不泄露凭证）；
- 用户应先发布移除该候选的新路由，再发布删除该上游模型的 Provider 版本。

快照加载仍做完整引用校验；指向不存在 Provider 模型的 `provider_model_id` 必须整版拒绝，不能带着半有效路由上线。迁移前的未绑定候选不影响快照加载，但会被排除而不可用，避免升级时让整份快照失效。

## 8. 数据模型

### 8.1 Domain 定义

`ProviderDefinition` 扩展为：

```text
ProviderDefinition
  protocol: ProviderProtocol
  base_url: ProviderBaseUrl
  credential_ref: String
  display_name: Option<String>
  models: Vec<ProviderModelDefinition>       // 有序，最多 500
```

`ProviderModelDefinition`：

```text
ProviderModelDefinition
  provider_model_id: Uuid                   // 稳定标识，跨版本不变
  upstream_model: String                    // 原样发给上游的模型 ID，区分大小写
  display_name: Option<String>
  max_context_tokens: u32                   // > 0
  max_output_tokens: u32                    // > 0 且 <= max_context_tokens
  input_modalities: BTreeSet<InputModality> // text | image，至少一项
  reasoning: Option<ReasoningDefinition>
  position: u32                             // 目录顺序，唯一
```

`ReasoningDefinition`：

```text
ReasoningDefinition
  levels: Vec<ReasoningLevel>               // 1..=8，档位不可重复
```

`ReasoningLevel`：

```text
ReasoningLevel
  level: ReasoningLevelKey                  // off | low | medium | high | max
  api_value: Option<String>                 // off 可为空；其他档必填，长度受限
  position: u32
```

`RouteCandidate` 扩展为：

```text
RouteCandidate
  provider_id: Uuid
  provider_model_id: Option<Uuid>            // 迁移期可空；新发布要求非空
  weight: u32
```

约束：

- `input_modalities` 不允许空集合；本期只接受 `text`、`image`。
- `max_output_tokens <= max_context_tokens`。
- `upstream_model` 去首尾空格后非空，最多 256 字节；禁止控制字符；保留大小写。
- `display_name` 去首尾空格，最多 100 字符；为空时回退 `upstream_model`。
- `provider_model_id` 在 Provider 内稳定且不可复用；同一 Provider 版本内 `upstream_model` 唯一。
- `api_value` 不是任意参数名/路径。协议适配器只翻译已声明的档位；`api_value` P0 仅支持标量字符串，禁止换行和超长内容。任意 Header、URL、方法或请求体覆盖一律拒绝。
- 推理等级为网关规范档位，不直接暴露上游枚举；适配器负责将规范档位映射到协议字段。

### 8.2 关系表

在现有资产表上做增量迁移：

| 表 | 变更 | 说明 |
|---|---|---|
| `provider_asset_versions` | 增加 `display_name text NULL` | 旧版本为 NULL 时回退资产名；不重写已发布行 |
| `provider_models` | 新表 | 稳定上游模型身份：`id uuid PK DEFAULT uuidv7()`、`provider_asset_id uuid NOT NULL`、`upstream_model text NOT NULL`、`created_at`；`UNIQUE(provider_asset_id, upstream_model)`；不随 Provider 版本删除 |
| `provider_model_versions` | 新表 | `(provider_asset_id, version, provider_model_id)` 主键，含 `display_name`、`max_context_tokens`、`max_output_tokens`、`input_modalities text[]`、`reasoning_enabled boolean`、`position`；外键绑定 Provider 版本和稳定模型身份 |
| `provider_model_reasoning_levels` | 新表 | `(provider_asset_id, version, provider_model_id, level)` 主键，含 `api_value text NULL`、`position` |
| `route_asset_candidates` | 增加 `provider_model_id uuid NULL` | 迁移期允许历史数据为空；增加 `(provider_asset_id, provider_model_id)` 复合外键，确保上游模型属于所选 Provider |
| 既有不可变触发器 | 扩展 | 新明细表发布后禁止 INSERT/UPDATE/DELETE；稳定 `provider_models` 行不可改 `upstream_model` |

不新增“发现结果”持久表。发现属于只读外部操作，结果只用于表单；发现结果数量、成功/失败和耗时写入现有审计或受控日志，禁止写入原始响应和凭证。

### 8.3 兼容与迁移

- 现有 `provider_asset_versions` 的已发布行不更新；`display_name` 为 NULL，API 输出时回退 `name`。
- 现有 Provider 迁移后模型目录为空，不允许自动猜测上游模型。
- 现有路由候选 `provider_model_id` 为 NULL，仍可读取、查看历史和生成差异；但不能用于真实转发。下一草稿发布时必须补齐，否则拒绝。
- `CreateProviderRequest` / `UpdateProviderDraftRequest` 增加可选 `display_name` 与 `models`：
  - 创建时省略等同空目录；
  - 更新时省略表示保留已有目录，显式 `[]` 才清空；
  - 响应始终返回完整目录。
- 所有 API DTO 保持 `deny_unknown_fields`；新字段由 OpenAPI 重新生成，禁止手改生成物。
- 历史版本差异新增模型级字段：新增/删除模型、上下文、最大输出、输入类型、推理档位与 API 值，均进入结构化审计；凭证仍只记录引用。

### 8.4 示例

```json
{
  "protocol": "openai_compatible",
  "base_url": "https://gateway.example/v1",
  "credential_ref": "providers/acme",
  "display_name": "ACME 网关",
  "models": [
    {
      "provider_model_id": "0198f5d0-7d1a-7a59-9d1e-5e8e7f4a1001",
      "upstream_model": "k3.1-pro",
      "display_name": "K3.1 Pro",
      "max_context_tokens": 1048576,
      "max_output_tokens": 131072,
      "input_modalities": ["text", "image"],
      "position": 0,
      "reasoning": {
        "levels": [
          {"level": "off", "api_value": null, "position": 0},
          {"level": "low", "api_value": "low", "position": 1},
          {"level": "high", "api_value": "high", "position": 2},
          {"level": "max", "api_value": "max", "position": 3}
        ]
      }
    }
  ]
}
```

该示例只表达结构，不代表当前已有该 Provider 或模型。

## 9. 模型发现接口

### 9.1 接口

```http
POST /api/admin/v1/providers/{id}/model-discovery
Content-Type: application/json

{
  "connection_version": 3
}
```

使用 `POST` 是因为该操作会解析受控凭证并发起有边界的出站请求，需要明确授权、审计和禁止缓存；它不写业务资产。

成功响应：

```json
{
  "provider_id": "0198f5d0-7d1a-7a59-9d1e-5e8e7f4a0001",
  "connection_version": 3,
  "protocol": "openai_compatible",
  "items": [
    {
      "upstream_model": "k3.1-pro",
      "display_name": "K3.1 Pro"
    }
  ],
  "truncated": false,
  "fetched_at": "2026-12-12T14:00:00Z"
}
```

不返回上游原始 JSON、请求 Header、凭证、完整错误链或 Base URL 查询参数。

### 9.2 协议适配

| 协议 | 模型发现 operation | 鉴权与固定 Header | 解析 |
|---|---|---|---|
| OpenAI Compatible | 基于已发布 Base URL 的模型列表 operation，路径由适配器固定 | `Authorization` 由凭证解析器注入；不接受前端 Header | 读取模型 ID、可选显示名及可确认的上下文/输出/模态/推理元数据；忽略未知字段 |
| Anthropic Messages | Anthropic Models List operation，路径与分页由适配器固定 | `x-api-key` 与 `anthropic-version` 由服务端凭证/配置注入 | 只读取模型 ID、显示名和可确认的元数据；未知字段忽略 |

- 同一 Base URL 的尾斜杠、版本段和路径拼接规则由适配器契约测试锁定；前端不拼接。
- 适配器必须禁用跨域重定向，连接时重新校验解析后的 IP，限制响应体大小、分页页数、并发和总超时。
- 发现只读；不支持通过发现接口发任意 HTTP 方法或调用聊天接口。
- 当前通过服务端 `[provider_credentials]` 静态密钥文件解析 `credential_ref`，并强制匹配 Provider 名称和 `allowed_origin`；未配置精确映射或归属不一致时返回 `credential_unavailable`，不会退回明文表单或假成功。

### 9.3 授权与审计

- 仅 `platform_admin` 可触发；`viewer`/`auditor` 不可触发，即使只读调用。
- 要求管理会话、同源校验、`Cache-Control: no-store`；不把响应缓存到浏览器或共享缓存。
- 审计记录：actor、`request_id`、Provider ID、连接版本、协议、结果类型、发现数量、是否截断、耗时；不记录模型原始响应和凭证。
- 错误码建议：`provider_not_found`、`provider_connection_not_published`、`provider_connection_changed`、`model_discovery_unsupported`、`credential_unavailable`、`upstream_unauthorized`、`upstream_timeout`、`invalid_discovery_response`、`discovery_truncated`（作为成功响应字段而非错误）。
- 写接口超时结果未知时不自动重试；发现是只读操作，允许用户手动重试，但需防重复点击。

### 9.4 调用链

```text
POST /providers/{id}/model-discovery
→ 管理会话 + platform_admin 授权 + 同源校验
→ Handler / DTO
→ DiscoverProviderModels（Application）
→ 读取已发布 Provider 版本与模型目录基线
→ ProviderTargetValidator（连接时目标复核）
→ CredentialResolver（解析 credential_ref）
→ ProviderModelDiscovery Port
→ OpenAI/Anthropic 出站适配器（固定路径、有界分页/响应体、超时、禁重定向）
→ 结果清洗、截断标记
→ 审计（不写资产）
→ DiscoveryResponse
```

草稿保存继续走现有链路：

```text
PUT /providers/{id}/draft
→ Application 资产用例
→ Domain ProviderDefinition 校验（连接、目录、推理档位、上限）
→ 事务写 Provider 版本及目录明细
→ 差异与审计
→ 候选定义校验与直接发布
```

## 10. 前端组件拆分建议

| 组件 | 职责 |
|---|---|
| `ProviderFormModal` | 连接字段 + 目录容器；保存并直接发布；复用 `AssetFormModal` 外层状态 |
| `ProviderModelCatalog` | 空态、行列表、排序、添加/删除、批量摘要 |
| `ProviderModelRow` | 收起/展开、上下文/输出/输入类型/推理配置、行级校验 |
| `ReasoningLevelEditor` | 档位选择、API 参数值、增删与去重 |
| `ModelDiscoveryModal` | 搜索、过滤后全选、发现结果、未发现但已选、更新目录 |
| `ProviderModelSummary` | 详情页/列表的目录数量与关键参数汇总 |
| `RouteProviderModelSelect` | Provider → 上游模型级联选择 |

复用 `AssetDetailPage` 的版本、差异、直接发布与禁用组件，不新建另一套 Provider 流程。模型发现使用独立请求状态，失败不得让主表单进入成功状态。

## 11. 验收标准

### 11.1 页面与交互

- 供应商列表能区分显示名称与稳定 Provider ID，不展示凭证。
- 未选模型时明确说明默认拒绝，不出现“目录外 ID 可直接发送”。
- 获取弹窗支持搜索、仅对搜索结果全选、全选计数、已加入标记和取消。
- 更新目录只改表单；未保存离开有二次确认。
- 发现结果缺失的已有模型默认保留，截断时不静默删除。
- 每个模型可配置上下文、最大输出、输入类型、推理开关和档位；参数校验可判定。
- 路由候选必须显示并保存 Provider + 上游模型；历史未绑定项有明确警示。
- 左侧菜单按三组展示；桌面折叠宽度为 64px，Tooltip、键盘和移动端仍可用。

### 11.2 数据与安全

- Provider 发布后目录明细不可改；修改产生新版本，差异包含目录字段。
- 删除被已启用路由引用的上游模型会被服务端拒绝，且提示可操作下一步。
- 发现接口不接受任意 URL、凭证、方法或 Header；只使用已发布连接。
- 非 `platform_admin` 触发发现返回 403；未发布连接返回 409；不泄露上游响应和凭证。
- 日志、审计和错误响应不含 API Key、Authorization、完整上游响应。
- 快照遇到悬空 `provider_model_id` 时整版失败关闭。
- 旧 Provider/旧路由数据可读，未绑定上游模型的数据不可用于真实转发。

### 11.3 测试

- Domain 纯单元测试：模型数量/上限、上下文与输出关系、档位唯一性、`off` 语义、删除被引用模型。
- Application fake port：发现成功、空结果、401/403、超时、响应损坏、截断、连接版本变化。
- Outbound adapter 契约测试：两种协议的固定路径、鉴权 Header、分页上限、响应解析、禁重定向。
- HTTP 契约测试：权限、同源、稳定错误码、无敏感字段。
- PostgreSQL 迁移与触发器测试：历史行不重写、发布后明细不可变、复合外键。
- 前端组件/交互测试：目录合并、截断保留、路由级联、折叠宽度和分组导航可访问性。

### 11.4 指标

只定义观测项，不预造目标值：

- Provider 从登记到首次可路由的完成率与耗时；
- 发现请求成功率、空结果率、超时率和手动添加兜底率；
- 目录配置校验失败率与常见错误字段；
- 新路由的上游模型绑定覆盖率；
- 已发布 Provider 被路由引用的模型删除拦截次数；
- 折叠导航使用率、导航相关误点/回退和键盘操作成功率。

## 12. 分期与实施顺序

### Phase 0：导航分组与窄折叠（可独立上线）

- `AdminLayout` 改为分组项，宽度 224 → 64；
- URL 驱动资产页标签，深链模型/供应商/路由；
- 更新布局测试和响应式样式。

### Phase 1：Provider 目录与路由绑定（不依赖真实发现）

- Provider 增加 `display_name`、模型目录及推理档位；
- 手动添加/编辑模型；
- Provider 详情、差异、发布影响；
- 路由候选绑定 `provider_model_id`；
- 数据迁移、兼容读取和发布拦截。

### Phase 2：受控模型发现

- 凭证解析能力（硬前置）；
- OpenAI Compatible / Anthropic Messages 发现适配器；
- 发现 API、审计、限流/超时/响应上限；
- 前端发现弹窗与合并逻辑。

### Phase 3：真实转发与参数生效

- 数据面按路由候选的 `provider_model_id` 选择上游模型；
- 推理档位映射、输入类型校验、有效上下文/输出上限；
- 真实 Provider 调用、流式、用量与错误处理另行按总体设计验收。

本轮明确不做：Gemini、自动生成逻辑模型/路由、模型试聊、明文凭证管理、批量参数模板、目录外模型透传。

## 13. 实施状态

已落地：

- 左侧导航“运行观测 / 模型接入 / 系统管理”分组，模型、模型供应商、路由策略 URL 深链，桌面折叠 64px。
- Provider 显示名称、版本化上游模型目录、上下文窗口、最大输出、输入类型、推理档位与 API 参数值。
- 路由候选绑定 Provider 当前发布目录中的 `provider_model_id`，快照和服务端发布均校验绑定；删除被启用路由引用的上游模型返回 `provider_model_in_use`。
- Provider 目录和路由绑定的 OpenAPI/TypeScript 契约、迁移、领域/API/前端测试已同步。
- 静态服务端密钥文件解析、OpenAI/Anthropic 发现适配器、发现 API、进程内限流、连接时地址校验和结果审计。
- 前端发现弹窗、搜索/过滤全选、保留/移除合并和可选元数据预填。
- 人工审核状态和 API 已移除；创建与编辑由管理员在单事务中直接发布。

尚未落地：

- 真实 Provider 聊天转发和推理参数翻译。
- KMS/Vault 密文凭证、Provider 级细粒度凭证所有权和自动轮换。
- Gemini 协议、自动创建逻辑模型/路由、批量参数模板。

## 14. 已确认与后续事项

1. 采用“先发布连接，再发现模型”的两阶段安全路径；不允许浏览器提交任意目标或 API Key。
2. 发现结果只进入 Provider 本地表单，不自动创建全局模型和路由。
3. 当前只支持 OpenAI Compatible 与 Anthropic Messages Models List；具体兼容上游不实现该 operation 时明确返回不支持。
4. 前期凭证使用服务端静态密钥文件；后续接 KMS/Vault 时仍通过 `CredentialResolver` Port 演进。
5. 逻辑模型上限与上游模型上限的冲突处理建议在真实转发阶段采用 `min`；若业务希望上游覆盖逻辑上限，需要明确治理例外。
6. 历史路由未绑定上游模型时保持只读兼容，但禁止真实转发，避免静默猜测上游模型 ID。
