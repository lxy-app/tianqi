import { Button, Card, Empty, Segmented, Space, Table, Tag, Typography } from 'antd';
import type { TableProps } from 'antd';
import type { CSSProperties } from 'react';
import { useMemo, useState } from 'react';
import {
  formatDateOnly,
  formatHourOnly,
  formatTimeOnly,
  formatTokenCount,
} from '../../shared/format';
import { formatAmount } from '../../shared/money';
import type { UsageBucket, UsageGranularity } from './types';

type ChartCurrency = 'CNY' | 'USD';
type ChartKind = 'token' | 'fee';
type Interaction = 'hover' | 'focus';

export interface RealtimeUsageTrendChartsProps {
  series: UsageBucket[];
  granularity: UsageGranularity;
  generatedAt: string;
  isFetching?: boolean;
}

interface ActiveBucket {
  bucketStart: string;
  source: ChartKind;
}

const HOUR_MS = 60 * 60 * 1000;
const DAY_MS = 24 * HOUR_MS;

const TOKEN_SEGMENTS = [
  { key: 'input-cache-write', label: '输入/缓存写入', color: '#38bdf8' },
  { key: 'cache-read', label: '缓存读取', color: '#8b5cf6' },
  { key: 'output', label: '输出', color: '#f59e0b' },
] as const;

const FEE_COLOR = '#10b981';
const CURRENT_COLOR = '#10b981';

const CHART_WIDTH = 960;
const CHART_HEIGHT = 240;
const PLOT_LEFT = 64;
const PLOT_RIGHT = 20;
const PLOT_TOP = 38;
const PLOT_HEIGHT = 162;
const PLOT_WIDTH = CHART_WIDTH - PLOT_LEFT - PLOT_RIGHT;

function stepMs(granularity: UsageGranularity): number {
  return granularity === 'hour' ? HOUR_MS : DAY_MS;
}

function isCurrentUsageBucket(
  bucketStart: string,
  generatedAt: string,
  granularity: UsageGranularity,
): boolean {
  const start = new Date(bucketStart).getTime();
  const generated = new Date(generatedAt).getTime();
  if (!Number.isFinite(start) || !Number.isFinite(generated)) return false;
  return generated >= start && generated < start + stepMs(granularity);
}

function tokenSegmentValues(bucket: UsageBucket): number[] {
  const { input, cache_creation_input, cache_read_input, output } = bucket.tokens;
  return [input + cache_creation_input, cache_read_input, output];
}

function confirmedTokenTotal(bucket: UsageBucket): number {
  return tokenSegmentValues(bucket).reduce((sum, value) => sum + value, 0);
}

function chargedMicros(bucket: UsageBucket, currency: ChartCurrency): number {
  return bucket.amounts.find((amount) => amount.currency === currency)?.charged_micros ?? 0;
}

function bucketPeriodLabel(bucketStart: string, granularity: UsageGranularity): string {
  const startMs = new Date(bucketStart).getTime();
  if (!Number.isFinite(startMs)) return bucketStart;
  const endIso = new Date(startMs + stepMs(granularity)).toISOString();
  if (granularity === 'hour') {
    return `${formatDateOnly(bucketStart)} ${formatHourOnly(bucketStart)}–${formatHourOnly(endIso)}`;
  }
  return formatDateOnly(bucketStart);
}

function axisTickLabel(
  bucketStart: string,
  granularity: UsageGranularity,
  includeDate: boolean,
): string {
  if (granularity === 'day') return formatDateOnly(bucketStart);
  return includeDate
    ? `${formatDateOnly(bucketStart)} ${formatHourOnly(bucketStart)}`
    : formatHourOnly(bucketStart);
}

function bucketAriaLabel(
  bucket: UsageBucket,
  granularity: UsageGranularity,
  currency: ChartCurrency,
  current: boolean,
): string {
  const parts = [
    `时段 ${bucketPeriodLabel(bucket.bucket_start, granularity)}`,
    current ? (granularity === 'hour' ? '当前小时' : '当前时段') : null,
    `请求数 ${bucket.calls}`,
    `已确认 Token ${confirmedTokenTotal(bucket)}`,
    `实际扣费 ${formatAmount(chargedMicros(bucket, currency), currency)}`,
  ];
  return parts.filter(Boolean).join('，');
}

interface ChartTooltipProps {
  bucket: UsageBucket;
  granularity: UsageGranularity;
  generatedAt: string;
  currency: ChartCurrency;
  centerRatio: number;
}

