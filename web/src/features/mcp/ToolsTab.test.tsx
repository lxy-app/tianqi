import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { ToolsTab } from './ToolsTab';
import type {
  McpRestApi,
  McpTool,
  McpToolVersion,
} from './types';

const restApis: McpRestApi[] = [
  {
    id: 'api-1',
    name: 'erp',
    base_url: 'http://127.0.0.1:18081/',
    disabled: false,
    created_at: '2026-12-18T00:00:00Z',
    updated_at: '2026-12-18T00:00:00Z',
    operations: [
      {
        id: 'operation-1',
        rest_api_id: 'api-1',
        name: 'invoice.get',
        method: 'GET',
        path_template: '/invoices/{id}',
        query_parameters: [],
        disabled: false,
        created_at: '2026-12-18T00:00:00Z',
      },
    ],
  },
];

function version(overrides: Partial<McpToolVersion> = {}): McpToolVersion {
  return {
    id: 'version-1',
    tool_id: 'tool-created',
    version: 1,
    description: 'Query invoices',
    input_schema: {
      type: 'object',
      properties: { id: { type: 'string' } },
      required: ['id'],
      additionalProperties: false,
    },
    effect: 'read',
    risk_level: 'low',
    rest_operation_id: 'operation-1',
    timeout_seconds: 30,
    created_at: '2026-12-18T00:00:00Z',
    published_at: null,
    ...overrides,
  };
}

function stubToolsFetch() {
  let tools: McpTool[] = [];
  const fetchMock = vi.fn(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url === '/api/admin/v1/mcp/rest-apis' && method === 'GET') {
        return jsonResponse({ items: restApis });
      }
      if (url === '/api/admin/v1/mcp/tools' && method === 'GET') {
        return jsonResponse({ items: tools });
      }
      if (url === '/api/admin/v1/mcp/tools' && method === 'POST') {
        const body = JSON.parse(String(init?.body)) as { name: string };
        const created: McpTool = {
          id: 'tool-created',
          name: body.name,
          disabled: false,
          created_at: '2026-12-18T00:00:00Z',
          updated_at: '2026-12-18T00:00:00Z',
          versions: [],
        };
        tools = [...tools, created];
        return jsonResponse(created);
      }
      const createVersionMatch =
        /\/api\/admin\/v1\/mcp\/tools\/([^/]+)\/versions$/.exec(url);
      if (createVersionMatch && method === 'POST') {
        const toolId = decodeURIComponent(createVersionMatch[1]);
        const body = JSON.parse(String(init?.body)) as {
          input_schema: McpToolVersion['input_schema'];
        };
        const created = version({ tool_id: toolId, input_schema: body.input_schema });
        tools = tools.map((tool) =>
          tool.id === toolId
            ? { ...tool, versions: [...tool.versions, created] }
            : tool,
        );
        return jsonResponse(created);
      }
      const publishMatch =
        /\/api\/admin\/v1\/mcp\/tools\/([^/]+)\/versions\/(\d+)\/publish$/.exec(
          url,
        );
      if (publishMatch && method === 'POST') {
        const toolId = decodeURIComponent(publishMatch[1]);
        const versionNumber = Number(publishMatch[2]);
        const tool = tools.find((candidate) => candidate.id === toolId);
        if (!tool) throw new Error('missing tool');
        const updated: McpTool = {
          ...tool,
          versions: tool.versions.map((item) =>
            item.version === versionNumber
              ? { ...item, published_at: '2026-12-18T00:00:00Z' }
              : item,
          ),
        };
        tools = tools.map((item) => (item.id === toolId ? updated : item));
        return jsonResponse(updated);
      }
      throw new Error(`Unexpected fetch ${method} ${url}`);
    },
  );
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

describe('ToolsTab', () => {
  it('creates a tool, builds a binding-compatible version, and publishes it', async () => {
    const user = userEvent.setup();
    const fetchMock = stubToolsFetch();
    renderWithProviders(<ToolsTab canWrite />);

    expect(await screen.findByText(/暂无 MCP 工具/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '新增工具' }));
    const createToolDialog = await screen.findByRole('dialog', {
      name: '新增 MCP 工具',
    });
    await user.type(
      within(createToolDialog).getByLabelText('工具名称'),
      'invoice.query',
    );
    await user.click(
      within(createToolDialog).getByRole('button', { name: '创建工具' }),
    );
    expect(await screen.findByText('invoice.query')).toBeInTheDocument();

    await user.click(
      screen.getByRole('button', { name: '为 invoice.query 新增版本' }),
    );
    const versionDialog = await screen.findByRole('dialog', {
      name: '新增工具版本 · invoice.query',
    });
    await user.click(
      within(versionDialog).getByLabelText('固定 REST Operation'),
    );
    await user.click(
      await screen.findByText('erp / invoice.get（GET /invoices/{id}）'),
    );
    const schemaInput = within(versionDialog).getByLabelText(
      '输入 Schema',
    ) as HTMLTextAreaElement;
    expect(schemaInput.value).toContain('"id"');
    await user.type(
      within(versionDialog).getByLabelText('描述'),
      'Query invoices',
    );
    await user.click(
      within(versionDialog).getByRole('button', { name: '创建草稿版本' }),
    );

    expect(await screen.findByText('草稿')).toBeInTheDocument();
    const createVersionCall = fetchMock.mock.calls.find(
      ([url, init]) =>
        String(url).endsWith('/tools/tool-created/versions') &&
        init?.method === 'POST',
    );
    expect(createVersionCall).toBeDefined();
    const createVersionBody = JSON.parse(
      String(createVersionCall?.[1]?.body),
    ) as {
      description?: string;
      effect: string;
      input_schema: { properties: Record<string, unknown> };
      rest_operation_id: string;
      risk_level: string;
      timeout_seconds: number;
    };
    expect(createVersionBody).toMatchObject({
      description: 'Query invoices',
      effect: 'read',
      rest_operation_id: 'operation-1',
      risk_level: 'low',
      timeout_seconds: 30,
    });
    expect(Object.keys(createVersionBody.input_schema.properties)).toEqual([
      'id',
    ]);

    await user.click(
      screen.getByRole('button', { name: '发布 invoice.query v1' }),
    );
    const publishDialog = await screen.findByRole('dialog', {
      name: '确认发布工具版本',
    });
    await user.click(
      within(publishDialog).getByRole('button', { name: '发布版本' }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: '确认发布工具版本' }),
      ).not.toBeInTheDocument(),
    );
    expect(await screen.findByText('已发布')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '发布 invoice.query v1' }),
    ).not.toBeInTheDocument();
  });

  it('hides writes for read-only roles', async () => {
    stubToolsFetch();
    renderWithProviders(<ToolsTab canWrite={false} />);

    expect(await screen.findByText(/暂无 MCP 工具/)).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '新增工具' }),
    ).not.toBeInTheDocument();
  });
});
