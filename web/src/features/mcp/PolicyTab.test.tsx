import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { PolicyTab } from './PolicyTab';
import type {
  McpPolicyRelease,
  McpPolicyRule,
  McpService,
  McpTool,
} from './types';

const initialRule: McpPolicyRule = {
  group_id: 'group-1',
  service_id: 'service-1',
  action: 'service.use',
  effect: 'allow',
  tool_version_id: null,
};

const services: McpService[] = [
  {
    id: 'service-1',
    name: 'erp',
    disabled: false,
    current_release_id: null,
    created_at: '2026-12-18T00:00:00Z',
    updated_at: '2026-12-18T00:00:00Z',
    versions: [],
  },
];

const tools: McpTool[] = [
  {
    id: 'tool-1',
    name: 'invoice.query',
    disabled: false,
    created_at: '2026-12-18T00:00:00Z',
    updated_at: '2026-12-18T00:00:00Z',
    versions: [
      {
        id: 'version-1',
        tool_id: 'tool-1',
        version: 1,
        input_schema: {},
        effect: 'read',
        risk_level: 'low',
        rest_operation_id: 'operation-1',
        timeout_seconds: 30,
        created_at: '2026-12-18T00:00:00Z',
        published_at: '2026-12-18T00:00:00Z',
      },
    ],
  },
];

function stubPolicyFetch(options: {
  canWrite?: boolean;
  failPublish?: boolean;
} = {}) {
  let release: McpPolicyRelease = {
    id: 'policy-1',
    version: 1,
    published_at: '2026-12-18T00:00:00Z',
    rules: [initialRule],
  };
  const fetchMock = vi.fn(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url === '/api/admin/v1/mcp/policies/current' && method === 'GET') {
        return jsonResponse({ release });
      }
      if (url === '/api/admin/v1/groups' && method === 'GET') {
        if (!options.canWrite) {
          return jsonResponse(
            { error: { code: 'forbidden', message: '无权访问用户组。' } },
            403,
          );
        }
        return jsonResponse({
          items: [
            {
              id: 'group-1',
              name: '财务组',
              source: 'idp',
              member_count: 0,
              model_ids: [],
              created_at: '2026-12-12T00:00:00Z',
              updated_at: '2026-12-12T00:00:00Z',
            },
          ],
        });
      }
      if (url === '/api/admin/v1/mcp/services' && method === 'GET') {
        return jsonResponse({ items: services });
      }
      if (url === '/api/admin/v1/mcp/tools' && method === 'GET') {
        return jsonResponse({ items: tools });
      }
      if (
        url === '/api/admin/v1/mcp/policies/current' &&
        method === 'PUT'
      ) {
        if (options.failPublish) {
          return jsonResponse(
            {
              error: {
                code: 'mcp_unavailable',
                message: '策略存储暂时不可用。',
              },
            },
            503,
          );
        }
        const body = JSON.parse(String(init?.body)) as {
          rules: McpPolicyRule[];
        };
        release = {
          id: `policy-${release.version + 1}`,
          version: release.version + 1,
          published_at: '2026-12-19T00:00:00Z',
          rules: body.rules,
        };
        return jsonResponse({ release });
      }
      throw new Error(`Unexpected fetch ${method} ${url}`);
    },
  );
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

async function chooseOption(
  user: ReturnType<typeof userEvent.setup>,
  label: string,
  optionText: string,
) {
  await user.click(screen.getByLabelText(label));
  const dropdown = await waitFor(() => {
    const node = document.querySelector<HTMLElement>(
      '.ant-select-dropdown:not(.ant-select-dropdown-hidden)',
    );
    if (!node) throw new Error('Ant Design select dropdown is not open');
    return node;
  });
  await user.click(within(dropdown).getByText(optionText));
}

async function addRule(
  user: ReturnType<typeof userEvent.setup>,
  index: number,
) {
  await user.click(screen.getByRole('button', { name: '添加规则' }));
  await chooseOption(user, `规则 ${index} 用户组`, '财务组');
  await chooseOption(user, `规则 ${index} 服务`, 'erp');
  await chooseOption(
    user,
    `规则 ${index} 动作`,
    '调用工具（tool.invoke）',
  );
  await chooseOption(user, `规则 ${index} 工具版本`, 'invoice.query @v1');
}

