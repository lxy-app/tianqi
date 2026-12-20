import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../../test/render';
import { UsagePage } from './UsagePage';
import { getQuota, listUsage } from './api';

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>();
  return { ...actual, getQuota: vi.fn(), listUsage: vi.fn() };
});

const quotaMock = vi.mocked(getQuota);
const usageMock = vi.mocked(listUsage);

describe('UsagePage', () => {
  beforeEach(() => {
    quotaMock.mockReset();
    usageMock.mockReset();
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
          usage_source: 'upstream',
          created_at: '2026-12-17T00:00:00Z',
          first_byte_at: '2026-12-17T00:00:01Z',
          ended_at: '2026-12-17T00:00:02Z',
          ttft_ms: 120,
          duration_ms: 850,
        },
      ],
    });
  });

  it('shows quota, token timings, and a viewable request ID', async () => {
    const user = userEvent.setup();
    renderWithProviders(<UsagePage />);

    expect(await screen.findByText('demo-model')).toBeInTheDocument();
    expect(screen.getByText('CNY 可用余额')).toBeInTheDocument();
    expect(screen.getByText('USD 可用余额')).toBeInTheDocument();
    expect(screen.getByText('¥9.4')).toBeInTheDocument();
    expect(screen.getByText('¥1.2')).toBeInTheDocument();
    expect(
      screen.getByText(/余额 ¥10 · 预留 ¥0.6/),
    ).toBeInTheDocument();
    expect(screen.getByText('120 ms')).toBeInTheDocument();
    expect(screen.getByText('850 ms')).toBeInTheDocument();
    expect(screen.getByText('写入 4')).toBeInTheDocument();
    expect(screen.getByText('读取 5')).toBeInTheDocument();

    await user.click(
      screen.getByRole('button', { name: '查看请求 request-account-1' }),
    );
    expect(await screen.findByText('request-account-1')).toBeInTheDocument();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByText('计价币种')).toBeInTheDocument();
    expect(screen.getByText('按实际用量')).toBeInTheDocument();
  });
});
