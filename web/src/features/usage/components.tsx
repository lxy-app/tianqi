import {
  Button,
  Card,
  Col,
  Descriptions,
  Drawer,
  Empty,
  Input,
  Row,
  Segmented,
  Select,
  Space,
  Statistic,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { useMemo, useState } from 'react';
import { Link } from 'react-router-dom';
import type { AccountUsage } from '../account/types';
import { formatDateOnly, formatDateTime, formatDuration, formatPercent, formatTokenCount } from '../../shared/format';
import { formatAmount } from '../../shared/money';
import {
  authMethodLabels,
  chargeBasisLabels,
  errorCodeLabels,
  routeSelectionLabels,
  usageLabel,
  usageSourceLabels,
  usageStatusColor,
  usageStatusLabels,
} from '../../shared/usageLabels';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import {
  createUsageRange,
  customUsageRange,
  rangeDates,
  usagePresets,
  usageRangeError,
} from './range';
import type { UsagePreset } from './range';
import type {
  UsageAmounts,
  UsageBucket,
  UsageListFilters,
  UsageModelRow,
  UsageRangeValue,
  UsageSummary,
  UsageTokenTotals,
  UsageTotals,
  UsageUserUsage,
} from './types';
import type { AdminUsage } from './types';

export type UsageRecord = AccountUsage | AdminUsage;

export function UsageStatusTag({ status }: { status: string }) {
  return (
    <Tag color={usageStatusColor(status)}>
      {usageLabel(usageStatusLabels, status)}
    </Tag>
  );
}

interface UsageRangePickerProps {
  value: UsageRangeValue;
  onChange: (range: UsageRangeValue) => void;
}

export function UsageRangePicker(props: UsageRangePickerProps) {
  const key = props.value.preset
    ? `${props.value.preset}:${props.value.from}:${props.value.to}:${props.value.granularity}`
    : `custom:${props.value.granularity}`;
  return <UsageRangePickerInput key={key} {...props} />;
}

function UsageRangePickerInput({ value, onChange }: UsageRangePickerProps) {
  const [fromDate, toDate] = rangeDates(value);
  const [draftFrom, setDraftFrom] = useState(fromDate);
  const [draftTo, setDraftTo] = useState(toDate);
  const draftRange = customUsageRange(draftFrom, draftTo, value.granularity);
  const error = draftRange ? usageRangeError(draftRange) : '请选择有效的开始和结束日期。';
  const rangeTooLongForHour = new Date(value.to).getTime() - new Date(value.from).getTime() > 7 * 24 * 60 * 60 * 1000;

  const updateCustom = (nextFrom: string, nextTo: string) => {
    setDraftFrom(nextFrom);
    setDraftTo(nextTo);
    const next = customUsageRange(nextFrom, nextTo, value.granularity);
    if (next && !usageRangeError(next)) onChange(next);
  };

  return (
    <Space wrap size={[8, 8]} className="usage-range-picker">
      <Space wrap size={4}>
        {usagePresets.map((preset) => (
          <Button
            key={preset.key}
            size="small"
            type={value.preset === preset.key ? 'primary' : 'default'}
            aria-pressed={value.preset === preset.key}
            onClick={() =>
              onChange(createUsageRange(
                preset.key as UsagePreset,
                new Date(),
                preset.key === 'today' || preset.key === '24h'
                  ? 'hour'
                  : preset.key === '30d' || preset.key === 'month'
                    ? 'day'
                    : value.granularity,
              ))
            }
          >
            {preset.label}
          </Button>
        ))}
      </Space>
      <Space size={4} wrap>
        <Input
          aria-label="统计开始日期"
          type="date"
          value={draftFrom}
          onChange={(event) => updateCustom(event.target.value, draftTo)}
          className="usage-date-input"
        />
        <Typography.Text type="secondary">至</Typography.Text>
        <Input
          aria-label="统计结束日期"
          type="date"
          value={draftTo}
          onChange={(event) => updateCustom(draftFrom, event.target.value)}
          className="usage-date-input"
        />
      </Space>
      <Select
        id="usage-granularity-select"
        aria-label="统计粒度"
        size="small"
        value={value.granularity}
        options={[
          { value: 'day', label: '按天', disabled: value.preset === '24h' },
          { value: 'hour', label: '按小时（≤7 天）', disabled: rangeTooLongForHour },
        ]}
        onChange={(granularity) => {
          onChange({ ...value, granularity });
        }}
        className="usage-granularity-select"
      />
      <Typography.Text type="secondary">时区 UTC+8</Typography.Text>
      {error ? <Typography.Text type="danger">{error}</Typography.Text> : null}
    </Space>
  );
}

function amountFor(amounts: UsageAmounts[], currency: string) {
  return amounts.find((amount) => amount.currency === currency);
}

function AmountText({ amounts }: { amounts: UsageAmounts[] }) {
  if (amounts.length === 0) return <Typography.Text type="secondary">—</Typography.Text>;
  return (
    <Space orientation="vertical" size={0}>
      {amounts.map((amount) => (
        <span key={amount.currency} className="usage-number">
          {formatAmount(amount.charged_micros, amount.currency)}
        </span>
      ))}
    </Space>
  );
}

export function UsageSummaryCards({ totals }: { totals: UsageTotals }) {
  const { calls, tokens } = totals;
  return (
    <Row gutter={[12, 12]} className="usage-summary-cards">
      <Col xs={24} sm={12} xl={6}>
        <Card size="small" className="usage-metric-card">
          <Statistic title="请求数" value={calls.total.toLocaleString('zh-CN')} />
          <Typography.Text type="secondary">
            成功率 {formatPercent(totals.success_rate)} · 未结算 {calls.unknown + calls.pending} 笔
          </Typography.Text>
        </Card>
      </Col>
      <Col xs={24} sm={12} xl={6}>
        <Card size="small" className="usage-metric-card">
          <Statistic title="已确认 Token" value={formatTokenCount(tokens.total, true)} />
          <Typography.Text type="secondary">
            输入 {formatTokenCount(tokens.input, true)} · 输出 {formatTokenCount(tokens.output, true)}
          </Typography.Text>
        </Card>
      </Col>
      <Col xs={24} sm={12} xl={6}>
        <Card size="small" className="usage-metric-card">
          <Statistic title="缓存命中率" value={formatPercent(totals.cache_hit_rate)} />
          <Typography.Text type="secondary">
            缓存读取 {formatTokenCount(tokens.cache_read_input, true)} · 用量缺失 {calls.missing_usage} 笔
          </Typography.Text>
        </Card>
      </Col>
      <Col xs={24} sm={12} xl={6}>
        <Card size="small" className="usage-metric-card">
          <Typography.Text type="secondary">扣费（按币种）</Typography.Text>
          <div className="usage-metric-card__amounts">
            {totals.amounts.length > 0 ? (
              totals.amounts.map((amount) => (
                <div key={amount.currency}>
                  <strong>{formatAmount(amount.charged_micros, amount.currency)}</strong>
                  <Typography.Text type="secondary">
                    {' '}按预留 {formatAmount(amount.charged_by_reservation_micros, amount.currency)}
                  </Typography.Text>
                </div>
              ))
            ) : (
              <Typography.Text type="secondary">暂无扣费</Typography.Text>
            )}
          </div>
        </Card>
      </Col>
    </Row>
  );
}

type TrendMetric = 'tokens' | 'CNY' | 'USD';

interface UsageTrendChartProps {
  series: UsageBucket[];
  title?: string;
}

export function UsageTrendChart({ series, title = '用量趋势' }: UsageTrendChartProps) {
  const [metric, setMetric] = useState<TrendMetric>('tokens');
  const [showTable, setShowTable] = useState(false);
  const tokenMode = metric === 'tokens';
  const values = useMemo(
    () =>
      series.map((bucket) => {
        if (tokenMode) {
          return [
            bucket.tokens.input,
            bucket.tokens.output,
            bucket.tokens.cache_creation_input,
            bucket.tokens.cache_read_input,
          ];
        }
        const amount = amountFor(bucket.amounts, metric);
        return [amount?.charged_by_usage_micros ?? 0, amount?.charged_by_reservation_micros ?? 0];
      }),
    [metric, series, tokenMode],
  );
  const max = Math.max(1, ...values.map((parts) => parts.reduce((sum, value) => sum + value, 0)));
  const labels = tokenMode
    ? ['输入', '输出', '缓存写入', '缓存读取']
    : ['按用量扣费', '按预留扣费'];
  const colors = tokenMode ? ['#1677ff', '#52c41a', '#faad14', '#9254de'] : ['#1677ff', '#fa8c16'];
  const chartWidth = 920;
  const chartHeight = 250;
  const plotLeft = 42;
  const plotTop = 16;
  const plotWidth = 850;
  const plotHeight = 178;
  const slot = series.length > 0 ? plotWidth / series.length : plotWidth;
  const barWidth = Math.max(3, Math.min(46, slot * 0.64));
  const hasValues = values.some((parts) => parts.some((value) => value > 0));

  const tableColumns: TableProps<UsageBucket>['columns'] = [
    {
      title: '时间',
      dataIndex: 'bucket_start',
      key: 'bucket_start',
      render: (value: string) => formatDateTime(value),
    },
    { title: '请求数', dataIndex: 'calls', key: 'calls', align: 'right' },
    ...(tokenMode
      ? [
          {
            title: 'Token 总量',
            key: 'tokens',
            align: 'right' as const,
            render: (_: unknown, bucket: UsageBucket) => formatTokenCount(bucket.tokens.total),
          },
        ]
      : [
          {
            title: `扣费 ${metric}`,
            key: 'charged',
            align: 'right' as const,
            render: (_: unknown, bucket: UsageBucket) => {
              const amount = amountFor(bucket.amounts, metric);
              return amount ? formatAmount(amount.charged_micros, metric) : '—';
            },
          },
        ]),
  ];

  return (
    <Card
      title={title}
      extra={
        <Segmented
          aria-label="趋势指标"
          size="small"
          value={metric}
          options={[
            { value: 'tokens', label: 'Token' },
            { value: 'CNY', label: '扣费 CNY' },
            { value: 'USD', label: '扣费 USD' },
          ]}
          onChange={(next) => setMetric(next as TrendMetric)}
        />
      }
    >
      {series.length === 0 || !hasValues ? (
        <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description="所选范围内没有可展示的用量" />
      ) : (
        <div className="usage-trend-chart">
          <svg
            viewBox={`0 0 ${chartWidth} ${chartHeight}`}
            role="img"
            aria-label={`${title}，${tokenMode ? 'Token' : `扣费 ${metric}`}`}
          >
            {[0, 0.5, 1].map((ratio) => {
              const y = plotTop + plotHeight * ratio;
              return (
                <g key={ratio}>
                  <line x1={plotLeft} x2={plotLeft + plotWidth} y1={y} y2={y} className="usage-chart-grid" />
                  <text x={plotLeft - 8} y={y + 4} textAnchor="end" className="usage-chart-axis-label">
                    {tokenMode
                      ? formatTokenCount(max * (1 - ratio), true)
                      : (max * (1 - ratio) / 1_000_000).toFixed(2)}
                  </text>
                </g>
              );
            })}
            {series.map((bucket, index) => {
              const x = plotLeft + slot * index + (slot - barWidth) / 2;
              let offset = 0;
              return (
                <g key={bucket.bucket_start}>
                  {values[index].map((value, partIndex) => {
                    const height = (value / max) * plotHeight;
                    const y = plotTop + plotHeight - offset - height;
                    offset += height;
                    return (
                      <rect
                        key={`${bucket.bucket_start}-${labels[partIndex]}`}
                        x={x}
                        y={y}
                        width={barWidth}
                        height={Math.max(0, height)}
                        fill={colors[partIndex]}
                        rx={2}
                      >
                        <title>
                          {`${formatDateTime(bucket.bucket_start)} ${labels[partIndex]}：${
                            tokenMode
                              ? formatTokenCount(value)
                              : formatAmount(value, metric)
                          }`}
                        </title>
                      </rect>
                    );
                  })}
                  {(index % Math.max(1, Math.ceil(series.length / 7)) === 0 || index === series.length - 1) && (
                    <text
                      x={x + barWidth / 2}
                      y={plotTop + plotHeight + 24}
                      textAnchor="middle"
                      className="usage-chart-axis-label"
                    >
                      {formatDateOnly(bucket.bucket_start)}
                    </text>
                  )}
                </g>
              );
            })}
          </svg>
          <Space wrap size="middle" className="usage-chart-legend">
            {labels.map((label, index) => (
              <span key={label}>
                <i style={{ backgroundColor: colors[index] }} /> {label}
              </span>
            ))}
          </Space>
        </div>
      )}
      <Button size="small" type="link" onClick={() => setShowTable((visible) => !visible)}>
        {showTable ? '收起数据表' : '查看数据表'}
      </Button>
      {showTable ? (
        <Table<UsageBucket>
          rowKey="bucket_start"
          size="small"
          columns={tableColumns}
          dataSource={series}
          pagination={false}
          scroll={{ x: 620 }}
        />
      ) : null}
    </Card>
  );
}

function modelLabel(model: UsageModelRow) {
  return model.model_display_name || ('model_name' in model ? model.model_name : null) || model.logical_model;
}

function averageTokens(tokens: UsageTokenTotals) {
  return tokens.calls_with_usage > 0 ? tokens.total / tokens.calls_with_usage : null;
}

interface ModelUsageTableProps {
  items: UsageModelRow[];
  loading?: boolean;
  onSelect?: (model: UsageModelRow) => void;
}

export function ModelUsageTable({ items, loading = false, onSelect }: ModelUsageTableProps) {
  const totalTokens = Math.max(1, ...items.map((item) => item.tokens.total));
  const columns: TableProps<UsageModelRow>['columns'] = [
    {
      title: '模型',
      key: 'model',
      render: (_, model) => (
        <div className="usage-model-cell">
          {onSelect ? (
            <Button type="link" size="small" onClick={() => onSelect(model)}>
              {modelLabel(model)}
            </Button>
          ) : (
            <strong>{modelLabel(model)}</strong>
          )}
          <Typography.Text type="secondary">{model.logical_model}</Typography.Text>
        </div>
      ),
    },
    { title: '请求数', dataIndex: 'calls', key: 'calls', align: 'right', render: (value: number) => value.toLocaleString('zh-CN') },
    {
      title: 'Token 总量',
      key: 'tokens',
      align: 'right',
      render: (_, model) => (
        <Space orientation="vertical" size={0} className="usage-number-cell">
          <span>{formatTokenCount(model.tokens.total)}</span>
          <span className="usage-share-bar"><i style={{ width: `${(model.tokens.total / totalTokens) * 100}%` }} /></span>
        </Space>
      ),
    },
    { title: '平均 Token/次', key: 'average', align: 'right', render: (_, model) => formatTokenCount(averageTokens(model.tokens)) },
    { title: '扣费', key: 'amounts', align: 'right', render: (_, model) => <AmountText amounts={model.amounts} /> },
    { title: '缓存命中率', key: 'cache', align: 'right', render: (_, model) => formatPercent(model.cache_hit_rate) },
    { title: 'P95 TTFT', key: 'ttft', align: 'right', render: (_, model) => formatDuration(model.performance.ttft_p95_ms) },
  ];
  return (
    <Table<UsageModelRow>
      rowKey={(model) => 'logical_model_id' in model ? model.logical_model_id : model.logical_model}
      size="small"
      columns={columns}
      dataSource={items}
      loading={loading}
      pagination={false}
      scroll={{ x: 1000 }}
      locale={{ emptyText: '所选范围内没有模型用量' }}
    />
  );
}

interface UserUsageTableProps {
  items: UsageUserUsage[];
  loading?: boolean;
}

export function UserUsageTable({ items, loading = false }: UserUsageTableProps) {
  const columns: TableProps<UsageUserUsage>['columns'] = [
    {
      title: '用户',
      key: 'user',
      render: (_, user) => (
        <div className="usage-user-cell">
          <Link to={`/admin/users/${encodeURIComponent(user.user_id)}`}>{user.display_name}</Link>
          <Typography.Text type="secondary">{user.email ?? user.user_id}</Typography.Text>
        </div>
      ),
    },
    { title: '请求数', key: 'calls', align: 'right', render: (_, user) => user.calls.total.toLocaleString('zh-CN') },
    { title: '成功率', key: 'success', align: 'right', render: (_, user) => formatPercent(user.success_rate) },
    { title: 'Token 总量', key: 'tokens', align: 'right', render: (_, user) => formatTokenCount(user.tokens.total) },
    { title: '平均 Token/次', key: 'average', align: 'right', render: (_, user) => formatTokenCount(averageTokens(user.tokens)) },
    { title: '扣费', key: 'amounts', align: 'right', render: (_, user) => <AmountText amounts={user.amounts} /> },
  ];
  return (
    <Table<UsageUserUsage>
      rowKey="user_id"
      size="small"
      columns={columns}
      dataSource={items}
      loading={loading}
      pagination={false}
      scroll={{ x: 900 }}
      locale={{ emptyText: '所选范围内没有用户用量' }}
    />
  );
}

interface UsageFiltersProps {
  value: UsageListFilters;
  models?: string[];
  onChange: (filters: UsageListFilters) => void;
}

export function UsageFilters({ value, models = [], onChange }: UsageFiltersProps) {
  return (
    <Space wrap className="usage-list-filters">
      <Select
        id="usage-model-filter"
        aria-label="按模型筛选调用"
        allowClear
        showSearch
        placeholder="全部模型"
        value={value.logical_model}
        options={models.map((model) => ({ value: model, label: model }))}
        onChange={(logical_model) => onChange({ ...value, logical_model })}
        className="usage-filter-model"
      />
      <Select
        id="usage-status-filter"
        aria-label="按状态筛选调用"
        allowClear
        placeholder="全部状态"
        value={value.status}
        options={Object.entries(usageStatusLabels).map(([status, label]) => ({ value: status, label }))}
        onChange={(status) => onChange({ ...value, status })}
        className="usage-filter-status"
      />
      <Select
        id="usage-basis-filter"
        aria-label="按扣费依据筛选调用"
        allowClear
        placeholder="全部扣费依据"
        value={value.charge_basis}
        options={Object.entries(chargeBasisLabels).map(([basis, label]) => ({ value: basis, label }))}
        onChange={(charge_basis) => onChange({ ...value, charge_basis })}
        className="usage-filter-basis"
      />
      {(value.logical_model || value.status || value.charge_basis) && (
        <Button size="small" onClick={() => onChange({ ...value, logical_model: undefined, status: undefined, charge_basis: undefined })}>
          清除筛选
        </Button>
      )}
    </Space>
  );
}

interface UsageRecordTableProps {
  items: UsageRecord[];
  loading?: boolean;
  showAttribution?: boolean;
  onSelect: (usage: UsageRecord) => void;
  pagination?: TableProps<UsageRecord>['pagination'];
}

export function UsageRecordTable({
  items,
  loading = false,
  showAttribution = false,
  onSelect,
  pagination,
}: UsageRecordTableProps) {
  const columns: TableProps<UsageRecord>['columns'] = [
    { title: '时间', dataIndex: 'created_at', key: 'created_at', width: 180, render: (value: string) => formatDateTime(value) },
    { title: '逻辑模型', dataIndex: 'logical_model', key: 'logical_model', ellipsis: true },
    { title: '状态', dataIndex: 'status', key: 'status', width: 110, render: (value: string) => <UsageStatusTag status={value} /> },
    {
      title: '扣费',
      key: 'charged',
      align: 'right',
      render: (_, usage) => usage.charged_micros == null ? '—' : formatAmount(usage.charged_micros, usage.currency),
    },
    { title: '输入 Token', key: 'input', align: 'right', render: (_, usage) => formatTokenCount(usage.usage.input_tokens) },
    { title: '输出 Token', key: 'output', align: 'right', render: (_, usage) => formatTokenCount(usage.usage.output_tokens) },
    {
      title: '缓存 Token',
      key: 'cache',
      align: 'right',
      render: (_, usage) => `写 ${formatTokenCount(usage.usage.cache_creation_input_tokens)} / 读 ${formatTokenCount(usage.usage.cache_read_input_tokens)}`,
    },
    { title: 'TTFT', dataIndex: 'ttft_ms', key: 'ttft', align: 'right', render: (value: number | null) => formatDuration(value) },
    { title: '耗时', dataIndex: 'duration_ms', key: 'duration', align: 'right', render: (value: number | null) => formatDuration(value) },
    ...(showAttribution
      ? [
          { title: '认证方式', key: 'auth', render: (_: unknown, usage: UsageRecord) => usageLabel(authMethodLabels, usage.auth_method) },
          { title: '命中用户组', key: 'group', render: (_: unknown, usage: UsageRecord) => 'matched_group_name' in usage ? usage.matched_group_name ?? '—' : '—' },
          { title: '路由选择', key: 'route', render: (_: unknown, usage: UsageRecord) => 'route_selection' in usage ? usageLabel(routeSelectionLabels, usage.route_selection) : '—' },
        ]
      : []),
    {
      title: '详情',
      key: 'detail',
      fixed: 'right',
      width: 72,
      render: (_, usage) => (
        <Button size="small" aria-label={`查看请求 ${usage.request_id}`} onClick={() => onSelect(usage)}>
          查看
        </Button>
      ),
    },
  ];
  return (
    <Table<UsageRecord>
      rowKey="id"
      size="small"
      columns={columns}
      dataSource={items}
      loading={loading}
      pagination={pagination}
      scroll={{ x: showAttribution ? 1450 : 1220 }}
      locale={{ emptyText: '当前筛选条件下没有调用记录' }}
    />
  );
}

function ChargeExplanation({ usage }: { usage: UsageRecord }) {
  if (usage.charge_basis === 'reservation') {
    return (
      <Typography.Text type="warning">
        上游未返回用量，按预留金额扣费。预留按输出上限与输入上界估算，可能高于实际成本。
      </Typography.Text>
    );
  }
  if (usage.status === 'unknown') {
    return (
      <Typography.Text type="warning">
        请求已发出但结果未知，系统保留预留金额，等待对账后结算或释放。
      </Typography.Text>
    );
  }
  return null;
}

function ChargeFormula({ usage }: { usage: UsageRecord }) {
  if (usage.charge_basis !== 'usage' || usage.charged_micros == null) return '—';
  const p = usage.pricing;
  const terms = [
    ['输入', usage.usage.input_tokens, p.input_micros_per_million_tokens],
    ['输出', usage.usage.output_tokens, p.output_micros_per_million_tokens],
    ['缓存写入', usage.usage.cache_creation_input_tokens, p.cache_creation_input_micros_per_million_tokens],
    ['缓存读取', usage.usage.cache_read_input_tokens, p.cache_read_input_micros_per_million_tokens],
  ].filter((term): term is [string, number, number] => typeof term[1] === 'number');
  return (
    <Space orientation="vertical" size={4}>
      {terms.map(([label, tokens, price]) => (
        <span key={label}>{label}：{formatTokenCount(tokens)} × {formatAmount(price, usage.currency)} / 百万 Token</span>
      ))}
      <Typography.Text type="secondary">各档金额相加后按 micro 向上取整一次，合计 {formatAmount(usage.charged_micros, usage.currency)}。</Typography.Text>
    </Space>
  );
}

export function UsageDetailDrawer({ usage, onClose }: { usage: UsageRecord | null; onClose: () => void }) {
  if (!usage) return null;
  return (
    <Drawer open title="请求详情" size="large" onClose={onClose} destroyOnHidden>
      <Space orientation="vertical" size="middle" className="full-width">
        <Descriptions
          column={1}
          size="small"
          items={[
            { key: 'request', label: 'Request ID', children: <Typography.Text code copyable>{usage.request_id}</Typography.Text> },
            { key: 'model', label: '逻辑模型', children: usage.logical_model },
            { key: 'status', label: '状态', children: <UsageStatusTag status={usage.status} /> },
            { key: 'auth', label: '认证方式', children: usageLabel(authMethodLabels, usage.auth_method) },
            { key: 'created', label: '创建时间', children: formatDateTime(usage.created_at) },
            { key: 'first-byte', label: '首字节时间', children: formatDateTime(usage.first_byte_at) },
            { key: 'ended', label: '结束时间', children: formatDateTime(usage.ended_at) },
            { key: 'ttft', label: 'TTFT', children: formatDuration(usage.ttft_ms) },
            { key: 'duration', label: '耗时', children: formatDuration(usage.duration_ms) },
            { key: 'tokens', label: '输入 Token', children: formatTokenCount(usage.usage.input_tokens) },
            { key: 'output', label: '输出 Token', children: formatTokenCount(usage.usage.output_tokens) },
            { key: 'cache-write', label: '缓存写入 Token', children: formatTokenCount(usage.usage.cache_creation_input_tokens) },
            { key: 'cache-read', label: '缓存读取 Token', children: formatTokenCount(usage.usage.cache_read_input_tokens) },
            { key: 'usage-source', label: '用量来源', children: usageLabel(usageSourceLabels, usage.usage_source) },
            { key: 'max', label: '请求输出上限（max_tokens）', children: formatTokenCount(usage.max_tokens) },
            { key: 'currency', label: '计价币种', children: usage.currency },
            { key: 'reserved', label: '预留金额', children: formatAmount(usage.reserved_micros, usage.currency) },
            { key: 'charged', label: '扣费', children: usage.charged_micros == null ? '—' : formatAmount(usage.charged_micros, usage.currency) },
            { key: 'basis', label: '扣费依据', children: usageLabel(chargeBasisLabels, usage.charge_basis) },
            { key: 'error', label: '错误码', children: usageLabel(errorCodeLabels, usage.error_code) },
          ]}
        />
        <Card size="small" title="调用时冻结单价（每百万 Token）">
          <Descriptions
            column={1}
            size="small"
            items={[
              { key: 'input', label: '输入', children: formatAmount(usage.pricing.input_micros_per_million_tokens, usage.currency) },
              { key: 'output', label: '输出', children: formatAmount(usage.pricing.output_micros_per_million_tokens, usage.currency) },
              { key: 'cache-write', label: '缓存写入', children: formatAmount(usage.pricing.cache_creation_input_micros_per_million_tokens, usage.currency) },
              { key: 'cache-read', label: '缓存读取', children: formatAmount(usage.pricing.cache_read_input_micros_per_million_tokens, usage.currency) },
            ]}
          />
        </Card>
        <Card size="small" title="扣费计算">
          <ChargeFormula usage={usage} />
        </Card>
        <ChargeExplanation usage={usage} />
        {'channel_id' in usage ? (
          <Card size="small" title="路由归因">
            <Descriptions
              column={1}
              size="small"
              items={[
                { key: 'channel', label: 'Channel ID', children: usage.channel_id ?? '—' },
                { key: 'route', label: 'Route ID', children: usage.route_id ?? '—' },
                { key: 'group', label: '命中用户组', children: usage.matched_group_name ?? usage.matched_group_id ?? '—' },
                { key: 'selection', label: '路由选择', children: usageLabel(routeSelectionLabels, usage.route_selection) },
                { key: 'priority', label: '组路由优先级', children: usage.route_priority ?? '—' },
                { key: 'key', label: 'API Key ID', children: usage.api_key_id ?? '—' },
              ]}
            />
          </Card>
        ) : null}
      </Space>
    </Drawer>
  );
}

export function UsagePanelError({ title, error, onRetry }: { title: string; error: unknown; onRetry: () => void }) {
  return <ApiErrorState title={title} error={error} onRetry={onRetry} />;
}

export function UsageDataTimestamp({ summary }: { summary: UsageSummary | { generated_at: string } }) {
  return <Typography.Text type="secondary">数据截至 {formatDateTime(summary.generated_at)}</Typography.Text>;
}
