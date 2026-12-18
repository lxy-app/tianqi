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
      balance_tokens: 10_000,
      reserved_tokens: 600,
      available_tokens: 9_400,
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
          reserved_tokens: 100,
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
    expect(screen.getByText('余额 Token')).toBeInTheDocument();
    expect(screen.getByText('预留 Token')).toBeInTheDocument();
    expect(screen.getByText('可用 Token')).toBeInTheDocument();
    expect(screen.getByText('120 ms')).toBeInTheDocument();
    expect(screen.getByText('850 ms')).toBeInTheDocument();
    expect(screen.getByText('写入 4')).toBeInTheDocument();
    expect(screen.getByText('读取 5')).toBeInTheDocument();

    await user.click(
      screen.getByRole('button', { name: '查看请求 request-account-1' }),
    );
    expect(await screen.findByText('request-account-1')).toBeInTheDocument();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });
});
