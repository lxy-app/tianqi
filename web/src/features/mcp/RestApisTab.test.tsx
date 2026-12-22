import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { RestApisTab } from './RestApisTab';
import type { McpRestApi, McpRestOperation } from './types';

function operation(apiId: string): McpRestOperation {
  return {
    id: 'operation-created',
    rest_api_id: apiId,
    name: 'invoice.get',
    method: 'GET',
    path_template: '/invoices/{id}',
    query_parameters: [],
    disabled: false,
    created_at: '2026-12-18T00:00:00Z',
  };
}

function stubRestApiFetch(options: { failDisableOnce?: boolean } = {}) {
  let restApis: McpRestApi[] = [
    {
      id: 'api-1',
      name: 'erp',
      base_url: 'http://127.0.0.1:18081/',
      disabled: false,
      created_at: '2026-12-18T00:00:00Z',
      updated_at: '2026-12-18T00:00:00Z',
      operations: [],
    },
  ];
  let failDisable = options.failDisableOnce === true;
  const fetchMock = vi.fn(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url === '/api/admin/v1/mcp/rest-apis' && method === 'GET') {
        return jsonResponse({ items: restApis });
      }
      if (url === '/api/admin/v1/mcp/rest-apis' && method === 'POST') {
        const body = JSON.parse(String(init?.body)) as {
          name: string;
          base_url: string;
        };
        const created: McpRestApi = {
          id: 'api-created',
          name: body.name,
          base_url: `${body.base_url}/`,
          disabled: false,
          created_at: '2026-12-18T00:00:00Z',
          updated_at: '2026-12-18T00:00:00Z',
          operations: [],
        };
        restApis = [...restApis, created];
        return jsonResponse(created);
      }
      const operationMatch =
        /\/api\/admin\/v1\/mcp\/rest-apis\/([^/]+)\/operations$/.exec(url);
      if (operationMatch && method === 'POST') {
        const apiId = decodeURIComponent(operationMatch[1]);
        const created = operation(apiId);
        restApis = restApis.map((api) =>
          api.id === apiId
            ? { ...api, operations: [...api.operations, created] }
            : api,
        );
        return jsonResponse(created);
      }
      const disableMatch =
        /\/api\/admin\/v1\/mcp\/rest-apis\/([^/]+)\/disable$/.exec(url);
      if (disableMatch && method === 'POST') {
        if (failDisable) {
          failDisable = false;
          return jsonResponse(
            {
              error: {
                code: 'mcp_unavailable',
                message: 'MCP 存储暂时不可用。',
              },
            },
            503,
          );
        }
        const apiId = decodeURIComponent(disableMatch[1]);
        const disabled = restApis.find((api) => api.id === apiId);
        if (!disabled) throw new Error('missing REST API');
        const updated = { ...disabled, disabled: true };
        restApis = restApis.map((api) => (api.id === apiId ? updated : api));
        return jsonResponse(updated);
      }
      throw new Error(`Unexpected fetch ${method} ${url}`);
    },
  );
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

describe('RestApisTab', () => {
  it('creates a REST API and a fixed GET operation from the management page', async () => {
    const user = userEvent.setup();
    const fetchMock = stubRestApiFetch();
    renderWithProviders(<RestApisTab canWrite />);

    expect(await screen.findByText('erp')).toBeInTheDocument();
    await user.click(
      screen.getByRole('button', { name: '新增 REST API' }),
    );
    const createDialog = await screen.findByRole('dialog', {
      name: '新增 MCP REST API',
    });
    await user.type(
      within(createDialog).getByLabelText('REST API 名称'),
      'crm',
    );
    await user.type(
      within(createDialog).getByLabelText('Base URL'),
      'http://127.0.0.1:18082',
    );
    await user.click(
      within(createDialog).getByRole('button', { name: '创建 REST API' }),
    );

    expect(await screen.findByText('crm')).toBeInTheDocument();
    expect(
      fetchMock.mock.calls.some(
        ([url, init]) =>
          String(url) === '/api/admin/v1/mcp/rest-apis' &&
          init?.method === 'POST',
      ),
    ).toBe(true);

    const crmCard = screen.getByText('crm').closest('.ant-card');
    expect(crmCard).not.toBeNull();
    await user.click(
      within(crmCard as HTMLElement).getByRole('button', {
        name: '新增 Operation',
      }),
    );
    const operationDialog = await screen.findByRole('dialog', {
      name: '新增 Operation · crm',
    });
    await user.type(
      within(operationDialog).getByLabelText('Operation 名称'),
      'invoice.get',
    );
    await user.type(
      within(operationDialog).getByLabelText('Path 模板'),
      '/invoices/{{id}',
    );
    expect(
      within(operationDialog).getByLabelText('Path 模板'),
    ).toHaveValue('/invoices/{id}');
    await user.click(
      within(operationDialog).getByRole('button', {
        name: '创建 Operation',
      }),
    );

    await waitFor(() =>
      expect(
        fetchMock.mock.calls.some(([url]) =>
          String(url).endsWith('/operations'),
        ),
      ).toBe(true),
    );
    expect(await screen.findByText('invoice.get')).toBeInTheDocument();
    expect(screen.getByText('/invoices/{id}')).toBeInTheDocument();
    const createOperationCall = fetchMock.mock.calls.find(
      ([url, init]) =>
        String(url).endsWith('/api-created/operations') &&
        init?.method === 'POST',
    );
    expect(createOperationCall).toBeDefined();
    expect(createOperationCall?.[1]?.body).toBe(
      JSON.stringify({
        name: 'invoice.get',
        method: 'GET',
        path_template: '/invoices/{id}',
        query_parameters: [],
      }),
    );
  });

  it('keeps the confirmation dialog and surfaces the backend error on disable failure', async () => {
    const user = userEvent.setup();
    stubRestApiFetch({ failDisableOnce: true });
    renderWithProviders(<RestApisTab canWrite />);

    expect(await screen.findByText('erp')).toBeInTheDocument();
    await user.click(
      screen.getByRole('button', { name: '禁用 REST API' }),
    );
    const dialog = await screen.findByRole('dialog', {
      name: '确认禁用 REST API',
    });
    await user.click(
      within(dialog).getByRole('button', { name: '确认禁用' }),
    );
    expect(await within(dialog).findByText('MCP 存储暂时不可用。')).toBeInTheDocument();
    expect(within(dialog).getByText(/未自动重试写操作/)).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: '确认禁用 REST API' })).toBeInTheDocument();

    await user.click(
      within(dialog).getByRole('button', { name: '确认禁用' }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: '确认禁用 REST API' }),
      ).not.toBeInTheDocument(),
    );
    expect(
      await screen.findByText(/REST API「erp」已禁用/),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '启用 REST API' }),
    ).toBeInTheDocument();
  });

  it('is read-only when the current role cannot write', async () => {
    stubRestApiFetch();
    renderWithProviders(<RestApisTab canWrite={false} />);

    expect(await screen.findByText('erp')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '新增 REST API' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '禁用 REST API' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '新增 Operation' }),
    ).not.toBeInTheDocument();
  });
});
