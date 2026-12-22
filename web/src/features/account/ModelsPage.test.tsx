import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../../test/render';
import { ModelsPage } from './ModelsPage';
import { listAccountModels } from './api';
import { buildMessagesCurl } from './modelsCurl';

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>();
  return { ...actual, listAccountModels: vi.fn() };
});

const listModelsMock = vi.mocked(listAccountModels);

describe('ModelsPage', () => {
  beforeEach(() => {
    listModelsMock.mockReset();
  });

  afterEach(() => {
    Reflect.deleteProperty(window.navigator, 'clipboard');
  });

  it('shows authorized text models and copies a same-origin Messages curl example', async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(window.navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    listModelsMock.mockResolvedValue({
      items: [
        {
          name: 'demo-model',
          display_name: 'Demo Model',
          max_context_tokens: 128_000,
          max_request_bytes: 2 * 1024 * 1024,
          pricing: {
            currency: 'CNY',
            input_micros_per_million_tokens: 2_000_000,
            output_micros_per_million_tokens: 8_000_000,
            cache_creation_input_micros_per_million_tokens: 250_000,
            cache_read_input_micros_per_million_tokens: 200_000,
          },
        },
      ],
    });
    renderWithProviders(<ModelsPage />);

    expect(await screen.findByText('Demo Model')).toBeInTheDocument();
    expect(screen.getByText('demo-model')).toBeInTheDocument();
    expect(screen.getByText('已授权模型')).toBeInTheDocument();
    expect(screen.getByText(/不代表上游连通性或实际可调用性已经验证/)).toBeInTheDocument();
    expect(screen.getByText('128,000 Token')).toBeInTheDocument();
    expect(screen.queryByText('请求大小')).not.toBeInTheDocument();
    expect(screen.queryByText('最大 2 MiB')).not.toBeInTheDocument();

    const expectedCurl = buildMessagesCurl('demo-model', window.location.origin);
    const example = screen.getByLabelText('demo-model 的 curl 示例');
    expect(example.textContent).toBe(expectedCurl);
    expect(expectedCurl).toContain(`${window.location.origin}/v1/messages`);
    expect(expectedCurl).toContain('anthropic-version: 2023-06-01');
    expect(expectedCurl).toContain('x-api-key: tq_sk_REPLACE_WITH_YOUR_KEY');
    expect(expectedCurl).toContain('"model": "demo-model"');
    expect(expectedCurl).toContain('"max_tokens": 1024');

    await user.click(
      screen.getByRole('button', { name: '复制 demo-model 的 curl 示例' }),
    );
    expect(writeText).toHaveBeenCalledWith(expectedCurl);
  });

  it('escapes the logical model name for a shell single-quoted JSON body', () => {
    const curl = buildMessagesCurl("team-'alpha", 'https://gateway.example.com');

    expect(curl).toContain(`"model": "team-'"'"'alpha"`);
    expect(curl).toContain('https://gateway.example.com/v1/messages');
  });
});
