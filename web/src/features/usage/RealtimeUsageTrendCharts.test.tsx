import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { formatTokenCount } from '../../shared/format';
import { formatAmount } from '../../shared/money';
import { renderWithProviders } from '../../test/render';
import { RealtimeUsageTrendCharts } from './RealtimeUsageTrendCharts';
import type { UsageBucket } from './types';

interface BucketSpec {
  bucket_start: string;
  calls?: number;
  input?: number;
  cache_creation_input?: number;
  cache_read_input?: number;
  output?: number;
  cnyCharged?: number;
  cnyChargedByUsage?: number;
  cnyChargedByReservation?: number;
  cnyReservedOutstanding?: number;
  usdCharged?: number;
  usdReservedOutstanding?: number;
}

function makeBucket(spec: BucketSpec): UsageBucket {
  const input = spec.input ?? 100;
  const cacheCreation = spec.cache_creation_input ?? 0;
  const cacheRead = spec.cache_read_input ?? 50;
  const output = spec.output ?? 30;
  const calls = spec.calls ?? 12;
  return {
    bucket_start: spec.bucket_start,
    calls,
    tokens: {
      input,
      cache_creation_input: cacheCreation,
      cache_read_input: cacheRead,
      output,
      total: input + cacheCreation + cacheRead + output,
      calls_with_usage: calls,
    },
    amounts: [
      {
        currency: 'CNY',
        charged_micros: spec.cnyCharged ?? 1_000_000,
        charged_by_usage_micros: spec.cnyChargedByUsage ?? spec.cnyCharged ?? 1_000_000,
        charged_by_reservation_micros: spec.cnyChargedByReservation ?? 0,
        reserved_outstanding_micros: spec.cnyReservedOutstanding ?? 0,
        calls_charged_none: 0,
        calls_unsettled: 0,
      },
      {
        currency: 'USD',
        charged_micros: spec.usdCharged ?? 200_000,
        charged_by_usage_micros: spec.usdCharged ?? 200_000,
        charged_by_reservation_micros: 0,
        reserved_outstanding_micros: spec.usdReservedOutstanding ?? 0,
        calls_charged_none: 0,
        calls_unsettled: 0,
      },
    ],
  };
}

const T0 = '2026-12-23T00:00:00+08:00';
const T1 = '2026-12-23T01:00:00+08:00';
const T2 = '2026-12-23T02:00:00+08:00';
const T3 = '2026-12-23T03:00:00+08:00';
const GENERATED_AT = '2026-12-23T02:20:25+08:00';

function hourlySeries(): UsageBucket[] {
  return [
    makeBucket({ bucket_start: T0, calls: 20, cnyCharged: 1_200_000, usdCharged: 170_000 }),
    makeBucket({ bucket_start: T1, calls: 42, cnyCharged: 3_200_000, usdCharged: 450_000 }),
    makeBucket({ bucket_start: T2, calls: 55, cnyCharged: 5_600_000, usdCharged: 800_000 }),
    makeBucket({ bucket_start: T3, calls: 8, cnyCharged: 640_000, usdCharged: 90_000 }),
  ];
}

function renderCharts(overrides: Partial<Parameters<typeof RealtimeUsageTrendCharts>[0]> = {}) {
  return renderWithProviders(
    <RealtimeUsageTrendCharts
      series={hourlySeries()}
      granularity="hour"
      generatedAt={GENERATED_AT}
      {...overrides}
    />,
  );
}

function segmentValues(container: HTMLElement, selector: string): number[] {
  return Array.from(container.querySelectorAll(selector)).map((node) =>
    Number(node.getAttribute('data-value')),
  );
}