function ChartTooltip({ bucket, granularity, generatedAt, currency, centerRatio }: ChartTooltipProps) {
  const current = isCurrentUsageBucket(bucket.bucket_start, generatedAt, granularity);
  const leftPercent = Math.min(80, Math.max(14, centerRatio * 100));
  return (
    <div
      className="realtime-usage-chart-tooltip"
      role="tooltip"
      style={{
        '--tooltip-left': `${leftPercent}%`,
      } as CSSProperties}
    >
      <div className="realtime-usage-chart-tooltip-header" style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 8, marginBottom: 6 }}>
        <Space size={6}>
          <Typography.Text type="secondary">时段</Typography.Text>
          <Typography.Text strong>{bucketPeriodLabel(bucket.bucket_start, granularity)}</Typography.Text>
        </Space>
        {current ? <Tag color="success">进行中</Tag> : null}
      </div>
      <div className="realtime-usage-chart-tooltip-row" style={{ display: 'flex', justifyContent: 'space-between', gap: 12 }}>
        <Typography.Text type="secondary">请求数</Typography.Text>
        <span>{bucket.calls.toLocaleString('zh-CN')}</span>
      </div>
      <div className="realtime-usage-chart-tooltip-row" style={{ display: 'flex', justifyContent: 'space-between', gap: 12 }}>
        <Typography.Text type="secondary">已确认 Token</Typography.Text>
        <span>{formatTokenCount(confirmedTokenTotal(bucket))}</span>
      </div>
      <div className="realtime-usage-chart-tooltip-row" style={{ display: 'flex', justifyContent: 'space-between', gap: 12 }}>
        <Typography.Text type="secondary">{`实际扣费（${currency}）`}</Typography.Text>
        <span>{formatAmount(chargedMicros(bucket, currency), currency)}</span>
      </div>
      <div className="realtime-usage-chart-tooltip-row" style={{ display: 'flex', justifyContent: 'space-between', gap: 12 }}>
        <Typography.Text type="secondary">数据截至</Typography.Text>
        <span>{formatTimeOnly(generatedAt)}</span>
      </div>
    </div>
  );
}

interface ChartFrameProps {
  kind: ChartKind;
  series: UsageBucket[];
  granularity: UsageGranularity;
  generatedAt: string;
  currency: ChartCurrency;
  activeBucketStart: string | null;
  showTooltip: boolean;
  maxValue: number;
  hasValues: boolean;
  emptyDescription: string;
  onActivate: (bucketStart: string, source: ChartKind, interaction: Interaction) => void;
  onClear: (interaction: Interaction) => void;
}

