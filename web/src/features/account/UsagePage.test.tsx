import { act, fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../../test/render';
import { UsagePage } from './UsagePage';
import { getQuota, getUsageSummary, listFilteredUsage } from './api';
import type { AccountUsageSummary } from './types';

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>();
  return {
    ...actual,
    getQuota: vi.fn(),
    getUsageSummary: vi.fn(),
    listFilteredUsage: vi.fn(),
  };
});

const quotaMock = vi.mocked(getQuota);
const usageMock = vi.mocked(listFilteredUsage);
const summaryMock = vi.mocked(getUsageSummary);

const tokens = {
  input: 20,
  output: 30,
  cache_creation_input: 4,
  cache_read_input: 5,
  total: 59,
  calls_with_usage: 1,
};

const summary: AccountUsageSummary = {
  range: {
    from: '2026-12-17T00:00:00+08:00',
    to: '2026-12-18T00:00:00+08:00',
    granularity: 'day',
    timezone: 'Asia/Shanghai',
  },
  generated_at: '2026-12-17T02:00:00Z',
  totals: {
    calls: {
      total: 1,
      succeeded: 1,
      failed: 0,
      incomplete: 0,
      unknown: 0,
      pending: 0,
      missing_usage: 0,
      partial_usage: 0,
    },
    tokens,
    amounts: [
      {
        currency: 'CNY',
        charged_micros: 1_200_000,
        charged_by_usage_micros: 1_200_000,
        charged_by_reservation_micros: 0,
        reserved_outstanding_micros: 0,
        calls_charged_none: 0,
        calls_unsettled: 0,
      },
    ],
    performance: {
      ttft_p50_ms: 120,
      ttft_p95_ms: 120,
      duration_p50_ms: 850,
      duration_p95_ms: 850,
    },
    success_rate: 1,
    cache_hit_rate: 5 / 29,
  },
  series: [
    {
      bucket_start: '2026-12-17T00:00:00+08:00',
      calls: 1,
      tokens,
      amounts: [
        {
          currency: 'CNY',
          charged_micros: 1_200_000,
          charged_by_usage_micros: 1_200_000,
          charged_by_reservation_micros: 0,
          reserved_outstanding_micros: 0,
          calls_charged_none: 0,
          calls_unsettled: 0,
        },
      ],
    },
  ],
  by_model: [
    {
      logical_model: 'demo-model',
      model_display_name: 'Demo',
      calls: 1,
      tokens,
      amounts: [
        {
          currency: 'CNY',
          charged_micros: 1_200_000,
          charged_by_usage_micros: 1_200_000,
          charged_by_reservation_micros: 0,
          reserved_outstanding_micros: 0,
          calls_charged_none: 0,
          calls_unsettled: 0,
        },
      ],
      performance: {
        ttft_p50_ms: 120,
        ttft_p95_ms: 120,
        duration_p50_ms: 850,
        duration_p95_ms: 850,
      },
      cache_hit_rate: 5 / 29,
    },
  ],
};

