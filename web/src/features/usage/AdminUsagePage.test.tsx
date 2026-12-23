import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../../test/render';
import { AdminUsagePage } from './AdminUsagePage';
import { getAdminUsageBreakdown, getAdminUsageSummary } from './api';
import type { UsageBreakdownResponse, UsageSummary } from './types';

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>();
  return { ...actual, getAdminUsageSummary: vi.fn(), getAdminUsageBreakdown: vi.fn() };
});

const summaryMock = vi.mocked(getAdminUsageSummary);
const breakdownMock = vi.mocked(getAdminUsageBreakdown);

const tokens = {
  input: 800,
  output: 200,
  cache_creation_input: 0,
  cache_read_input: 100,
  total: 1100,
  calls_with_usage: 10,
};

const amounts = [
  {
    currency: 'CNY' as const,
    charged_micros: 12_000_000,
    charged_by_usage_micros: 10_000_000,
    charged_by_reservation_micros: 2_000_000,
    reserved_outstanding_micros: 300_000,
    calls_charged_none: 0,
    calls_unsettled: 1,
  },
];

const summary: UsageSummary = {
  range: {
    from: '2026-12-01T00:00:00+08:00',
    to: '2026-12-08T00:00:00+08:00',
    granularity: 'day',
    timezone: 'Asia/Shanghai',
  },
  generated_at: '2026-12-08T02:00:00Z',
  totals: {
    calls: {
      total: 10,
      succeeded: 9,
      failed: 1,
      incomplete: 0,
      unknown: 1,
      pending: 0,
      missing_usage: 1,
      partial_usage: 0,
    },
    tokens,
    amounts,
    performance: { ttft_p50_ms: 100, ttft_p95_ms: 200, duration_p50_ms: 500, duration_p95_ms: 800 },
    success_rate: 0.9,
    cache_hit_rate: 0.1,
  },
  series: [
    { bucket_start: '2026-12-07T00:00:00+08:00', calls: 10, tokens, amounts },
  ],
};

function breakdown(dimension: string): UsageBreakdownResponse {
  return {
    dimension,
    page: 1,
    page_size: 20,
    total: 1,
    items:
      dimension === 'user'
        ? [
            {
              user_id: 'user-1',
              display_name: '张三',
              email: 'zhangsan@example.com',
              status: 'active',
              calls: summary.totals.calls,
              tokens,
              amounts,
              success_rate: 0.9,
            },
          ]
        : [
            {
              logical_model_id: 'model-1',
              logical_model: 'chat-default',
              model_name: 'chat-default',
              model_display_name: '默认对话',
              calls: 10,
              tokens,
              amounts,
              performance: summary.totals.performance,
              cache_hit_rate: 0.1,
            },
          ],
  };
}

function LocationSearch() {
  const location = useLocation();
  return <span data-testid="location-search">{location.search}</span>;
}

describe('AdminUsagePage', () => {
  beforeEach(() => {
    summaryMock.mockReset();
    breakdownMock.mockReset();
    summaryMock.mockResolvedValue(summary);
    breakdownMock.mockImplementation(async (_range, dimension) => breakdown(dimension));
  });

  it('renders the user dimension and outstanding reservations', async () => {
    renderWithProviders(
      <MemoryRouter>
        <AdminUsagePage />
      </MemoryRouter>,
    );

    const userLink = await screen.findByRole('link', { name: '张三' });
    expect(userLink).toHaveAttribute('href', '/admin/users/user-1');
    expect(screen.getByRole('tabpanel')).toContainElement(userLink);
    expect(screen.queryByText('默认对话')).not.toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /按用户/ })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tab', { name: /按模型/ })).toHaveAttribute('aria-selected', 'false');
    expect(screen.getByText('全局汇总')).toBeInTheDocument();
    expect(screen.getByText('存在占用中的预留金额')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: /全局用量趋势/ })).toBeInTheDocument();
    expect(summaryMock).toHaveBeenCalledWith(
      expect.objectContaining({ granularity: 'day' }),
      { user_id: undefined, logical_model_id: undefined },
      expect.any(AbortSignal),
    );
    expect(breakdownMock).toHaveBeenCalledWith(
      expect.any(Object),
      'user',
      expect.objectContaining({ page: 1, pageSize: 20 }),
      expect.any(AbortSignal),
    );
    expect(breakdownMock).toHaveBeenCalledWith(
      expect.any(Object),
      'model',
      expect.objectContaining({ page: 1, pageSize: 20 }),
      expect.any(AbortSignal),
    );
  });

  it('deep-links the model dimension and preserves tab changes in the URL', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <MemoryRouter initialEntries={['/admin/usage?dimension=model']}>
        <AdminUsagePage />
        <LocationSearch />
      </MemoryRouter>,
    );

    expect(await screen.findByText('默认对话')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: '张三' })).not.toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /按模型/ })).toHaveAttribute('aria-selected', 'true');

    await user.click(screen.getByRole('tab', { name: /按用户/ }));
    expect(await screen.findByRole('link', { name: '张三' })).toBeInTheDocument();
    expect(screen.getByTestId('location-search').textContent).toBe('');

    await user.click(screen.getByRole('tab', { name: /按模型/ }));
    expect(await screen.findByText('默认对话')).toBeInTheDocument();
    expect(screen.getByTestId('location-search').textContent).toBe('?dimension=model');
  });

  it('requests the next breakdown page and returns focus to the results', async () => {
    const user = userEvent.setup();
    breakdownMock.mockImplementation(async (_range, dimension) => ({
      ...breakdown(dimension),
      total: 21,
    }));
    renderWithProviders(
      <MemoryRouter>
        <AdminUsagePage />
      </MemoryRouter>,
    );

    expect(await screen.findByRole('link', { name: '张三' })).toBeInTheDocument();
    const results = screen.getByRole('region', { name: '用量榜单' });
    const scrollIntoView = vi.fn();
    results.scrollIntoView = scrollIntoView;
    await user.click(screen.getByRole('button', { name: 'Page 2' }));

    expect(results).toHaveFocus();
    expect(scrollIntoView).toHaveBeenCalledWith({ block: 'start' });
    await vi.waitFor(() =>
      expect(breakdownMock).toHaveBeenCalledWith(
        expect.any(Object),
        'user',
        expect.objectContaining({ page: 2, pageSize: 20 }),
        expect.any(AbortSignal),
      ),
    );
  });
});
