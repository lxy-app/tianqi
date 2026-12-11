import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../../test/render';
import { OverviewPage } from './OverviewPage';
import type { Overview } from './types';

const overview: Overview = {
  service: 'tianqu-ai-gateway',
  version: '0.1.0',
  status: 'engineering-baseline',
  ready: true,
};

function jsonResponse(body: unknown, status = 200) {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: vi.fn().mockResolvedValue(body),
  } as unknown as Response;
}

describe('OverviewPage', () => {
  it('renders live service information returned by the control API', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(jsonResponse(overview)),
    );

    renderWithProviders(<OverviewPage />);

    expect(await screen.findByText('tianqu-ai-gateway')).toBeInTheDocument();
    expect(screen.getByText('0.1.0')).toBeInTheDocument();
    expect(screen.getByText('服务已就绪')).toBeInTheDocument();
    expect(fetch).toHaveBeenCalledWith(
      '/api/admin/v1/overview',
      expect.objectContaining({ credentials: 'same-origin' }),
    );
  });

  it('surfaces the control API error and offers a retry', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse(
          {
            error: {
              code: 'service_unavailable',
              message: 'Service information is temporarily unavailable.',
            },
          },
          503,
        ),
      ),
    );

    renderWithProviders(<OverviewPage />);

    expect(await screen.findByText('无法加载运行概览')).toBeInTheDocument();
    expect(
      screen.getByText('Service information is temporarily unavailable.'),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /重\s*试/ })).toBeEnabled();
  });
});