describe('RealtimeUsageTrendCharts', () => {
  it('renders stacked token and single fee SVG charts with accessible bucket hit areas and hour axis', () => {
    renderCharts();

    expect(screen.getByText('Token 消耗趋势')).toBeInTheDocument();
    expect(screen.getByText('费用消耗趋势')).toBeInTheDocument();

    const tokenSvg = screen.getByRole('figure', { name: /Token 消耗趋势/ });
    const feeSvg = screen.getByRole('figure', { name: /费用消耗趋势/ });
    expect(tokenSvg.tagName.toLowerCase()).toBe('svg');
    expect(feeSvg.tagName.toLowerCase()).toBe('svg');

    for (let index = 0; index < 4; index += 1) {
      const tokenBucket = screen.getByTestId(`token-bucket-${index}`);
      const feeBucket = screen.getByTestId(`fee-bucket-${index}`);
      expect(tokenBucket).toHaveAttribute('tabindex', index === 0 ? '0' : '-1');
      expect(feeBucket).toHaveAttribute('tabindex', index === 0 ? '0' : '-1');
      expect(tokenBucket.getAttribute('aria-label')).toBeTruthy();
      expect(feeBucket.getAttribute('aria-label')).toBeTruthy();
      expect(tokenBucket).toHaveAttribute('data-active', 'false');
      expect(feeBucket).toHaveAttribute('data-active', 'false');
    }

    expect(within(tokenSvg).getByText('00:00')).toBeInTheDocument();
    expect(within(tokenSvg).getByText('03:00')).toBeInTheDocument();
    expect(within(feeSvg).getByText('00:00')).toBeInTheDocument();
    expect(within(feeSvg).getByText('03:00')).toBeInTheDocument();

    expect(screen.getByText('输入/缓存写入')).toBeInTheDocument();
    expect(screen.getByText('缓存读取')).toBeInTheDocument();
    expect(screen.getByText('输出')).toBeInTheDocument();
  });

  it('formats day-granularity axis labels as MM-DD and uses day-length step for the current bucket', () => {
    const series = [
      makeBucket({ bucket_start: '2026-12-21T00:00:00+08:00' }),
      makeBucket({ bucket_start: '2026-12-22T00:00:00+08:00' }),
      makeBucket({ bucket_start: '2026-12-23T00:00:00+08:00' }),
    ];
    const { rerender } = renderCharts({
      series,
      granularity: 'day',
      generatedAt: '2026-12-23T09:15:00+08:00',
    });

    const tokenSvg = screen.getByRole('figure', { name: /Token 消耗趋势/ });
    expect(within(tokenSvg).getByText('12-21')).toBeInTheDocument();
    expect(within(tokenSvg).getByText('12-22')).toBeInTheDocument();
    expect(within(tokenSvg).getByText('12-23')).toBeInTheDocument();

    expect(screen.getByTestId('token-bucket-2')).toHaveAttribute('data-current', 'true');
    expect(screen.getByTestId('fee-bucket-2')).toHaveAttribute('data-current', 'true');
    expect(screen.getByTestId('token-bucket-1')).toHaveAttribute('data-current', 'false');

    rerender(
      <RealtimeUsageTrendCharts
        series={series}
        granularity="day"
        generatedAt="2026-12-24T00:00:00+08:00"
      />,
    );
    for (let index = 0; index < series.length; index += 1) {
      expect(screen.getByTestId(`token-bucket-${index}`)).toHaveAttribute('data-current', 'false');
    }
    expect(screen.queryByText('更新中')).not.toBeInTheDocument();
  });

  it('includes dates in hour ticks when a rolling range crosses midnight', () => {
    renderCharts({
      series: [
        makeBucket({ bucket_start: '2026-12-22T23:00:00+08:00' }),
        makeBucket({ bucket_start: '2026-12-23T00:00:00+08:00' }),
      ],
    });
    const tokenSvg = screen.getByRole('figure', { name: /Token 消耗趋势/ });
    expect(within(tokenSvg).getByText('12-22 23:00')).toBeInTheDocument();
    expect(within(tokenSvg).getByText('12-23 00:00')).toBeInTheDocument();
  });

  it('marks current hour using [bucket_start, bucket_start + step) boundaries', () => {
    const { rerender } = renderCharts({ generatedAt: T2 });

    expect(screen.getByTestId('token-bucket-2')).toHaveAttribute('data-current', 'true');
    expect(screen.getByTestId('fee-bucket-2')).toHaveAttribute('data-current', 'true');
    expect(screen.getByTestId('token-bucket-2').getAttribute('aria-label')).toContain('当前小时');
    expect(screen.getByText('当前小时')).toBeInTheDocument();
    expect(screen.getByText('更新中')).toBeInTheDocument();

    rerender(
      <RealtimeUsageTrendCharts series={hourlySeries()} granularity="hour" generatedAt={T3} />,
    );
    expect(screen.getByTestId('token-bucket-2')).toHaveAttribute('data-current', 'false');
    expect(screen.getByTestId('token-bucket-3')).toHaveAttribute('data-current', 'true');

    rerender(
      <RealtimeUsageTrendCharts
        series={hourlySeries()}
        granularity="hour"
        generatedAt="2026-12-23T05:30:00+08:00"
      />,
    );
    expect(screen.queryByText('更新中')).not.toBeInTheDocument();
  });

  it('links hover and focus across both charts by bucket_start and shows complete tooltip', () => {
    renderCharts();
    const token1 = screen.getByTestId('token-bucket-1');
    const fee1 = screen.getByTestId('fee-bucket-1');
    const token2 = screen.getByTestId('token-bucket-2');
    const fee2 = screen.getByTestId('fee-bucket-2');

    fireEvent.mouseEnter(token1);
    expect(token1).toHaveAttribute('data-active', 'true');
    expect(fee1).toHaveAttribute('data-active', 'true');
    expect(token2).toHaveAttribute('data-active', 'false');
    expect(fee2).toHaveAttribute('data-active', 'false');

    const tooltip = screen.getByRole('tooltip');
    expect(within(tooltip).getByText('时段')).toBeInTheDocument();
    expect(within(tooltip).getByText('12-23 01:00–02:00')).toBeInTheDocument();
    expect(within(tooltip).getByText('请求数')).toBeInTheDocument();
    expect(within(tooltip).getByText('42')).toBeInTheDocument();
    expect(within(tooltip).getByText('已确认 Token')).toBeInTheDocument();
    expect(within(tooltip).getByText(formatTokenCount(100 + 50 + 30))).toBeInTheDocument();
    expect(within(tooltip).getByText('实际扣费（CNY）')).toBeInTheDocument();
    expect(within(tooltip).getByText(formatAmount(3_200_000, 'CNY'))).toBeInTheDocument();
    expect(within(tooltip).getByText('数据截至')).toBeInTheDocument();
    expect(within(tooltip).getByText('02:20:25')).toBeInTheDocument();

    fireEvent.mouseLeave(token1);
    expect(token1).toHaveAttribute('data-active', 'false');
    expect(fee1).toHaveAttribute('data-active', 'false');
    expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();

    fireEvent.mouseEnter(fee2);
    expect(token2).toHaveAttribute('data-active', 'true');
    expect(fee2).toHaveAttribute('data-active', 'true');
    fireEvent.mouseLeave(fee2);

    fireEvent.focus(token2);
    expect(token1).toHaveAttribute('data-active', 'false');
    expect(token2).toHaveAttribute('data-active', 'true');
    expect(fee2).toHaveAttribute('data-active', 'true');
    expect(screen.getByRole('tooltip')).toBeInTheDocument();

    fireEvent.blur(token2);
    expect(token2).toHaveAttribute('data-active', 'false');
    expect(fee2).toHaveAttribute('data-active', 'false');

    fireEvent.focus(fee1);
    expect(token1).toHaveAttribute('data-active', 'true');
    expect(fee1).toHaveAttribute('data-active', 'true');
    fireEvent.blur(fee1);
    expect(token1).toHaveAttribute('data-active', 'false');
  });

  it('supports arrow-key navigation and keeps keyboard focus visible during pointer use', () => {
    renderCharts();
    const token0 = screen.getByTestId('token-bucket-0');
    const token1 = screen.getByTestId('token-bucket-1');
    const token2 = screen.getByTestId('token-bucket-2');

    fireEvent.focus(token0);
    fireEvent.keyDown(token0, { key: 'ArrowRight' });
    expect(token1).toHaveFocus();
    expect(token1).toHaveAttribute('data-active', 'true');
    expect(screen.getByTestId('fee-bucket-1')).toHaveAttribute('data-active', 'true');

    fireEvent.mouseEnter(token2);
    fireEvent.mouseLeave(token2);
    expect(token1).toHaveAttribute('data-active', 'true');
    expect(screen.getByRole('tooltip')).toBeInTheDocument();

    fireEvent.mouseEnter(token2);
    fireEvent.blur(token1);
    expect(token2).toHaveAttribute('data-active', 'true');
    expect(screen.getByTestId('fee-bucket-2')).toHaveAttribute('data-active', 'true');
  });

  it('switches fee bars between CNY and USD charged_micros without currency conversion', async () => {
    const user = userEvent.setup();
    renderCharts();

    const initialFeeBars = segmentValues(document.body, '[data-segment="charged"]');
    expect(initialFeeBars).toEqual([1_200_000, 3_200_000, 5_600_000, 640_000]);
    const tokenHeightsBefore = Array.from(
      document.querySelectorAll('[data-segment="input-cache-write"]'),
    ).map((node) => node.getAttribute('height'));

    await user.click(screen.getByText('USD'));

    const usdFeeBars = Array.from(document.querySelectorAll('[data-segment="charged"]'));
    expect(usdFeeBars.map((node) => node.getAttribute('data-value'))).toEqual([
      '170000',
      '450000',
      '800000',
      '90000',
    ]);
    expect(usdFeeBars[1].getAttribute('data-currency')).toBe('USD');
    const tokenHeightsAfter = Array.from(
      document.querySelectorAll('[data-segment="input-cache-write"]'),
    ).map((node) => node.getAttribute('height'));
    expect(tokenHeightsAfter).toEqual(tokenHeightsBefore);

    fireEvent.mouseEnter(screen.getByTestId('fee-bucket-1'));
    const tooltip = screen.getByRole('tooltip');
    expect(within(tooltip).getByText('实际扣费（USD）')).toBeInTheDocument();
    expect(within(tooltip).getByText(formatAmount(450_000, 'USD'))).toBeInTheDocument();
  });

  it('uses charged_micros including reservation-basis settled charges and never reserved_outstanding_micros', () => {
    const series = [
      makeBucket({
        bucket_start: T0,
        cnyCharged: 12_500_000,
        cnyChargedByUsage: 10_000_000,
        cnyChargedByReservation: 2_500_000,
        cnyReservedOutstanding: 88_000_000,
        usdCharged: 3_200_000,
        usdReservedOutstanding: 50_000_000,
      }),
      makeBucket({
        bucket_start: T1,
        cnyCharged: 0,
        cnyChargedByUsage: 0,
        cnyChargedByReservation: 0,
        cnyReservedOutstanding: 66_000_000,
      }),
    ];
    const { rerender } = renderCharts({ series, generatedAt: GENERATED_AT });

    const firstFeeBar = screen
      .getByTestId('fee-bucket-0')
      .querySelector('[data-segment="charged"]');
    const secondFeeBar = screen
      .getByTestId('fee-bucket-1')
      .querySelector('[data-segment="charged"]');
    expect(firstFeeBar).toHaveAttribute('data-value', '12500000');
    expect(secondFeeBar).toHaveAttribute('data-value', '0');

    fireEvent.mouseEnter(screen.getByTestId('fee-bucket-0'));
    const tooltip = screen.getByRole('tooltip');
    expect(within(tooltip).getByText(formatAmount(12_500_000, 'CNY'))).toBeInTheDocument();
    expect(
      within(tooltip).queryByText(formatAmount(88_000_000, 'CNY')),
    ).not.toBeInTheDocument();

    // Even when outstanding reservations exist, buckets without settled charges do not produce fee bars.
    rerender(
      <RealtimeUsageTrendCharts
        series={[
          makeBucket({
            bucket_start: T0,
            cnyCharged: 0,
            cnyReservedOutstanding: 99_000_000,
          }),
        ]}
        granularity="hour"
        generatedAt={GENERATED_AT}
      />,
    );
    expect(screen.getByText('所选范围内暂无实际扣费')).toBeInTheDocument();
    expect(screen.queryByRole('figure', { name: /费用消耗趋势/ })).not.toBeInTheDocument();
  });

  it('counts cache_creation_input together with input and keeps full confirmed token total', () => {
    const series = [
      makeBucket({
        bucket_start: T0,
        input: 1_000,
        cache_creation_input: 2_500,
        cache_read_input: 4_000,
        output: 500,
      }),
      makeBucket({
        bucket_start: T1,
        input: 0,
        cache_creation_input: 3_000,
        cache_read_input: 0,
        output: 0,
      }),
    ];
    renderCharts({ series });

    expect(screen.getByRole('figure', { name: /Token 消耗趋势/ })).toBeInTheDocument();
    const bucket0 = screen.getByTestId('token-bucket-0');
    const inputWrite = bucket0.querySelector('[data-segment="input-cache-write"]');
    const cacheRead = bucket0.querySelector('[data-segment="cache-read"]');
    const output = bucket0.querySelector('[data-segment="output"]');
    expect(inputWrite).toHaveAttribute('data-value', '3500');
    expect(cacheRead).toHaveAttribute('data-value', '4000');
    expect(output).toHaveAttribute('data-value', '500');

    const segmentTotal = [inputWrite, cacheRead, output].reduce(
      (sum, node) => sum + Number(node?.getAttribute('data-value')),
      0,
    );
    expect(segmentTotal).toBe(8_000);
    expect(bucket0.getAttribute('aria-label')).toContain('已确认 Token 8000');

    // A bucket whose tokens come only from cache_creation_input is non-empty and drawn.
    const cacheOnlyBar = screen
      .getByTestId('token-bucket-1')
      .querySelector('[data-segment="input-cache-write"]');
    expect(cacheOnlyBar).toHaveAttribute('data-value', '3000');
    expect(Number(cacheOnlyBar?.getAttribute('height'))).toBeGreaterThan(0);

    fireEvent.mouseEnter(bucket0);
    const tooltip = screen.getByRole('tooltip');
    expect(within(tooltip).getByText('8,000')).toBeInTheDocument();
  });

  it('renders independent empty states for token and fee charts and for empty series', async () => {
    const user = userEvent.setup();
    const { unmount } = renderWithProviders(
      <RealtimeUsageTrendCharts
        series={[]}
        granularity="hour"
        generatedAt={GENERATED_AT}
      />,
    );

    expect(screen.getByText('所选范围内暂无 Token 消耗')).toBeInTheDocument();
    expect(screen.getByText('所选范围内暂无实际扣费')).toBeInTheDocument();
    expect(screen.queryByRole('figure', { name: /Token 消耗趋势/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('figure', { name: /费用消耗趋势/ })).not.toBeInTheDocument();
    unmount();

    renderWithProviders(
      <RealtimeUsageTrendCharts
        series={[
          makeBucket({
            bucket_start: T0,
            input: 500,
            cnyCharged: 0,
            usdCharged: 2_000_000,
          }),
        ]}
        granularity="hour"
        generatedAt={GENERATED_AT}
        isFetching
      />,
    );

    expect(screen.getByRole('figure', { name: /Token 消耗趋势/ })).toBeInTheDocument();
    expect(screen.getByText('所选范围内暂无实际扣费')).toBeInTheDocument();
    expect(document.querySelector('.realtime-usage-chart')).toHaveAttribute('aria-busy', 'true');

    await user.click(screen.getByText('USD'));
    expect(screen.getByRole('figure', { name: /费用消耗趋势/ })).toBeInTheDocument();
    expect(screen.queryByText('所选范围内暂无实际扣费')).not.toBeInTheDocument();
    expect(screen.getByRole('figure', { name: /Token 消耗趋势/ })).toBeInTheDocument();
  });

  it('provides one expandable accessible data table', async () => {
    const user = userEvent.setup();
    renderCharts();

    expect(screen.queryByRole('table')).not.toBeInTheDocument();
    const toggle = screen.getByRole('button', { name: '查看数据表' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');

    await user.click(toggle);
    expect(screen.getByRole('button', { name: '收起数据表' })).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByRole('table')).toBeInTheDocument();
    expect(screen.getAllByRole('columnheader')).toHaveLength(8);

    await user.click(screen.getByRole('button', { name: '收起数据表' }));
    expect(screen.queryByRole('table')).not.toBeInTheDocument();
  });
});
