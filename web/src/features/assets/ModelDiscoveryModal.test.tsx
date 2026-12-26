import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../../test/render';
import { ModelDiscoveryModal } from './ModelDiscoveryModal';
import type {
  DiscoveryCurrentModel,
  ModelDiscoveryModalProps,
} from './ModelDiscoveryModal';
import type { ModelDiscoveryItem, ModelDiscoveryResponse } from './types';

function discoveredModel(
  upstreamModel: string,
  overrides: Partial<ModelDiscoveryItem> = {},
): ModelDiscoveryItem {
  return {
    upstream_model: upstreamModel,
    display_name: null,
    max_context_tokens: 32_768,
    max_output_tokens: 4096,
    input_modalities: ['text'],
    reasoning_levels: [],
    ...overrides,
  };
}

function discoveryResult(
  items: ModelDiscoveryItem[],
  overrides: Partial<ModelDiscoveryResponse> = {},
): ModelDiscoveryResponse {
  return {
    channel_id: 'channel-1',
    protocol: 'openai_compatible',
    items,
    truncated: false,
    fetched_at: '2026-12-13T03:00:00Z',
    ...overrides,
  };
}

function currentModel(upstreamModel: string): DiscoveryCurrentModel {
  return { upstream_model: upstreamModel };
}

function renderDialog(overrides: Partial<ModelDiscoveryModalProps> = {}) {
  const onRetry = vi.fn();
  const onCancel = vi.fn();
  const onApply = vi.fn();
  const props: ModelDiscoveryModalProps = {
    open: true,
    loading: false,
    result: discoveryResult([]),
    error: null,
    currentModels: [],
    providerModels: [],
    onRetry,
    onCancel,
    onApply,
    ...overrides,
  };
  const view = renderWithProviders(<ModelDiscoveryModal {...props} />);
  return { ...view, props, onRetry, onCancel, onApply };
}