function ChartFrame({
  kind,
  series,
  granularity,
  generatedAt,
  currency,
  activeBucketStart,
  showTooltip,
  maxValue,
  hasValues,
  emptyDescription,
  onActivate,
  onClear,
}: ChartFrameProps) {
  const isToken = kind === 'token';
  const testIdPrefix = isToken ? 'token-bucket' : 'fee-bucket';
  const slot = series.length > 0 ? PLOT_WIDTH / series.length : PLOT_WIDTH;
  const barWidth = Math.max(2, Math.min(44, slot * 0.62));
  const tickEvery = Math.max(1, Math.ceil(series.length / 8));
  const activeIndex = activeBucketStart
    ? series.findIndex((bucket) => bucket.bucket_start === activeBucketStart)
    : -1;
  const activeBucket = activeIndex >= 0 ? series[activeIndex] : null;
  const includeDateInHourTicks = granularity === 'hour'
    && new Set(series.map((bucket) => formatDateOnly(bucket.bucket_start))).size > 1;

  if (!hasValues) {
    return <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} description={emptyDescription} />;
  }

  return (
    <div className={`realtime-usage-chart-plot realtime-usage-chart-plot--${kind}`} style={{ position: 'relative' }}>
      <svg
        viewBox={`0 0 ${CHART_WIDTH} ${CHART_HEIGHT}`}
        role="figure"
        aria-label={isToken ? 'Token 消耗趋势（已确认 Token 堆叠）' : `费用消耗趋势（${currency} 实际扣费）`}
        style={{ display: 'block', width: '100%', height: 'auto', overflow: 'visible' }}
      >
        {series.map((bucket, index) => {
          if (!isCurrentUsageBucket(bucket.bucket_start, generatedAt, granularity)) return null;
          return (
            <rect
              key={`current-${bucket.bucket_start}`}
              className="realtime-usage-chart-current-band"
              x={PLOT_LEFT + slot * index + 1}
              y={PLOT_TOP - 6}
              width={Math.max(0, slot - 2)}
              height={PLOT_HEIGHT + 12}
              rx={6}
              fill="var(--tq-bg-hover)"
              pointerEvents="none"
            />
          );
        })}
        {[0, 0.5, 1].map((ratio) => {
          const y = PLOT_TOP + PLOT_HEIGHT * ratio;
          const tickValue = Math.round(maxValue * (1 - ratio));
          return (
            <g key={ratio}>
              <line
                x1={PLOT_LEFT}
                x2={PLOT_LEFT + PLOT_WIDTH}
                y1={y}
                y2={y}
                stroke="var(--tq-border)"
                className="usage-chart-grid"
              />
              <text
                x={PLOT_LEFT - 8}
                y={y + 4}
                textAnchor="end"
                fontSize={11}
                fill="var(--tq-text-muted)"
                className="usage-chart-axis-label"
              >
                {isToken ? formatTokenCount(tickValue, true) : formatAmount(tickValue, currency)}
              </text>
            </g>
          );
        })}
        {activeBucket ? (
          <rect
            className="realtime-usage-chart-active-band"
            x={PLOT_LEFT + slot * activeIndex + 1}
            y={PLOT_TOP - 6}
            width={Math.max(0, slot - 2)}
            height={PLOT_HEIGHT + 12}
            rx={6}
            fill="var(--tq-bg-hover)"
            stroke="var(--tq-primary)"
            strokeWidth={1.5}
            pointerEvents="none"
          />
        ) : null}
        {series.map((bucket, index) => {
          const current = isCurrentUsageBucket(bucket.bucket_start, generatedAt, granularity);
          const isActive = activeBucketStart === bucket.bucket_start;
          const slotLeft = PLOT_LEFT + slot * index;
          const barX = slotLeft + (slot - barWidth) / 2;
          let offset = 0;
          return (
            <g
              key={bucket.bucket_start}
              data-testid={`${testIdPrefix}-${index}`}
              data-bucket-start={bucket.bucket_start}
              data-active={isActive ? 'true' : 'false'}
              data-current={current ? 'true' : 'false'}
              tabIndex={index === 0 ? 0 : -1}
              aria-label={bucketAriaLabel(bucket, granularity, currency, current)}
              className="realtime-usage-chart-bucket"
              style={{ cursor: 'pointer', outline: 'none' }}
              onMouseEnter={() => onActivate(bucket.bucket_start, kind, 'hover')}
              onMouseLeave={() => onClear('hover')}
              onFocus={() => onActivate(bucket.bucket_start, kind, 'focus')}
              onBlur={() => onClear('focus')}
              onKeyDown={(event) => {
                const offset = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0;
                const targetIndex = event.key === 'Home'
                  ? 0
                  : event.key === 'End'
                    ? series.length - 1
                    : offset === 0
                      ? -1
                      : Math.max(0, Math.min(series.length - 1, index + offset));
                if (targetIndex < 0) return;
                event.preventDefault();
                const buckets = event.currentTarget.ownerSVGElement?.querySelectorAll(
                  `[data-testid^="${testIdPrefix}-"]`,
                );
                const target = buckets?.[targetIndex];
                if (target instanceof SVGElement) target.focus();
              }}
            >
              <rect
                className="realtime-usage-chart-hit-area"
                x={slotLeft}
                y={PLOT_TOP}
                width={slot}
                height={PLOT_HEIGHT}
                fill="transparent"
              />
              {isToken
                ? tokenSegmentValues(bucket).map((value, partIndex) => {
                    const height = (value / maxValue) * PLOT_HEIGHT;
                    const y = PLOT_TOP + PLOT_HEIGHT - offset - height;
                    offset += height;
                    return (
                      <rect
                        key={TOKEN_SEGMENTS[partIndex].key}
                        className="realtime-usage-chart-bar-segment"
                        data-segment={TOKEN_SEGMENTS[partIndex].key}
                        data-value={value}
                        x={barX}
                        y={y}
                        width={barWidth}
                        height={Math.max(0, height)}
                        fill={TOKEN_SEGMENTS[partIndex].color}
                        rx={2}
                        pointerEvents="none"
                      />
                    );
                  })
                : (() => {
                    const value = chargedMicros(bucket, currency);
                    const height = (value / maxValue) * PLOT_HEIGHT;
                    return (
                      <rect
                        className="realtime-usage-chart-bar-segment realtime-usage-chart-fee-bar"
                        data-segment="charged"
                        data-currency={currency}
                        data-value={value}
                        x={barX}
                        y={PLOT_TOP + PLOT_HEIGHT - height}
                        width={barWidth}
                        height={Math.max(0, height)}
                        fill={FEE_COLOR}
                        rx={3}
                        pointerEvents="none"
                      />
                    );
                  })()}
              {index % tickEvery === 0 || index === series.length - 1 ? (
                <text
                  x={slotLeft + slot / 2}
                  y={PLOT_TOP + PLOT_HEIGHT + 24}
                  textAnchor="middle"
                  fontSize={11}
                  fill="var(--tq-text-muted)"
                  className="usage-chart-axis-label"
                  pointerEvents="none"
                >
                  {axisTickLabel(bucket.bucket_start, granularity, includeDateInHourTicks)}
                </text>
              ) : null}
              {isToken && current ? (
                <g
                  className="realtime-usage-chart-current-badge"
                  transform={`translate(${Math.min(PLOT_LEFT + PLOT_WIDTH - 36, Math.max(PLOT_LEFT + 36, slotLeft + slot / 2))}, 16)`}
                  pointerEvents="none"
                >
                  <rect x={-32} y={-12} width={64} height={22} rx={11} fill="var(--tq-bg-container)" stroke="var(--tq-primary)" />
                  <circle cx={-21} cy={-1} r={3.5} fill={CURRENT_COLOR} />
                  <text x={-14} y={3} fontSize={11} fill="var(--tq-text-strong)">
                    更新中
                  </text>
                </g>
              ) : null}
            </g>
          );
        })}
      </svg>
      {activeBucket && showTooltip ? (
        <ChartTooltip
          bucket={activeBucket}
          granularity={granularity}
          generatedAt={generatedAt}
          currency={currency}
          centerRatio={(PLOT_LEFT + slot * activeIndex + slot / 2) / CHART_WIDTH}
        />
      ) : null}
    </div>
  );
}