describe('UsagePage', () => {
  beforeEach(() => {
    quotaMock.mockReset();
    usageMock.mockReset();
    summaryMock.mockReset();
    quotaMock.mockResolvedValue({
      accounts: [
        {
          currency: 'CNY',
          balance_micros: 10_000_000,
          reserved_micros: 600_000,
          available_micros: 9_400_000,
        },
        {
          currency: 'USD',
          balance_micros: 0,
          reserved_micros: 0,
          available_micros: 0,
        },
      ],
    });
    summaryMock.mockResolvedValue(summary);
    usageMock.mockResolvedValue({
      page: 1,
      page_size: 20,
      total: 1,
      items: [
        {
          id: 'usage-1',
          request_id: 'request-account-1',
          auth_method: 'api_key',
          logical_model: 'demo-model',
          status: 'succeeded',
          error_code: null,
          max_tokens: 100,
          currency: 'CNY',
          pricing: {
            currency: 'CNY',
            input_micros_per_million_tokens: 2_000_000,
            output_micros_per_million_tokens: 8_000_000,
            cache_creation_input_micros_per_million_tokens: 2_500_000,
            cache_read_input_micros_per_million_tokens: 200_000,
          },
          reserved_micros: 1_500_000,
          charged_micros: 1_200_000,
          charge_basis: 'usage',
          usage: {
            input_tokens: 20,
            output_tokens: 30,
            cache_creation_input_tokens: 4,
            cache_read_input_tokens: 5,
          },
          usage_source: 'provider',
          created_at: '2026-12-17T00:00:00Z',
          first_byte_at: '2026-12-17T00:00:01Z',
          ended_at: '2026-12-17T00:00:02Z',
          ttft_ms: 120,
          duration_ms: 850,
        },
      ],
    });
  });

  it('shows balances, summary, token timings and request details', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <MemoryRouter>
        <UsagePage />
      </MemoryRouter>,
    );

    expect((await screen.findAllByText('demo-model')).length).toBeGreaterThan(0);
    expect(screen.getByText('CNY 可用余额')).toBeInTheDocument();
    expect(screen.getByText('USD 可用余额')).toBeInTheDocument();
    expect(screen.getByText('¥9.40')).toBeInTheDocument();
    expect(screen.getAllByText('¥1.20').length).toBeGreaterThan(0);
    expect(screen.getByText(/余额 ¥10.00 · 预留中 ¥0.60/)).toBeInTheDocument();
    expect(screen.getAllByText('120 ms').length).toBeGreaterThan(0);
    expect(screen.getAllByText('850 ms').length).toBeGreaterThan(0);
    expect(screen.getByText('写 4 / 读 5')).toBeInTheDocument();
    expect(screen.getByText('已确认 Token')).toBeInTheDocument();
    expect(screen.getByRole('figure', { name: /Token 消耗趋势/ })).toBeInTheDocument();
    expect(screen.getByRole('figure', { name: /费用消耗趋势/ })).toBeInTheDocument();
    expect(summaryMock).toHaveBeenCalledOnce();
    expect(summaryMock).toHaveBeenCalledWith(
      expect.objectContaining({ granularity: 'hour', preset: 'today' }),
      expect.any(AbortSignal),
    );
    expect(usageMock).toHaveBeenCalledWith(
      { page: 1, page_size: 20 },
      expect.objectContaining({
        from: expect.any(String),
        to: expect.any(String),
      }),
      expect.any(AbortSignal),
    );

    await user.click(screen.getByRole('button', { name: '查看请求 request-account-1' }));
    expect(await screen.findByText('request-account-1')).toBeInTheDocument();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByText('计价币种')).toBeInTheDocument();
    expect(screen.getByText('按实际用量扣费')).toBeInTheDocument();
    expect(screen.getByText('调用时冻结单价（每百万 Token）')).toBeInTheDocument();
  });

  it('drills down from a model to filtered usage', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <MemoryRouter>
        <UsagePage />
      </MemoryRouter>,
    );
    const modelButton = await screen.findByRole(
      'button',
      { name: 'Demo' },
      { timeout: 5_000 },
    );
    const details = document.getElementById('usage-details');
    expect(details).not.toBeNull();
    const scrollIntoView = vi.fn();
    details!.scrollIntoView = scrollIntoView;

    await user.click(modelButton);

    expect(scrollIntoView).toHaveBeenCalledWith({
      behavior: 'smooth',
      block: 'start',
    });
    expect(usageMock).toHaveBeenLastCalledWith(
      { page: 1, page_size: 20 },
      expect.objectContaining({ logical_model: 'demo-model' }),
      expect.any(AbortSignal),
    );
  });

  it('uses an aligned rolling window for the last 24 hours', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <MemoryRouter>
        <UsagePage />
      </MemoryRouter>,
    );
    await user.click(await screen.findByRole('button', { name: '近 24 小时' }));
    const range = summaryMock.mock.lastCall?.[0];
    expect(range).toMatchObject({ granularity: 'hour', preset: '24h' });
    expect(new Date(range!.to).getTime() - new Date(range!.from).getTime()).toBe(24 * 3_600_000);
    expect(new Date(range!.to).getUTCMinutes()).toBe(0);
  });

  it('falls back to daily buckets for a 30 day range', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <MemoryRouter>
        <UsagePage />
      </MemoryRouter>,
    );
    await user.click(await screen.findByRole('button', { name: '近 30 天' }));
    expect(summaryMock.mock.lastCall?.[0]).toMatchObject({
      granularity: 'day',
      preset: '30d',
    });
  });

  it('refreshes balance, summary and details immediately', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <MemoryRouter>
        <UsagePage />
      </MemoryRouter>,
    );
    await screen.findByRole('button', { name: 'Demo' }, { timeout: 5_000 });
    quotaMock.mockClear();
    summaryMock.mockClear();
    usageMock.mockClear();
    await user.click(screen.getByRole('button', { name: '立即刷新' }));
    expect(quotaMock).toHaveBeenCalledOnce();
    expect(summaryMock).toHaveBeenCalledOnce();
    expect(usageMock).toHaveBeenCalledOnce();
  });

  it('keeps the previous charts visible when a background refresh fails', async () => {
    const user = userEvent.setup();
    summaryMock.mockResolvedValueOnce(summary).mockRejectedValueOnce(new Error('refresh failed'));
    renderWithProviders(
      <MemoryRouter>
        <UsagePage />
      </MemoryRouter>,
    );
    await screen.findByRole('figure', { name: /Token 消耗趋势/ }, { timeout: 5_000 });
    await user.click(screen.getByRole('button', { name: '立即刷新' }));
    expect(await screen.findByText('自动刷新失败，当前展示上一次成功获取的数据。')).toBeInTheDocument();
    expect(screen.getByRole('figure', { name: /Token 消耗趋势/ })).toBeInTheDocument();
    expect(screen.getByRole('figure', { name: /费用消耗趋势/ })).toBeInTheDocument();
  });

  it('keeps the last successful charts when a new time range fails to load', async () => {
    const user = userEvent.setup();
    summaryMock.mockResolvedValueOnce(summary).mockRejectedValueOnce(new Error('range failed'));
    renderWithProviders(
      <MemoryRouter>
        <UsagePage />
      </MemoryRouter>,
    );
    await screen.findByRole('figure', { name: /Token 消耗趋势/ }, { timeout: 5_000 });
    await user.click(screen.getByRole('button', { name: '近 24 小时' }));
    expect(await screen.findByText('自动刷新失败，当前展示上一次成功获取的数据。')).toBeInTheDocument();
    expect(screen.getByRole('figure', { name: /Token 消耗趋势/ })).toBeInTheDocument();
  });

  it('keeps old balances and request rows when their refresh requests fail', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <MemoryRouter>
        <UsagePage />
      </MemoryRouter>,
    );
    await screen.findByText('¥9.40', undefined, { timeout: 5_000 });
    quotaMock.mockRejectedValueOnce(new Error('quota failed'));
    usageMock.mockRejectedValueOnce(new Error('details failed'));
    await user.click(screen.getByRole('button', { name: '立即刷新' }));
    expect(await screen.findByText('余额刷新失败，当前展示上一次成功获取的余额。')).toBeInTheDocument();
    expect(await screen.findByText('调用明细刷新失败，当前展示上一次成功获取的数据。')).toBeInTheDocument();
    expect(screen.getByText('¥9.40')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '查看请求 request-account-1' })).toBeInTheDocument();
  });

  it('polls every 30 seconds and pauses while the page is hidden', async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-12-22T15:50:00.000Z'));
    try {
      renderWithProviders(
        <MemoryRouter>
          <UsagePage />
        </MemoryRouter>,
      );
      await act(async () => {
        await Promise.resolve();
      });
      summaryMock.mockClear();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(29_999);
      });
      expect(summaryMock).not.toHaveBeenCalled();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1);
      });
      expect(summaryMock).toHaveBeenCalledOnce();
      expect(usageMock).toHaveBeenCalled();

      summaryMock.mockClear();
      usageMock.mockClear();
      const visibilitySpy = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
      fireEvent(document, new Event('visibilitychange'));
      vi.setSystemTime(new Date('2026-12-22T16:05:00.000Z'));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(60_000);
      });
      expect(summaryMock).not.toHaveBeenCalled();
      expect(usageMock).not.toHaveBeenCalled();

      visibilitySpy.mockReturnValue('visible');
      fireEvent(document, new Event('visibilitychange'));
      await act(async () => {
        await Promise.resolve();
      });
      expect(summaryMock.mock.lastCall?.[0].from).toBe('2026-12-22T16:00:00.000Z');
    } finally {
      vi.useRealTimers();
      vi.restoreAllMocks();
    }
  });
});