describe('ModelDiscoveryModal', () => {
  it('retains existing and missing catalog models by default and reports removals', async () => {
    const user = userEvent.setup();
    const currentModels = [currentModel('existing'), currentModel('missing')];
    const { onApply } = renderDialog({
      currentModels,
      result: discoveryResult([
        discoveredModel('existing'),
        discoveredModel('new-model'),
        discoveredModel('new-model'),
      ]),
    });

    expect(screen.getByRole('checkbox', { name: 'existing' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'missing' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'new-model' })).not.toBeChecked();
    expect(screen.getByText('已加入')).toBeInTheDocument();
    expect(screen.getAllByText('new-model')).toHaveLength(1);
    expect(
      screen.getByRole('region', { name: '本次未发现但已在目录中' }),
    ).toBeInTheDocument();
    expect(screen.getByText('已选 1 / 当前结果 2')).toBeInTheDocument();
    expect(screen.getByText('将移除 0 个已有模型')).toBeInTheDocument();

    await user.click(screen.getByRole('checkbox', { name: 'missing' }));
    expect(screen.getByText('将移除 1 个已有模型')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '更新目录' }));

    expect(onApply).toHaveBeenCalledTimes(1);
    expect([...onApply.mock.calls[0][0]]).toEqual(['existing']);
  });

  it('selects all filtered results without changing unfiltered or missing choices', async () => {
    const user = userEvent.setup();
    const { onApply } = renderDialog({
      currentModels: [currentModel('existing'), currentModel('missing')],
      result: discoveryResult([
        discoveredModel('existing'),
        discoveredModel('alpha', { display_name: 'Featured One' }),
        discoveredModel('beta', { display_name: 'Featured Two' }),
        discoveredModel('gamma', { display_name: 'Other' }),
      ]),
    });

    await user.type(screen.getByLabelText('搜索当前结果'), 'featured');

    expect(screen.getByText('已选 0 / 当前结果 2')).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'alpha' })).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'beta' })).toBeInTheDocument();
    expect(
      screen.queryByRole('checkbox', { name: 'gamma' }),
    ).not.toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'missing' })).toBeChecked();

    await user.click(screen.getByRole('button', { name: '全选当前结果' }));
    expect(screen.getByText('已选 2 / 当前结果 2')).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'alpha' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'beta' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'missing' })).toBeChecked();

    await user.click(screen.getByRole('button', { name: '更新目录' }));
    expect([...onApply.mock.calls[0][0]].sort()).toEqual([
      'alpha',
      'beta',
      'existing',
      'missing',
    ]);
  });

  it('does not apply cancelled choices and resets them on the next opening', async () => {
    const user = userEvent.setup();
    const currentModels = [currentModel('existing')];
    const result = discoveryResult([
      discoveredModel('existing'),
      discoveredModel('new-model'),
    ]);
    const rendered = renderDialog({ currentModels, result });
    const { props, onCancel, onApply } = rendered;

    await user.click(screen.getByRole('checkbox', { name: 'new-model' }));
    await user.click(screen.getByRole('checkbox', { name: 'existing' }));
    await user.type(screen.getByLabelText('搜索当前结果'), 'new-model');
    await user.click(screen.getByRole('button', { name: '取消' }));

    expect(onCancel).toHaveBeenCalledTimes(1);
    expect(onApply).not.toHaveBeenCalled();
    expect(currentModels.map((model) => model.upstream_model)).toEqual([
      'existing',
    ]);

    rendered.rerender(<ModelDiscoveryModal {...props} open={false} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    rendered.rerender(<ModelDiscoveryModal {...props} open />);

    expect(screen.getByLabelText('搜索当前结果')).toHaveValue('');
    expect(screen.getByRole('checkbox', { name: 'existing' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'new-model' })).not.toBeChecked();
    expect(screen.getByText('已选 1 / 当前结果 2')).toBeInTheDocument();
    expect(onApply).not.toHaveBeenCalled();
  });

  it('resets choices and search when a new discovery result arrives', async () => {
    const user = userEvent.setup();
    const currentModels = [currentModel('existing')];
    const firstResult = discoveryResult([
      discoveredModel('existing'),
      discoveredModel('first-new'),
    ]);
    const { props, rerender } = renderDialog({ currentModels, result: firstResult });

    await user.click(screen.getByRole('checkbox', { name: 'first-new' }));
    await user.type(screen.getByLabelText('搜索当前结果'), 'first-new');
    const nextResult = discoveryResult(
      [discoveredModel('existing'), discoveredModel('second-new')],
      { fetched_at: '2026-12-13T03:01:00Z' },
    );
    rerender(<ModelDiscoveryModal {...props} result={nextResult} />);

    expect(screen.getByLabelText('搜索当前结果')).toHaveValue('');
    expect(screen.getByRole('checkbox', { name: 'existing' })).toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'second-new' })).not.toBeChecked();
    expect(screen.getByText('已选 1 / 当前结果 2')).toBeInTheDocument();
  });

  it('collects missing Provider metadata instead of silently dropping a selection', async () => {
    const user = userEvent.setup();
    const { onApply } = renderDialog({
      result: discoveryResult([
        discoveredModel('k3.1-pro', {
          max_context_tokens: null,
          max_output_tokens: null,
        }),
      ]),
    });

    await user.click(screen.getByRole('checkbox', { name: 'k3.1-pro' }));
    await user.click(screen.getByRole('button', { name: '更新目录' }));

    expect(onApply).not.toHaveBeenCalled();
    expect(
      screen.getByText('请填写正整数上下文窗口。'),
    ).toBeInTheDocument();

    await user.type(
      screen.getByLabelText('k3.1-pro 上下文窗口'),
      '262144',
    );
    await user.type(
      screen.getByLabelText('k3.1-pro 最大输出'),
      '32768',
    );
    await user.click(screen.getByRole('button', { name: '更新目录' }));

    expect(onApply).toHaveBeenCalledTimes(1);
    expect([...onApply.mock.calls[0][0]]).toEqual(['k3.1-pro']);
    expect(onApply.mock.calls[0][1]).toEqual([
      expect.objectContaining({
        upstream_model: 'k3.1-pro',
        max_context_tokens: 262_144,
        max_output_tokens: 32_768,
        input_modalities: ['text'],
      }),
    ]);
  });

  it('rejects manually entered discovery limits outside the u32 range', async () => {
    const user = userEvent.setup();
    const { onApply } = renderDialog({
      result: discoveryResult([
        discoveredModel('large-model', {
          max_context_tokens: null,
          max_output_tokens: null,
        }),
      ]),
    });

    await user.click(screen.getByRole('checkbox', { name: 'large-model' }));
    const context = screen.getByLabelText('large-model 上下文窗口');
    const output = screen.getByLabelText('large-model 最大输出');

    await user.type(context, '4294967296');
    await user.type(output, '1');
    await user.click(screen.getByRole('button', { name: '更新目录' }));
    expect(
      screen.getByText('上下文窗口不能超过 4294967295。'),
    ).toBeInTheDocument();

    await user.clear(context);
    await user.type(context, '1048576');
    await user.clear(output);
    await user.type(output, '4294967296');
    await user.click(screen.getByRole('button', { name: '更新目录' }));
    expect(
      screen.getByText('最大输出不能超过 4294967295。'),
    ).toBeInTheDocument();
    expect(onApply).not.toHaveBeenCalled();
  });

  it('shows loading, failure and truncation states without an empty success', async () => {
    const user = userEvent.setup();
    const result = discoveryResult([discoveredModel('new-model')], {
      truncated: true,
    });
    const { props, rerender, onRetry } = renderDialog({
      result,
      error: new Error('upstream unavailable'),
    });

    expect(screen.getByText('模型发现失败')).toBeInTheDocument();
    expect(screen.getByText('upstream unavailable')).toBeInTheDocument();
    expect(screen.queryByText('本次未发现可用模型')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('搜索当前结果')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '更新目录' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '重试' }));
    expect(onRetry).toHaveBeenCalledTimes(1);

    rerender(<ModelDiscoveryModal {...props} loading error={null} />);
    expect(screen.getByLabelText('正在获取可用模型')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '更新目录' })).toBeDisabled();

    rerender(<ModelDiscoveryModal {...props} error={null} />);
    expect(screen.getByText('发现结果已截断')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '更新目录' })).toBeEnabled();
  });
});