export function RealtimeUsageTrendCharts({
  series,
  granularity,
  generatedAt,
  isFetching = false,
}: RealtimeUsageTrendChartsProps) {
  const [currency, setCurrency] = useState<ChartCurrency>('CNY');
  const [hovered, setHovered] = useState<ActiveBucket | null>(null);
  const [focused, setFocused] = useState<ActiveBucket | null>(null);
  const [showTable, setShowTable] = useState(false);

  const tokenTotals = useMemo(() => series.map(confirmedTokenTotal), [series]);
  const feeTotals = useMemo(
    () => series.map((bucket) => chargedMicros(bucket, currency)),
    [currency, series],
  );
  const tokenMax = Math.max(1, ...tokenTotals);
  const feeMax = Math.max(1, ...feeTotals);
  const hasTokens = series.length > 0 && tokenTotals.some((value) => value > 0);
  const hasFees = series.length > 0 && feeTotals.some((value) => value !== 0);
  const hasCurrentBucket = series.some((bucket) =>
    isCurrentUsageBucket(bucket.bucket_start, generatedAt, granularity),
  );

  const active = focused ?? hovered;
  const handleActivate = (bucketStart: string, source: ChartKind, interaction: Interaction) => {
    if (interaction === 'focus') setFocused({ bucketStart, source });
    else setHovered({ bucketStart, source });
  };
  const handleClear = (interaction: Interaction) => {
    if (interaction === 'focus') setFocused(null);
    else setHovered(null);
  };

  const tableColumns: TableProps<UsageBucket>['columns'] = [
    {
      title: '时段',
      key: 'period',
      render: (_: unknown, bucket: UsageBucket) => bucketPeriodLabel(bucket.bucket_start, granularity),
    },
    {
      title: '请求数',
      dataIndex: 'calls',
      key: 'calls',
      align: 'right',
      render: (value: number) => value.toLocaleString('zh-CN'),
    },
    {
      title: '输入/缓存写入',
      key: 'input-cache-write',
      align: 'right',
      render: (_: unknown, bucket: UsageBucket) =>
        formatTokenCount(bucket.tokens.input + bucket.tokens.cache_creation_input),
    },
    {
      title: '缓存读取',
      key: 'cache-read',
      align: 'right',
      render: (_: unknown, bucket: UsageBucket) => formatTokenCount(bucket.tokens.cache_read_input),
    },
    {
      title: '输出',
      key: 'output',
      align: 'right',
      render: (_: unknown, bucket: UsageBucket) => formatTokenCount(bucket.tokens.output),
    },
    {
      title: '已确认 Token',
      key: 'tokens-total',
      align: 'right',
      render: (_: unknown, bucket: UsageBucket) => formatTokenCount(confirmedTokenTotal(bucket)),
    },
    {
      title: '实际扣费（CNY）',
      key: 'charged-cny',
      align: 'right',
      render: (_: unknown, bucket: UsageBucket) =>
        formatAmount(chargedMicros(bucket, 'CNY'), 'CNY'),
    },
    {
      title: '实际扣费（USD）',
      key: 'charged-usd',
      align: 'right',
      render: (_: unknown, bucket: UsageBucket) =>
        formatAmount(chargedMicros(bucket, 'USD'), 'USD'),
    },
  ];

  return (
    <div
      className="realtime-usage-chart"
      aria-busy={isFetching || undefined}
      data-fetching={isFetching ? 'true' : 'false'}
      style={{ display: 'flex', flexDirection: 'column', gap: 16 }}
    >
      <Card
        className="realtime-usage-chart-card realtime-usage-chart-token-card"
        title="Token 消耗趋势"
        extra={isFetching ? <Tag color="processing">同步中</Tag> : undefined}
      >
        <div className="realtime-usage-chart-toolbar" style={{ display: 'flex', flexWrap: 'wrap', justifyContent: 'space-between', alignItems: 'center', gap: 8, marginBottom: 8 }}>
          <Space size="small" wrap>
            <Tag color="purple">已确认用量</Tag>
            <Typography.Text type="secondary">
              {granularity === 'hour' ? '每小时堆叠构成，悬停查看明细' : '每天堆叠构成，悬停查看明细'}
            </Typography.Text>
          </Space>
          <div className="usage-chart-legend realtime-usage-chart-legend" style={{ display: 'flex', flexWrap: 'wrap', gap: 14, fontSize: 12, color: 'var(--tq-text-muted)', margin: 0 }}>
            {TOKEN_SEGMENTS.map((segment) => (
              <span key={segment.key} className="realtime-usage-chart-legend-item">
                <i style={{ display: 'inline-block', width: 10, height: 10, marginRight: 4, borderRadius: 2, backgroundColor: segment.color }} />
                {segment.label}
              </span>
            ))}
            {hasCurrentBucket ? (
              <span className="realtime-usage-chart-legend-item">
                <i style={{ display: 'inline-block', width: 8, height: 8, marginRight: 4, borderRadius: '50%', backgroundColor: CURRENT_COLOR }} />
                {granularity === 'hour' ? '当前小时' : '当前时段'}
              </span>
            ) : null}
          </div>
        </div>
        <ChartFrame
          kind="token"
          series={series}
          granularity={granularity}
          generatedAt={generatedAt}
          currency={currency}
          activeBucketStart={active?.bucketStart ?? null}
          showTooltip={active?.source === 'token'}
          maxValue={tokenMax}
          hasValues={hasTokens}
          emptyDescription="所选范围内暂无 Token 消耗"
          onActivate={handleActivate}
          onClear={handleClear}
        />
      </Card>

      <Card
        className="realtime-usage-chart-card realtime-usage-chart-fee-card"
        title="费用消耗趋势"
        extra={
          <Space size="small">
            <Segmented
              aria-label="费用币种"
              size="small"
              value={currency}
              options={[
                { value: 'CNY', label: 'CNY' },
                { value: 'USD', label: 'USD' },
              ]}
              onChange={(value) => setCurrency(value as ChartCurrency)}
            />
            <Typography.Text type="secondary" className="realtime-usage-chart-no-fx">
              不换汇
            </Typography.Text>
          </Space>
        }
      >
        <div className="realtime-usage-chart-toolbar" style={{ marginBottom: 8 }}>
          <Typography.Text type="secondary">仅统计已结算扣费，不包含仍在预留中的金额</Typography.Text>
        </div>
        <ChartFrame
          kind="fee"
          series={series}
          granularity={granularity}
          generatedAt={generatedAt}
          currency={currency}
          activeBucketStart={active?.bucketStart ?? null}
          showTooltip={active?.source === 'fee'}
          maxValue={feeMax}
          hasValues={hasFees}
          emptyDescription="所选范围内暂无实际扣费"
          onActivate={handleActivate}
          onClear={handleClear}
        />
      </Card>

      <div className="realtime-usage-chart-table">
        <Button
          type="link"
          size="small"
          aria-expanded={showTable}
          onClick={() => setShowTable((visible) => !visible)}
        >
          {showTable ? '收起数据表' : '查看数据表'}
        </Button>
        {showTable ? (
          <Table<UsageBucket>
            rowKey="bucket_start"
            size="small"
            columns={tableColumns}
            dataSource={series}
            pagination={false}
            scroll={{ x: 960 }}
          />
        ) : null}
      </div>
    </div>
  );
}