describe('PolicyTab', () => {
  it('publishes a complete new policy Release from the editor', async () => {
    const user = userEvent.setup();
    const fetchMock = stubPolicyFetch({ canWrite: true });
    renderWithProviders(<PolicyTab canWrite />);

    expect(await screen.findByText(/当前策略 Release/)).toBeInTheDocument();
    expect(await screen.findByText('财务组')).toBeInTheDocument();
    await addRule(user, 2);
    await user.click(
      screen.getByRole('button', { name: '发布策略 Release' }),
    );

    expect(
      await screen.findByText('策略 Release v2 已发布，共 2 条规则。'),
    ).toBeInTheDocument();
    const putCall = fetchMock.mock.calls.find(
      ([url, init]) =>
        String(url) === '/api/admin/v1/mcp/policies/current' &&
        init?.method === 'PUT',
    );
    expect(putCall).toBeDefined();
    expect(
      JSON.parse(String(putCall?.[1]?.body)),
    ).toEqual({
      rules: [
        initialRule,
        {
          group_id: 'group-1',
          service_id: 'service-1',
          action: 'tool.invoke',
          effect: 'allow',
          tool_version_id: 'version-1',
        },
      ],
    });
  });

  it('keeps the draft and displays the backend error when publishing fails', async () => {
    const user = userEvent.setup();
    stubPolicyFetch({ canWrite: true, failPublish: true });
    renderWithProviders(<PolicyTab canWrite />);

    expect(await screen.findByText('财务组')).toBeInTheDocument();
    await addRule(user, 2);
    await user.click(
      screen.getByRole('button', { name: '发布策略 Release' }),
    );

    expect(
      await screen.findByText('策略发布失败，草稿已保留'),
    ).toBeInTheDocument();
    expect(screen.getByText('策略存储暂时不可用。')).toBeInTheDocument();
    expect(screen.getByLabelText('规则 2 用户组')).toBeInTheDocument();
    expect(screen.getByLabelText('规则 2 工具版本')).toBeInTheDocument();
  });

  it('shows a read-only policy without fetching admin-only groups', async () => {
    const fetchMock = stubPolicyFetch({ canWrite: false });
    renderWithProviders(<PolicyTab canWrite={false} />);

    expect(
      await screen.findByText('用户组 group-1'),
    ).toBeInTheDocument();
    expect(screen.getByText('使用服务（service.use）')).toBeInTheDocument();
    expect(screen.getByText('当前策略 Release')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '添加规则' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '发布策略 Release' }),
    ).not.toBeInTheDocument();
    expect(
      fetchMock.mock.calls.some(([url]) =>
        String(url).startsWith('/api/admin/v1/groups'),
      ),
    ).toBe(false);
  });

  it('loads and publishes policy with tenant_id query for the scoped tenantId', async () => {
    const tenantId = 'tenant-b-uuid';
    const release: McpPolicyRelease = {
      id: 'policy-b-1',
      version: 1,
      published_at: '2026-12-18T00:00:00Z',
      rules: [initialRule],
    };
    const fetchMock = vi.fn(
      async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = new URL(String(input), 'http://localhost');
        const method = init?.method ?? 'GET';
        if (url.pathname === '/api/admin/v1/mcp/policies/current') {
          if (method === 'PUT') {
            return jsonResponse({ release: { ...release, version: 2 } });
          }
          return jsonResponse({ release });
        }
        if (url.pathname === '/api/admin/v1/groups' && method === 'GET') {
          return jsonResponse({
            items: [
              {
                id: 'group-1',
                name: '财务组',
                source: 'idp',
                member_count: 0,
                model_ids: [],
                created_at: '2026-12-12T00:00:00Z',
                updated_at: '2026-12-12T00:00:00Z',
              },
            ],
          });
        }
        if (url.pathname === '/api/admin/v1/mcp/services' && method === 'GET') {
          return jsonResponse({ items: services });
        }
        if (url.pathname === '/api/admin/v1/mcp/tools' && method === 'GET') {
          return jsonResponse({ items: tools });
        }
        throw new Error(`Unexpected fetch ${method} ${url}`);
      },
    );
    vi.stubGlobal('fetch', fetchMock);
    renderWithProviders(<PolicyTab canWrite tenantId={tenantId} />);

    expect(await screen.findByText('财务组')).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole('button', { name: '发布策略 Release' }),
    );

    expect(
      await screen.findByText('策略 Release v2 已发布，共 1 条规则。'),
    ).toBeInTheDocument();

    const scopedUrls = fetchMock.mock.calls.map(([input]) =>
      new URL(String(input), 'http://localhost'),
    );
    for (const path of [
      '/api/admin/v1/mcp/policies/current',
      '/api/admin/v1/groups',
      '/api/admin/v1/mcp/services',
      '/api/admin/v1/mcp/tools',
    ]) {
      const matches = scopedUrls.filter((url) => url.pathname === path);
      expect(matches.length).toBeGreaterThan(0);
      expect(
        matches.every((url) => url.searchParams.get('tenant_id') === tenantId),
      ).toBe(true);
    }
    const putCall = fetchMock.mock.calls.find(
      ([, init]) => init?.method === 'PUT',
    );
    expect(String(putCall?.[0])).toBe(
      `/api/admin/v1/mcp/policies/current?tenant_id=${tenantId}`,
    );
  });
});
